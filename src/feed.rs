//! Read-only fanout of one local or SSH dashboard. Only the owner can open the socket.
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
    native::active().hash(&mut hash);
    if !native::active() {
        client::host()?.hash(&mut hash);
    } else {
        env::var_os("DEV_SOCKET").hash(&mut hash);
        native::local_id().hash(&mut hash);
        if native::service() {
            home()
                .join(client::HELPER)
                .metadata()?
                .ino()
                .hash(&mut hash);
        } else {
            fs::read(config().join("workspace"))?.hash(&mut hash);
        }
    }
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
fn encode(v: &Update) -> Result<Vec<u8>> {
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
        latest: encode(&Update::List(Box::new(data)))?,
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
        let slot = match msg {
            Update::List(_) => &mut state.latest,
            Update::Meter(_) => &mut state.metrics,
            Update::Offline => break,
        };
        let bytes = encode(&msg)?;
        slot.clone_from(&bytes);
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
            let mut cmd = Command::new(env::current_exe()?);
            if native::active() {
                cmd.env("DEV_EXPECTED_LOCAL", native::local_id());
            } else {
                cmd.env("DEV_EXPECTED_HOST", client::host()?);
            }
            let mut child = cmd
                .arg(native::flag())
                .arg("--feed")
                .stdin(Stdio::null())
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .process_group(0)
                .spawn()?;
            thread::spawn(move || {
                let _ = child.wait();
            });
            let start = Instant::now();
            loop {
                if let Ok(s) = UnixStream::connect(&addr) {
                    break s;
                }
                ensure!(
                    start.elapsed() < Duration::from_millis(800),
                    "Feed unavailable"
                );
                thread::sleep(Duration::from_millis(5));
            }
        }
    };
    subscribe(stream)
}
fn subscribe(stream: UnixStream) -> Result<(Snapshot, std::sync::mpsc::Receiver<Update>)> {
    stream.set_read_timeout(Some(Duration::from_secs(12)))?;
    let mut lines = io::BufReader::new(stream).lines();
    let first = lines.next().context("Dashboard unavailable")??;
    let Update::List(data) = serde_json::from_str(&first)? else {
        bail!("Expected initial session list")
    };
    let (tx, rx) = std::sync::mpsc::sync_channel(8);
    thread::spawn(move || {
        for line in lines.map_while(Result::ok) {
            match serde_json::from_str::<Update>(&line) {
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
    Ok((*data, rx))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn new_tab_gets_cached_meter_then_live_updates_without_losing_sessions() -> Result<()> {
        let (mut writer, reader) = UnixStream::pair()?;
        let snapshot = |stamp| {
            Update::List(Box::new(Snapshot {
                stamp,
                ..Default::default()
            }))
        };
        let meter = |stamp| {
            Update::Meter(Meter {
                stamp,
                cpu: Some(17),
                ..Default::default()
            })
        };
        writer.write_all(&encode(&snapshot(1))?)?;
        writer.write_all(&encode(&meter(2))?)?;
        let (initial, rx) = subscribe(reader)?;
        assert_eq!(initial.stamp, 1);
        writer.write_all(&encode(&meter(3))?)?;
        writer.write_all(&encode(&snapshot(4))?)?;
        drop(writer);
        for expected in [2, 3] {
            let Update::Meter(sample) = rx.recv_timeout(Duration::from_secs(1))? else {
                panic!("host reading replaced the session list")
            };
            assert_eq!(sample.stamp, expected);
            assert_eq!(sample.cpu, Some(17));
        }
        assert!(matches!(rx.recv_timeout(Duration::from_secs(1))?,Update::List(s) if s.stamp==4));
        assert!(matches!(
            rx.recv_timeout(Duration::from_secs(1))?,
            Update::Offline
        ));
        Ok(())
    }
}
