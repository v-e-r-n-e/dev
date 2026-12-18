use super::*;
use std::{
    hash::{DefaultHasher, Hash, Hasher},
    net::TcpListener,
    process::Child,
    sync::OnceLock,
    sync::mpsc::{self, Receiver},
    thread,
};

pub const HELPER: &str = ".local/libexec/dev-session";
pub fn configured_host() -> Result<String> {
    let h = env::var("DEV_HOST")
        .ok()
        .or_else(|| fs::read_to_string(native::root().join("host")).ok())
        .context("Set DEV_HOST or ~/.config/dev/host to an SSH destination")?
        .trim()
        .to_string();
    validate_destination(&h)?;
    Ok(h)
}

// A running picker may keep a dashboard for hours. A later setup in another
// terminal must never redirect actions on those cached rows.
pub fn host() -> Result<String> {
    static PIN: OnceLock<String> = OnceLock::new();
    let destination = configured_host()?;
    let expected = PIN.get_or_init(|| {
        env::var("DEV_EXPECTED_HOST")
            .ok()
            .filter(|s| !s.is_empty())
            .unwrap_or_else(|| destination.clone())
    });
    ensure!(
        expected == &destination,
        "SSH destination changed. Reopen Dev."
    );
    Ok(destination)
}

// tmux starts windows from the server's environment, which can predate this picker.
fn child_destination() -> Result<String> {
    if native::active() {
        Ok(format!("DEV_EXPECTED_LOCAL={}", native::local_id()))
    } else {
        Ok(format!("DEV_EXPECTED_HOST={}", host()?))
    }
}

fn endpoint() -> Result<String> {
    if native::active() {
        return Ok(native::local_id().into());
    }
    let mut hash = DefaultHasher::new();
    host()?.hash(&mut hash);
    Ok(format!("{:016x}", hash.finish()))
}

pub fn validate_destination(destination: &str) -> Result<()> {
    ensure!(
        !destination.is_empty()
            && !destination.starts_with('-')
            && !destination.contains(['/', '\\'])
            && !destination.contains(char::is_whitespace)
            && !destination.chars().any(char::is_control)
            && !destination.starts_with('@')
            && !destination.ends_with('@')
            && destination.matches('@').count() <= 1
            && !destination
                .split_once('@')
                .is_some_and(|(user, _)| user.contains(':')),
        "Use an SSH alias or user@host. No password, flags or URL."
    );
    Ok(())
}
fn ssh_hint(stderr: &str) -> &'static str {
    let reason = stderr.to_lowercase();
    if reason.contains("host key") || reason.contains("identification has changed") {
        "Verify the host key independently, then connect with ssh before retrying."
    } else if reason.contains("permission denied") || reason.contains("authentication failed") {
        "SSH sign-in failed. Check the user and key with ssh -o BatchMode=yes."
    } else if reason.contains("resolve hostname") || reason.contains("name or service not known") {
        "Unknown host. Check the alias in ~/.ssh/config or your private network."
    } else if reason.contains("dev-session") {
        "SSH connected. Run ./install host from the Dev checkout on Linux."
    } else {
        "Cannot reach Dev. Check SSH access and the host service in docs/ssh.md."
    }
}
pub fn check_host(destination: &str, mut poll: impl FnMut() -> Result<()>) -> Result<()> {
    validate_destination(destination)?;
    let mut child = ssh()
        .args(["-o", "BatchMode=yes", "-T", destination, HELPER, "picker"])
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .context("Cannot start ssh. Install OpenSSH and check your PATH.")?;
    // Drain both pipes while polling. Never show raw host output in setup.
    let mut stdout = child.stdout.take().unwrap();
    let mut stderr = child.stderr.take().unwrap();
    let read = thread::spawn(move || {
        let mut bytes = vec![];
        stdout.read_to_end(&mut bytes).map(|_| bytes)
    });
    let errors = thread::spawn(move || {
        let mut bytes = vec![];
        stderr.read_to_end(&mut bytes).map(|_| bytes)
    });
    let start = Instant::now();
    loop {
        if let Some(status) = child.try_wait()? {
            let out = read
                .join()
                .map_err(|_| anyhow::anyhow!("Cannot read dashboard"))??;
            let err = errors
                .join()
                .map_err(|_| anyhow::anyhow!("Cannot read SSH status"))??;
            ensure!(
                status.success(),
                "{}",
                ssh_hint(&String::from_utf8_lossy(&err))
            );
            let _: Snapshot = serde_json::from_slice(&out)
                .context("Unexpected dashboard. Check shell banners and Dev versions.")?;
            return Ok(());
        }
        let status = poll().and_then(|_| {
            ensure!(
                start.elapsed() < Duration::from_secs(15),
                "SSH timed out. Check the network and host service."
            );
            Ok(())
        });
        if let Err(e) = status {
            let _ = child.kill();
            let _ = child.wait();
            return Err(e);
        }
    }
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
    let mut cmd = if native::active() {
        native::helper()?
    } else {
        let mut s = ssh();
        s.arg("-T").arg(host()?).arg(HELPER);
        s
    };
    if native::active() {
        cmd.args(args);
    } else {
        cmd.arg(shlex::try_join(args.iter().copied())?);
    }
    let mut child = cmd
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
    let port = tab.port.to_string();
    let created = tab.created.to_string();
    let mut args = vec!["close-picker", &tab.target, &port];
    // Older helpers omit creation time. Keep their original close protocol.
    if tab.created != 0 {
        args.extend([tab.pane.as_str(), created.as_str()]);
    }
    Ok(serde_json::from_slice(&send(&args, &[])?)?)
}
// The local fanout protocol must distinguish a reading from a session list.
// Both payload structs accept missing fields, so their shape is ambiguous.
#[derive(Serialize, Deserialize)]
pub enum Update {
    List(Box<Snapshot>),
    Meter(Meter),
    Offline,
}
struct Channel(Child);
impl Drop for Channel {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}
fn subscribe(child: Child) -> Result<(Snapshot, Receiver<Update>)> {
    subscribe_with_timeout(child, Duration::from_secs(15))
}

