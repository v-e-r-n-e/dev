//! Native mode shares the session engine with the SSH helper. Only the way
//! requests reach it changes. Server processes keep one location. The
//! picker scopes each operation to the machine that owns the session.
use super::*;
use std::cell::Cell;
thread_local! { static LOCAL:Cell<bool>=const {Cell::new(false)}; }
pub fn enable() {
    LOCAL.set(true);
}
pub fn active() -> bool {
    LOCAL.get()
}
pub fn at<T>(local: bool, f: impl FnOnce() -> T) -> T {
    struct Guard(bool);
    impl Drop for Guard {
        fn drop(&mut self) {
            LOCAL.set(self.0)
        }
    }
    let _guard = Guard(LOCAL.replace(local));
    f()
}
pub fn machine(local: bool) -> String {
    let path = root().join(if local { "local-name" } else { "remote-name" });
    if let Ok(value) = fs::read_to_string(path)
        && !value.trim().is_empty()
    {
        return clean(&value);
    }
    if local {
        checked(Command::new("hostname").arg("-s")).unwrap_or_else(|_| label().into())
    } else {
        client::host()
            .unwrap_or_else(|_| "SSH".into())
            .rsplit('@')
            .next()
            .unwrap_or("SSH")
            .to_string()
    }
}
pub fn flag() -> &'static str {
    if active() { "--local" } else { "--remote" }
}
pub fn label() -> &'static str {
    if cfg!(target_os = "macos") {
        "This Mac"
    } else {
        "This computer"
    }
}
pub fn root() -> PathBuf {
    home().join(".config/dev")
}
pub fn remote() -> bool {
    env::var_os("DEV_HOST").is_some() || root().join("host").exists()
}
pub fn default_local() -> bool {
    env::var_os("DEV_HOST").is_none()
        && (fs::read_to_string(root().join("default")).is_ok_and(|s| s.trim() == "local")
            || !remote())
}
// A terminal on the SSH server itself can use the installed helper directly.
// Pin this choice so an open picker never sends an action to a different pool.
pub fn service() -> bool {
    static SERVICE: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *SERVICE.get_or_init(|| root().join("local-service").is_file())
}
pub fn local_id() -> &'static str {
    if service() { "service" } else { "local" }
}
pub fn ready() -> bool {
    service()
        || (root().join("local/workspace").is_file() && root().join("local/agents.toml").is_file())
}
pub fn helper() -> Result<Command> {
    if let Ok(expected) = env::var("DEV_EXPECTED_LOCAL") {
        ensure!(expected == local_id(), "Local service changed. Reopen Dev.");
    }
    let mut cmd = if service() {
        let helper = home().join(client::HELPER);
        ensure!(
            helper
                .metadata()
                .is_ok_and(|m| m.is_file() && m.permissions().mode() & 0o111 != 0),
            "The configured Dev service needs ~/.local/libexec/dev-session."
        );
        Command::new(helper)
    } else {
        let mut cmd = Command::new(env::current_exe()?);
        cmd.arg("--local-server");
        cmd
    };
    cmd.env_remove("TMUX")
        .env_remove("TMUX_PANE")
        .env_remove("DEV_INITIAL_PICKER");
    Ok(cmd)
}
pub fn start() -> Result<()> {
    // Use a dedicated server with no anchor shell. tmux forks its own daemon.
    let path = state().join("tmux.conf");
    private(&path, include_bytes!("../tmux.conf"))?;
    checked(hub::tm().arg("-f").arg(path).args([
        "start-server",
        ";",
        "set-option",
        "-g",
        "exit-empty",
        "off",
    ]))
    .context("Could not start local tmux. Install tmux 3.3 or newer and check your PATH.")?;
    let name = machine(true)
        .chars()
        .filter(|c| c.is_ascii_alphanumeric() || "._-".contains(*c))
        .take(48)
        .collect::<String>();
    checked(hub::tm().args(["set-option", "-g", "@dev-host", &name]))?;
    Ok(())
}
pub fn local_config() -> Result<toml::Value> {
    let mut value: toml::Value = toml::from_str(include_str!("../agents.toml"))?;
    for (_, entry) in value["agents"]
        .as_table_mut()
        .context("Missing profiles")?
        .iter_mut()
    {
        entry["warm"] = 0.into();
    }
    if let Ok(shell) = env::var("SHELL")
        && Path::new(&shell).is_absolute()
        && Path::new(&shell).is_file()
    {
        value["agents"]["shell"]["command"] = toml::Value::Array(vec![shell.into(), "-il".into()]);
    }
    Ok(value)
}
pub fn discover() -> Result<Vec<(String, String)>> {
    let file = root().join("local/agents.toml");
    let source = if file.exists() {
        fs::read_to_string(file)?
    } else {
        toml::to_string(&local_config()?)?
    };
    let catalog = hub::Catalog::parse(&source)?;
    let mut list = catalog
        .agents
        .into_iter()
        .filter(|(_, a)| a.installed())
        .map(|(id, a)| (id, a.name))
        .collect::<Vec<_>>();
    list.sort_by_key(|(id, _)| {
        ["codex", "claude", "agy", "opencode", "pi", "shell"]
            .iter()
            .position(|v| v == id)
            .unwrap_or(10)
    });
    Ok(list)
}
pub fn configure(folder: &str, agent: &str, warm: bool) -> Result<()> {
    let dir = expand(folder);
    ensure!(
        dir.is_absolute() && dir.is_dir(),
        "Choose an existing folder using ~ or an absolute path."
    );
    let cfg = root().join("local");
    let file = cfg.join("agents.toml");
    if file.exists() {
        hub::Catalog::parse(&fs::read_to_string(&file)?)?.agent(agent, false)?;
    } else {
        let mut value = local_config()?;
        if warm {
            value["agents"][agent]["warm"] = 1.into();
        }
        let data = toml::to_string_pretty(&value)?;
        hub::Catalog::parse(&data)?.agent(agent, false)?;
        private(&file, data.as_bytes())?;
    }
    private(
        &home().join(".local/state/dev/local/agent"),
        agent.as_bytes(),
    )?;
    private(&cfg.join("workspace"), folder.as_bytes())?;
    Ok(())
}
pub fn check_tmux() -> Result<()> {
    let mut cmd = Command::new("tmux");
    let version=checked(cmd.arg("-V")).context("Install tmux first. On macOS use brew install tmux. On Debian or Ubuntu use apt install tmux.")?;
    let mut pieces = version
        .split(|c: char| !c.is_ascii_digit())
        .filter_map(|s| s.parse::<u32>().ok());
    ensure!(
        (pieces.next().unwrap_or(0), pieces.next().unwrap_or(0)) >= (3, 3),
        "Update tmux to 3.3 or newer."
    );
    Ok(())
}
pub fn start_worker() -> Result<()> {
    // No system service or login item. Only useful while local sessions exist.
    helper()?
        .arg("maintain")
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .process_group(0)
        .spawn()?;
    Ok(())
}
pub fn maintain() -> Result<()> {
    mkdir(&state())?;
    let lock = fs::OpenOptions::new()
        .create(true)
        .truncate(false)
        .write(true)
        .mode(0o600)
        .open(state().join("worker.lock"))?;
    if lock.try_lock().is_err() {
        return Ok(());
    }
    let exe = env::current_exe()?;
    let built = exe.metadata()?.modified()?;
    loop {
        if !ready() || exe.metadata()?.modified()? != built {
            return Ok(());
        }
        if checked(hub::tm().args(["show-options", "-g"])).is_err() {
            return Ok(());
        }
        hub::main(&["ensure".into()])?;
        if checked(hub::tm().args(["list-sessions", "-F", "#{session_id}"]))?.is_empty() {
            return Ok(());
        }
        std::thread::sleep(Duration::from_secs(15));
    }
}
#[cfg(target_os = "macos")]
pub fn available_memory() -> u64 {
    let Ok(output) = checked(&mut Command::new("/usr/bin/vm_stat")) else {
        return 0;
    };
    vm_mib(&output)
}
#[cfg(any(target_os = "macos", test))]
fn vm_mib(raw: &str) -> u64 {
    let page = raw
        .lines()
        .next()
        .unwrap_or("")
        .split_whitespace()
        .find_map(|n| n.parse::<u64>().ok())
        .unwrap_or(0);
    let pages = raw
        .lines()
        .filter_map(|line| {
            let (name, n) = line.split_once(':')?;
            matches!(name, "Pages free" | "Pages inactive")
                .then(|| n.trim().trim_end_matches('.').parse::<u64>().ok())
                .flatten()
        })
        .sum::<u64>();
    pages.saturating_mul(page) / 1048576
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn blank_profiles_do_not_run_anything() {
        let v = local_config().unwrap();
        assert!(
            v["agents"]
                .as_table()
                .unwrap()
                .values()
                .all(|a| a["warm"].as_integer() == Some(0))
        );
    }
    #[test]
    fn apple_memory_handles_both_page_sizes() {
        for (pagesize, expected) in [(4096, 8), (16384, 32)] {
            assert_eq!(
                vm_mib(&format!(
                    "Mach Virtual Memory Statistics: (page size of {pagesize} bytes)\nPages free: 1024.\nPages inactive: 1024.\nPages active: 10000."
                )),
                expected
            );
        }
        assert_eq!(vm_mib(""), 0);
    }
}
