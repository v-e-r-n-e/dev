use super::*;
use std::{
    net::TcpListener,
    process::Child,
    sync::mpsc::{self, Receiver},
    thread,
};

const HELPER: &str = ".local/libexec/dev-session";
pub fn host() -> Result<String> {
    let h = env::var("DEV_HOST")
        .ok()
        .or_else(|| fs::read_to_string(config().join("host")).ok())
        .context("Set DEV_HOST or ~/.config/dev/host to an SSH destination")?
        .trim()
        .to_string();
    ensure!(
        !h.is_empty() && !h.starts_with('-') && !h.contains(char::is_whitespace),
        "Invalid SSH destination"
    );
    Ok(h)
}
fn ssh() -> Command {
    let mut c = Command::new("ssh");
    for opt in [
        "StrictHostKeyChecking=yes",
        "ForwardAgent=no",
        "ConnectTimeout=8",
        "ServerAliveInterval=20",
        "ServerAliveCountMax=3",
        "ExitOnForwardFailure=yes",
        "ControlMaster=auto",
        "ControlPersist=12h",
        "ControlPath=~/.ssh/dev-%C",
    ] {
        c.args(["-o", opt]);
    }
    c
}
fn send(args: &[&str], data: &[u8]) -> Result<Vec<u8>> {
    let mut child = ssh()
        .arg("-T")
        .arg(host()?)
        .arg(HELPER)
        .args(args)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()?;
    child.stdin.take().unwrap().write_all(data)?;
    let out = child.wait_with_output()?;
    ensure!(
        out.status.success(),
        "Host operation failed. Refresh before retrying."
    );
    Ok(out.stdout)
}
pub fn rpc(data: Value) -> Result<Value> {
    let r: Value = serde_json::from_slice(&send(&["rpc"], &serde_json::to_vec(&data)?)?)?;
    if let Some(err) = r["error"].as_str() {
        bail!("{}", clean(err))
    }
    Ok(r)
}
pub fn close(tab: &Tab) -> Result<Snapshot> {
    ensure!(valid_target(&tab.target), "Invalid session");
    let target = shlex::try_quote(&tab.target)?;
    Ok(serde_json::from_slice(&send(
        &["close-picker", &target, &tab.port.to_string()],
        &[],
    )?)?)
}
pub enum Update {
    List(Box<Snapshot>),
    Meter([Option<u64>; 4]),
    Offline,
}
struct Channel(Child);
impl Drop for Channel {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}
fn subscribe(mut child: Child) -> Result<(Snapshot, Receiver<Update>)> {
    let mut out = io::BufReader::new(child.stdout.take().unwrap()).lines();
    let first = out
        .next()
        .context("No dashboard response. Check SSH and the host installation.")??;
    let data = serde_json::from_str(&first).context("Invalid dashboard response")?;
    let (tx, rx) = mpsc::sync_channel(8);
    thread::spawn(move || {
        let mut channel = Channel(child);
        let mut listen = || -> Result<()> {
            let stdin = channel.0.stdin.as_mut().unwrap();
            for n in 1u64.. {
                thread::sleep(Duration::from_millis(950));
                let at = Instant::now();
                writeln!(stdin, "?")?;
                let sample: [Option<u64>; 3] =
                    serde_json::from_str(&out.next().context("Closed")??)?;
                tx.send(Update::Meter([
                    Some(at.elapsed().as_millis().max(1) as u64),
                    sample[0],
                    sample[1],
                    sample[2],
                ]))?;
                if n % 4 == 0 {
                    writeln!(stdin, "refresh")?;
                    tx.send(Update::List(serde_json::from_str(
                        &out.next().context("Closed")??,
                    )?))?;
                }
            }
            Ok(())
        };
        let _ = listen();
        let _ = tx.send(Update::Offline);
    });
    Ok((data, rx))
}
fn local(args: &[&str]) -> Result<String> {
    checked(Command::new("tmux").args(args))
}
pub fn install_keys() -> Result<()> {
    let conf = home().join(".local/libexec/dev-shortcuts.conf");
    if conf.exists() {
        local(&["source-file", &conf.to_string_lossy()])?;
    }
    Ok(())
}
pub fn tabs_enabled() -> bool {
    config().join("tabs").is_file()
}
pub fn enable_tabs(enable: bool) -> Result<()> {
    let path = config().join("tabs");
    if enable {
        private(&path, b"on\n")?;
    } else if path.exists() {
        fs::remove_file(path)?;
    }
    Ok(())
}
fn current() -> Option<String> {
    env::var("TMUX_PANE").ok()
}
fn sidebar(p: &str) -> Result<()> {
    let width = local(&["display-message", "-p", "-t", p, "#{pane_width}"])?.parse::<u16>()?;
    if width >= 94 {
        let id = local(&[
            "split-window",
            "-d",
            "-b",
            "-h",
            "-l",
            "29",
            "-P",
            "-F",
            "#{pane_id}",
            "-t",
            p,
            "\"$HOME/.local/bin/dev\" --sidebar",
        ])?;
        local(&["set-option", "-p", "-t", &id, "@dev-side", "1"])?;
    }
    Ok(())
}
pub fn join(target: &str, port: u16) -> Result<()> {
    ensure!(
        valid_target(target) && (1024..=65535).contains(&port),
        "Invalid session"
    );
    let dest = host()?;
    let forward = format!("127.0.0.1:{port}:127.0.0.1:{port}");
    let free = TcpListener::bind(("127.0.0.1", port)).is_ok();
    let mut cmd = ssh();
    cmd.arg("-tt");
    if free {
        cmd.args(["-L", &forward]);
    }
    cmd.arg(&dest)
        .arg(HELPER)
        .arg(shlex::try_quote(target)?.as_ref())
        .arg(port.to_string());
    let pane = current();
    if let Some(p) = &pane {
        install_keys()?;
        local(&["set-option", "-p", "-t", p, "@dev-port", &port.to_string()])?;
        local(&["set-option", "-p", "-t", p, "@dev-target", target])?;
        if tabs_enabled() {
            let _ = sidebar(p);
        }
    }
    let status = cmd.status();
    if free {
        let _ = ssh().args(["-O", "cancel", "-L", &forward, &dest]).output();
    }
    if let Some(p) = pane {
        let _ = local(&["set-option", "-pu", "-t", &p, "@dev-port"]);
        let _ = local(&["set-option", "-pu", "-t", &p, "@dev-target"]);
        if let Ok(all) = local(&["list-panes", "-t", &p, "-F", "#{pane_id} #{@dev-side}"]) {
            for line in all.lines() {
                if let Some(id) = line.strip_suffix(" 1") {
                    let _ = local(&["kill-pane", "-t", id]);
                }
            }
        }
    }
    ensure!(status?.success(), "SSH connection ended");
    Ok(())
}
fn switch_existing(port: u16, target: &str) -> Result<bool> {
    // Scope switching to one local session. Switching tmux clients across
    // sessions could destroy an outer session with destroy-unattached set.
    let listing = local(&[
        "list-panes",
        "-s",
        "-F",
        "#{pane_id} #{@dev-port}|#{@dev-target}",
    ])?;
    for line in listing.lines() {
        if let Some((id, n)) = line.split_once(' ')
            && n == format!("{port}|{target}")
        {
            local(&["select-window", "-t", id])?;
            local(&["select-pane", "-t", id])?;
            return Ok(true);
        }
    }
    Ok(false)
}
fn attach(data: &Value, quick: bool) -> Result<()> {
    let target = text(data, "target");
    let port = serde_json::from_value::<u16>(data["port"].clone())?;
    ensure!(valid_target(&target) && port >= 1024, "Invalid response");
    if env::var_os("TMUX").is_some() {
        if quick && switch_existing(port, &target)? {
            return Ok(());
        }
        if quick || env::var_os("DEV_INITIAL_PICKER").is_none() {
            local(&[
                "new-window",
                "-n",
                "dev",
                &env::current_exe()?.to_string_lossy(),
                "--join",
                &target,
                &port.to_string(),
            ])?;
            return Ok(());
        }
    }
    join(&target, port)
}
pub fn run(mode: &str) -> Result<()> {
    let demo = mode.starts_with("--demo");
    let side = matches!(mode, "--sidebar" | "--demo-tabs");
    let quick = mode == "--switch";
    let (snapshot, receiver) = if demo {
        (ui::fixture(), None)
    } else {
        let (s, rx) = if env::var_os("DEV_NO_FEED").is_some() {
            direct()?
        } else {
            crate::feed::connect().or_else(|_| direct())?
        };
        (s, Some(rx))
    };
    let mut ui = ui::Picker::new(snapshot, demo, side, quick);
    let mut receiver = receiver;
    loop {
        let selection = ui.show(&mut receiver)?;
        if demo {
            return Ok(());
        }
        if !side {
            receiver.take();
        }
        if let Some(data) = selection {
            attach(&data, ui.switching())?;
        } else {
            break;
        }
        if !side {
            break;
        }
    }
    Ok(())
}
pub fn paste(pane: &str) -> Result<()> {
    ensure!(
        pane.strip_prefix('%')
            .is_some_and(|n| n.parse::<u32>().is_ok()),
        "Invalid pane"
    );
    let lookup = || local(&["display-message", "-p", "-t", pane, "#{@dev-port}"]);
    let port = lookup()?;
    port.parse::<u16>()?;
    let data = if cfg!(target_os = "macos") {
        Command::new("osascript")
            .args(["-l", "JavaScript", "-e", include_str!("../clipboard.js")])
            .output()?
    } else if env::var_os("WAYLAND_DISPLAY").is_some() {
        Command::new("wl-paste")
            .args(["-t", "image/png"])
            .output()?
    } else {
        Command::new("xclip")
            .args(["-selection", "clipboard", "-t", "image/png", "-o"])
            .output()?
    };
    ensure!(lookup()? == port, "Pane changed");
    if !data.status.success() || data.stdout.is_empty() {
        local(&["send-keys", "-t", pane, "C-v"])?;
    } else {
        ensure!(
            data.stdout.len() <= 32 * 1024 * 1024,
            "Image exceeds 32 MiB"
        );
        send(&["paste", &port], &data.stdout)?;
    }
    Ok(())
}

pub fn active_port() -> Result<String> {
    Ok(local(&["list-panes", "-F", "#{@dev-port}"])?
        .lines()
        .find(|l| !l.is_empty())
        .unwrap_or("")
        .into())
}
pub fn toggle_current(enable: bool) -> Result<()> {
    if env::var_os("TMUX").is_none() {
        return Ok(());
    }
    let panes = local(&["list-panes", "-F", "#{pane_id}|#{@dev-side}|#{@dev-port}"])?;
    let mut main = None;
    for line in panes.lines() {
        let fields = line.split('|').collect::<Vec<_>>();
        if fields.len() != 3 {
            continue;
        }
        if fields[1] == "1" {
            if !enable && current().as_deref() != Some(fields[0]) {
                local(&["kill-pane", "-t", fields[0]])?;
            }
            return Ok(());
        }
        if !fields[2].is_empty() {
            main = Some(fields[0])
        }
    }
    if enable && let Some(id) = main {
        sidebar(id)?;
    }
    Ok(())
}

pub fn direct() -> Result<(Snapshot, Receiver<Update>)> {
    let child = ssh()
        .arg("-T")
        .arg(host()?)
        .arg(HELPER)
        .arg("dashboard")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()?;
    subscribe(child)
}