fn subscribe_with_timeout(child: Child, timeout: Duration) -> Result<(Snapshot, Receiver<Update>)> {
    // Keep ownership here so every error, including a silent helper, kills
    // and reaps the process. Preserve bytes buffered after the initial line.
    let mut channel = Channel(child);
    let mut out = io::BufReader::new(channel.0.stdout.take().unwrap()).lines();
    let (ready, first) = mpsc::sync_channel(1);
    thread::spawn(move || {
        let line = out.next();
        let _ = ready.send((line, out));
    });
    let (line, mut out) = first
        .recv_timeout(timeout)
        .context("Dashboard connection timed out")?;
    let initial = line.context("No dashboard response. Check SSH and the host installation.")??;
    let data: Snapshot = serde_json::from_str(&initial).context("Invalid dashboard response")?;
    let modern = data.monitor;
    let local = native::active();
    let (tx, rx) = mpsc::sync_channel(8);
    thread::spawn(move || {
        let mut listen = || -> Result<()> {
            let stdin = channel.0.stdin.as_mut().unwrap();
            for n in 1u64.. {
                thread::sleep(Duration::from_millis(950));
                let at = Instant::now();
                writeln!(stdin, "{}", if modern { "?2" } else { "?" })?;
                let line = out.next().context("Closed")??;
                let mut sample: Meter = if modern {
                    serde_json::from_str(&line)?
                } else {
                    let [cpu, down, up]: [Option<u64>; 3] = serde_json::from_str(&line)?;
                    Meter {
                        cpu: if local { None } else { cpu },
                        down,
                        up,
                        stamp: monitor::now(),
                        ..Meter::default()
                    }
                };
                if !local {
                    sample.latency = Some(at.elapsed().as_millis().max(1) as u64);
                }
                tx.send(Update::Meter(sample))?;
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
    native::root().join("tabs").is_file()
}
pub fn enable_tabs(enable: bool) -> Result<()> {
    let path = native::root().join("tabs");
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
            "-e",
            &child_destination()?,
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
            &env::current_exe()?.to_string_lossy(),
            native::flag(),
            "--sidebar",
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
    // A standalone terminal needs the same key handling as an existing
    // tmux pane. Only the disposable outer client goes away on disconnect.
    if env::var_os("TMUX").is_none() && home().join(".local/libexec/dev-shortcuts.conf").is_file() {
        native::check_tmux()?;
        let mut desktop = Command::new("tmux");
        desktop
            .args([
                "-L",
                &format!("dev-desk-{}", std::process::id()),
                "-f",
                "/dev/null",
                "new-session",
                "-e",
                &child_destination()?,
                "-s",
                "desk",
                "-n",
                "dev",
            ])
            .arg(env::current_exe()?)
            .args([
                native::flag(),
                "--join",
                target,
                &port.to_string(),
                ";",
                "set-option",
                "destroy-unattached",
                "on",
                ";",
                "set-option",
                "status",
                "off",
                ";",
                "set-option",
                "mouse",
                "on",
                ";",
                "set-option",
                "-s",
                "escape-time",
                "15",
            ]);
        return Err(desktop.exec().into());
    }
    let forward = format!("127.0.0.1:{port}:127.0.0.1:{port}");
    let destination = if native::active() {
        String::new()
    } else {
        host()?
    };
    let free = !native::active() && TcpListener::bind(("127.0.0.1", port)).is_ok();
    let mut cmd = if native::active() {
        let mut c = native::helper()?;
        c.arg(target).arg(port.to_string());
        c
    } else {
        let mut c = ssh();
        c.arg("-tt");
        if free {
            c.args(["-L", &forward]);
        }
        c.arg(&destination)
            .arg(HELPER)
            .arg(shlex::try_quote(target)?.as_ref())
            .arg(port.to_string());
        c
    };
    let pane = current();
    if let Some(p) = &pane {
        install_keys()?;
        local(&[
            "set-option",
            "-p",
            "-t",
            p,
            "@dev-local",
            if native::active() { "1" } else { "0" },
        ])?;
        local(&["set-option", "-p", "-t", p, "@dev-endpoint", &endpoint()?])?;
        local(&["set-option", "-p", "-t", p, "@dev-port", &port.to_string()])?;
        local(&["set-option", "-p", "-t", p, "@dev-target", target])?;
        if tabs_enabled() {
            let _ = sidebar(p);
        }
    }
    let status = cmd.spawn().and_then(|mut child| {
        let _ = record_visit(target, port);
        child.wait()
    });
    if free {
        let _ = ssh()
            .args(["-O", "cancel", "-L", &forward, &destination])
            .output();
    }
    if let Some(p) = pane {
        let _ = local(&["set-option", "-pu", "-t", &p, "@dev-local"]);
        let _ = local(&["set-option", "-pu", "-t", &p, "@dev-port"]);
        let _ = local(&["set-option", "-pu", "-t", &p, "@dev-endpoint"]);
        let _ = local(&["set-option", "-pu", "-t", &p, "@dev-target"]);
        if let Ok(all) = local(&["list-panes", "-t", &p, "-F", "#{pane_id} #{@dev-side}"]) {
            for line in all.lines() {
                if let Some(id) = line.strip_suffix(" 1") {
                    let _ = local(&["kill-pane", "-t", id]);
                }
            }
        }
    }
    ensure!(status?.success(), "Session ended. Reopen dev to refresh.");
    Ok(())
}
// Kept on the client. Pane output and dashboard refreshes never record visits.
// Endpoints are opaque, and the bounded file contains no titles or paths.
type Visits = std::collections::BTreeMap<String, u64>;
fn visits_path() -> PathBuf {
    home().join(".local/state/dev/visits.json")
}
fn visits() -> Visits {
    fs::read(visits_path())
        .ok()
        .and_then(|b| serde_json::from_slice(&b).ok())
        .unwrap_or_default()
}
fn record_visit(target: &str, port: u16) -> Result<()> {
    use std::os::unix::fs::OpenOptionsExt;
    let path = visits_path();
    mkdir(path.parent().unwrap())?;
    let lock = fs::OpenOptions::new()
        .write(true)
        .create(true)
        .truncate(false)
        .mode(0o600)
        .open(path.with_extension("lock"))?;
    lock.lock()?;
    let mut history = visits();
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)?
        .as_micros() as u64;
    history.insert(format!("{}|{target}|{port}", endpoint()?), now);
    if history.len() > 512
        && let Some((id, _)) = history.iter().min_by_key(|(_, v)| *v)
    {
        history.remove(&id.clone());
    }
    private(&path, &serde_json::to_vec(&history)?)
}
pub fn apply_visits(tabs: &mut [Tab], local: bool) {
    let Ok(host) = native::at(local, endpoint) else {
        return;
    };
    let history = visits();
    for t in tabs {
        let key = format!("{host}|{}|{}", t.target, t.port);
        t.visited = history
            .get(&key)
            .copied()
            .filter(|v| *v / 1_000_000 >= t.created)
            .unwrap_or(0);
    }
}
// Keep tmux's visit order for windows opened before client visit tracking.
// Window indices are only tie breakers. They never supply a wall clock time.
fn switch_history(ui: &mut ui::Picker) -> Result<()> {
    let pane = current().context("No picker pane")?;
    let panes = local(&[
        "list-panes",
        "-s",
        "-t",
        &pane,
        "-F",
        "#{window_id}|#{@dev-previous}|#{window_stack_index}|#{@dev-port}|#{@dev-target}|#{@dev-endpoint}",
    ])?;
    // Ctrl-N keeps the same window ordering, but starts on New session.
    let focus_previous = env::var("DEV_PICKER_FOCUS").as_deref() != Ok("new");
    let remote = native::at(false, endpoint).ok();
    for line in panes.lines() {
        let fields = line.split('|').collect::<Vec<_>>();
        if let [id, previous, rank, port, target, host] = fields.as_slice()
            && valid_target(target)
            && let Ok(port @ 1024..) = port.parse::<u16>()
            && (*host == native::local_id() || Some(*host) == remote.as_deref())
        {
            let here = *host == native::local_id();
            if focus_previous && id == previous {
                ui.previous = Some((here, target.to_string(), port));
            }
            if let Ok(rank) = rank.parse::<u32>() {
                ui.window_rank
                    .insert((here, target.to_string(), port), rank);
            }
        }
    }
    Ok(())
}
fn switch_existing(port: u16, target: &str) -> Result<bool> {
    // Scope switching to one local session. Switching tmux clients across
    // sessions could destroy an outer session with destroy-unattached set.
    let listing = local(&[
        "list-panes",
        "-s",
        "-F",
        "#{pane_id} #{@dev-port}|#{@dev-target}|#{@dev-endpoint}",
    ])?;
    let expected = format!("{port}|{target}|{}", endpoint()?);
    for line in listing.lines() {
        if let Some((id, n)) = line.split_once(' ')
            && n == expected
        {
            local(&["select-window", "-t", id])?;
            local(&["select-pane", "-t", id])?;
            let _ = record_visit(target, port);
            return Ok(true);
        }
    }
    Ok(false)
}
fn attach(data: &Value, mode: &str) -> Result<()> {
    let target = text(data, "target");
    let port = serde_json::from_value::<u16>(data["port"].clone())?;
    ensure!(valid_target(&target) && port >= 1024, "Invalid response");
    if env::var_os("TMUX").is_some() {
        if matches!(mode, "--switch" | "--sidebar" | "inbox") && switch_existing(port, &target)? {
            return Ok(());
        }
        if mode == "--sidebar" || env::var_os("DEV_INITIAL_PICKER").is_none() {
            local(&[
                "new-window",
                "-e",
                &child_destination()?,
                "-n",
                "dev",
                &env::current_exe()?.to_string_lossy(),
                native::flag(),
                "--join",
                &target,
                &port.to_string(),
            ])?;
            return Ok(());
        }
    }
    join(&target, port)
}
pub fn dashboard() -> Result<(Snapshot, Receiver<Update>)> {
    if env::var_os("DEV_NO_FEED").is_some() {
        direct()
    } else {
        crate::feed::connect().or_else(|_| direct())
    }
}
// A picker can share a tmux session with other pickers and ordinary shells.
// Mark only a live full picker, and remember which one opened each report.
struct PickerOrigin(String);
impl PickerOrigin {
    fn mark() -> Result<Self> {
        let pane = current().context("Missing picker pane")?;
        let pid = std::process::id().to_string();
        local(&["set-option", "-p", "-t", &pane, "@dev-picker", &pid])?;
        Ok(Self(format!("{pane}:{pid}")))
    }
}
impl Drop for PickerOrigin {
    fn drop(&mut self) {
        if let Some((pane, _)) = self.0.split_once(':') {
            let _ = local(&["set-option", "-pu", "-t", pane, "@dev-picker"]);
        }
    }
}
#[derive(Default)]
pub struct ToolWindows {
    origin: Option<PickerOrigin>,
}

impl ToolWindows {
    pub fn open(&mut self, which: &str, full_picker: bool) -> Result<()> {
        if full_picker && self.origin.is_none() {
            self.origin = Some(PickerOrigin::mark()?);
        }
        let source = self.origin.as_ref().map_or("auto", |p| p.0.as_str());
        let windows = local(&["list-windows", "-F", "#{window_id} #{@dev-tool}"])?;
        if let Some((id, _)) = windows
            .lines()
            .filter_map(|r| r.split_once(' '))
            .find(|(_, name)| *name == which)
        {
            return present(id, which, source);
        }
        let exe = env::current_exe()?;
        let path = exe.to_string_lossy();
        if let Some(location) = which.strip_prefix("stats-") {
            let id = local(&[
                "new-window",
                "-d",
                "-P",
                "-F",
                "#{window_id}",
                "-n",
                "Stats",
                &path,
                "stats",
                location,
            ])?;
            return present(&id, which, source);
        }

        // The new report selects itself after flushing its first frame. Keep
        // the picker visible while it starts, including on a cold launch.
        let origin = format!("DEV_REPORT_ORIGIN={source}");
        local(&[
            "new-window",
            "-d",
            "-e",
            &origin,
            "-n",
            "Drawdown",
            &path,
            which,
        ])?;
        Ok(())
    }
}

fn present(id: &str, which: &str, source: &str) -> Result<()> {
    local(&[
        "set-option",
        "-w",
        "-t",
        id,
        "@dev-tool",
        which,
        ";",
        "set-option",
        "-w",
        "-t",
        id,
        "@dev-origin",
        source,
        ";",
        "select-window",
        "-t",
        id,
    ])?;
    Ok(())
}

pub fn report_painted(which: &str) -> Result<()> {
    if let (Ok(source), Some(pane)) = (env::var("DEV_REPORT_ORIGIN"), current()) {
        present(&pane, which, &source)?;
    }
    Ok(())
}

pub fn focus_picker() -> bool {
    let Some(pane) = current() else { return false };
    let Ok(origin) = local(&["display-message", "-p", "-t", &pane, "#{@dev-origin}"]) else {
        return false;
    };
    if origin.is_empty() {
        return false;
    }
    let Ok(panes) = local(&[
        "list-panes",
        "-s",
        "-t",
        &pane,
        "-F",
        "#{pane_id}:#{@dev-picker}",
    ]) else {
        return false;
    };
    let Some((target, _)) =
        panes
            .lines()
            .filter_map(|line| line.split_once(':'))
            .find(|(id, pid)| {
                !pid.is_empty()
                    && *id != pane
                    && (origin == "auto" || origin == format!("{id}:{pid}"))
            })
    else {
        return false;
    };
    local(&[
        "select-window",
        "-t",
        target,
        ";",
        "select-pane",
        "-t",
        target,
    ])
    .is_ok()
}

// Direct launches and reports whose original picker exited have no parent
// to focus. Replace the report after restoring the terminal, without nesting.
pub fn resume_picker(demo: bool) -> Result<()> {
    let mut cmd = Command::new(env::current_exe()?);
    cmd.env_remove("DEV_REPORT_ORIGIN");
    if demo {
        cmd.arg("--demo");
    }
    if let Some(pane) = current()
        && local(&["display-message", "-p", "-t", &pane, "#{@dev-origin}"])
            .is_ok_and(|s| !s.is_empty())
    {
        local(&[
            "set-option",
            "-wu",
            "-t",
            &pane,
            "@dev-tool",
            ";",
            "set-option",
            "-wu",
            "-t",
            &pane,
            "@dev-origin",
            ";",
            "rename-window",
            "-t",
            &pane,
            "dev",
        ])?;
    }
    Err(cmd.exec().into())
}

// The menu extra checks this short-lived marker before posting a banner.
// Never write question text or replies to disk.
pub struct Viewing(PathBuf);
impl Viewing {
    pub fn begin(id: &str) -> Option<Self> {
        if !ui::valid_question_id(id) {
            return None;
        }
        let path = home()
            .join(".local/state/dev/viewing")
            .join(std::process::id().to_string());
        private(&path, id.as_bytes()).ok()?;
        Some(Self(path))
    }
}
impl Drop for Viewing {
    fn drop(&mut self) {
        let _ = fs::remove_file(&self.0);
    }
}
pub fn inbox(question: Option<String>) -> Result<()> {
    run_picker("inbox", question)
}
pub fn run(mode: &str) -> Result<()> {
    run_picker(mode, None)
}
fn run_picker(mode: &str, question: Option<String>) -> Result<()> {
    let demo = mode.starts_with("--demo");
    let side = matches!(mode, "--sidebar" | "--demo-tabs");
    let inbox = matches!(mode, "inbox" | "--demo-inbox");
    let stats = matches!(
        mode,
        "stats" | "stats-local" | "stats-remote" | "--demo-stats"
    );
    let combined = !demo && mode != "--single" && native::remote();
    let (snapshot, mut receiver) = if demo {
        (ui::fixture(), None)
    } else {
        match dashboard() {
            Ok((s, rx)) => (s, Some(rx)),
            Err(_) if combined && !native::active() && native::ready() => {
                native::enable();
                let (s, rx) = dashboard()?;
                (s, Some(rx))
            }
            Err(_) if inbox => (Snapshot::default(), None),
            Err(e) => return Err(e),
        }
    };
    // A stats window only needs the host feeds, never a second queue poller.
    let mut ui = ui::Picker::new(snapshot, demo, side || stats);
    if mode == "--switch" {
        let _ = switch_history(&mut ui);
    }
    if inbox {
        ui.start_inbox(!demo && receiver.is_none());
        ui.initial_question = question;
    }
    if stats {
        let local = match mode {
            "stats-local" => true,
            "stats-remote" | "--demo-stats" => false,
            _ => native::active(),
        };
        ui.start_stats(local);
    }
    if combined {
        ui.combined = true;
        if native::active() || native::ready() {
            ui.connect_other();
        }
    }
    loop {
        let selection = ui.show(&mut receiver)?;
        if ui.change_location {
            // Restore the outer terminal before entering the setup screen.
            let launch = ui.after_setup.take();
            if let Some(place) = ui::setup(Some(!native::active()), false, launch.as_deref())? {
                if launch.is_some() && place == ui::Place::Local {
                    return native::at(true, || {
                        let chosen = fs::read_to_string(state().join("agent"))?;
                        let data = rpc(json!({"action":"open","agent":chosen.trim()}))?;
                        attach(&data, mode)
                    });
                }
                let local = place == ui::Place::Local;
                let next_mode = if mode == "--switch" { "--switch" } else { "" };
                drop(receiver);
                drop(ui);
                return native::at(local, || run(next_mode));
            }
            ui.change_location = false;
            continue;
        }
        if demo {
            return Ok(());
        }
        if !side {
            receiver.take();
        }
        if let Some(data) = selection {
            let destination = data["local"].as_bool().unwrap_or_else(native::active);
            native::at(destination, || attach(&data, mode))?;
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
    let lookup = || -> Result<String> {
        let record = local(&[
            "display-message",
            "-p",
            "-t",
            pane,
            "#{@dev-port}|#{@dev-endpoint}|#{pane_active}|#{window_active}|#{pane_in_mode}",
        ])?;
        let (port, flags) = record.split_once('|').context("Missing pane")?;
        ensure!(
            flags == format!("{}|1|1|0", endpoint()?),
            "Select a live Dev pane"
        );
        Ok(port.to_owned())
    };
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
    let mut cmd = if native::active() {
        native::helper()?
    } else {
        let mut c = ssh();
        c.arg("-T").arg(host()?).arg(HELPER);
        c
    };
    let child = cmd
        .arg("dashboard")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()?;
    subscribe(child)
}

#[cfg(test)]
mod connection_tests {
    use super::*;

    #[test]
    fn silent_dashboard_is_stopped_and_reaped() -> Result<()> {
        let child = Command::new("sleep")
            .arg("30")
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()?;
        let pid = child.id();
        let result = subscribe_with_timeout(child, Duration::from_millis(100));
        let Err(error) = result else {
            panic!("silent dashboard unexpectedly opened");
        };
        assert!(error.to_string().contains("timed out"));
        // A zombie would still appear in ps.
        assert!(
            !Command::new("ps")
                .args(["-p", &pid.to_string()])
                .stdout(Stdio::null())
                .status()?
                .success()
        );
        Ok(())
    }
}
