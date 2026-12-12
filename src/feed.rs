//! Read-only fanout of one SSH dashboard. Only the owner can open the socket.
//! Agent commands, preview traffic and clipboard data never use this channel.
use super::*;
use client::Update;
use std::{
    collections::hash_map::DefaultHasher,
    hash::{Hash, Hasher},
    os::unix::{
        fs::MetadataExt,
        net::{UnixListener, UnixStream},
    },
    sync::{Arc, Mutex},
    thread,
};

fn path() -> Result<PathBuf> {
    let root = home().join(".cache/dev");
    mkdir(&root)?;
    let meta = root.symlink_metadata()?;
    ensure!(
        meta.is_dir() && meta.uid() == home().metadata()?.uid() && meta.mode() & 0o077 == 0,
        "Use a private ~/.cache/dev"
    );
    let mut hash = DefaultHasher::new();
    client::host()?.hash(&mut hash);
    env::current_exe()?.metadata()?.ino().hash(&mut hash);
    Ok(root.join(format!("{:016x}.sock", hash.finish())))
}
#[derive(Default)]
struct Shared {
    latest: Vec<u8>,
    metrics: Vec<u8>,
    viewers: Vec<UnixStream>,
}
struct Cleanup(PathBuf);
impl Drop for Cleanup {
    fn drop(&mut self) {
        let _ = fs::remove_file(&self.0);
    }
}
fn encode(v: &impl Serialize) -> Result<Vec<u8>> {
    let mut bytes = serde_json::to_vec(v)?;
    bytes.push(b'\n');
    Ok(bytes)
}
pub fn serve() -> Result<()> {
    let addr = path()?;
    let lock = fs::OpenOptions::new()
        .create(true)
        .write(true)
        .truncate(false)
        .mode(0o600)
        .open(addr.with_extension("lock"))?;
    lock.try_lock()?;
    if addr.exists() {
        fs::remove_file(&addr)?;
    }
    let listener = UnixListener::bind(&addr)?;
    fs::set_permissions(&addr, fs::Permissions::from_mode(0o600))?;
    let _cleanup = Cleanup(addr);
    let (data, rx) = client::direct()?;
    let shared = Arc::new(Mutex::new(Shared {
        latest: encode(&data)?,
        ..Shared::default()
    }));
    let peers = shared.clone();
    thread::spawn(move || {
        for mut stream in listener.incoming().flatten() {
            let _ = stream.set_write_timeout(Some(Duration::from_millis(100)));
            let mut state = peers.lock().unwrap();
            if stream.write_all(&state.latest).is_ok() && stream.write_all(&state.metrics).is_ok() {
                state.viewers.push(stream)
            }
        }
    });
    let mut last = Instant::now();
    loop {
        let msg = rx.recv_timeout(Duration::from_secs(12))?;
        let mut state = shared.lock().unwrap();
        let bytes = match msg {
            Update::List(data) => {
                let b = encode(&data)?;
                state.latest = b.clone();
                b
            }
            Update::Meter(m) => {
                let b = encode(&m)?;
                state.metrics = b.clone();
                b
            }
            Update::Offline => break,
        };
        state.viewers.retain_mut(|v| v.write_all(&bytes).is_ok());
        if !state.viewers.is_empty() {
            last = Instant::now();
        }
        if last.elapsed() > Duration::from_secs(600) {
            break;
        }
    }
    Ok(())
}
pub fn connect() -> Result<(Snapshot, std::sync::mpsc::Receiver<Update>)> {
    let addr = path()?;
    let stream = match UnixStream::connect(&addr) {
        Ok(s) => s,
        Err(_) => {
            let mut child = Command::new(env::current_exe()?)
                .arg("--feed")
                .stdin(Stdio::null())
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .process_group(0)
                .spawn()?;
            let start = Instant::now();
            let stream = loop {
                if let Ok(s) = UnixStream::connect(&addr) {
                    break s;
                }
                ensure!(
                    start.elapsed() < Duration::from_millis(800),
                    "Feed unavailable"
                );
                thread::sleep(Duration::from_millis(5));
            };
            thread::spawn(move || {
                let _ = child.wait();
            });
            stream
        }
    };
    stream.set_read_timeout(Some(Duration::from_secs(12)))?;
    let mut lines = io::BufReader::new(stream).lines();
    let first = lines.next().context("Dashboard unavailable")??;
    let data = serde_json::from_str(&first)?;
    let (tx, rx) = std::sync::mpsc::sync_channel(8);
    thread::spawn(move || {
        for line in lines.map_while(Result::ok) {
            let msg = if line.starts_with('[') {
                serde_json::from_str(&line).map(Update::Meter)
            } else {
                serde_json::from_str(&line).map(Update::List)
            };
            match msg {
                Ok(u) => {
                    if matches!(
                        tx.try_send(u),
                        Err(std::sync::mpsc::TrySendError::Disconnected(_))
                    ) {
                        return;
                    }
                }
                Err(_) => break,
            }
        }
        let _ = tx.send(Update::Offline);
    });
    Ok((data, rx))
}
