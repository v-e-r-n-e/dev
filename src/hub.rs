use super::*;
use std::{
    collections::{BTreeMap, HashMap},
    net::TcpListener,
    thread,
};

#[derive(Clone, Deserialize, Serialize, Debug, Default)]
#[serde(default, deny_unknown_fields)]
pub(crate) struct Agent {
    pub name: String,
    pub command: Vec<String>,
    color: String,
    warm: usize,
    pub prompt: Option<Vec<String>>,
    ready: Vec<String>,
    images: Option<bool>,
}
impl Agent {
    pub(crate) fn installed(&self) -> bool {
        let exe = expand(&self.command[0]);
        env::split_paths(&env::var_os("PATH").unwrap_or_default())
            .chain([home().join(".local/bin"), home().join(".cargo/bin")])
            .any(|dir| {
                dir.join(&exe)
                    .metadata()
                    .is_ok_and(|m| m.is_file() && m.permissions().mode() & 0o111 != 0)
            })
    }
}
#[derive(Deserialize, Default)]
#[serde(default, deny_unknown_fields)]
struct Limits {
    memory_mib: Option<u64>,
    reserve_mib: Option<u64>,
}
#[derive(Deserialize)]
pub(crate) struct Catalog {
    #[serde(default)]
    pool: Limits,
    pub agents: BTreeMap<String, Agent>,
}
fn contents() -> Result<String> {
    match fs::read_to_string(config().join("agents.toml")) {
        Err(e) if e.kind() == io::ErrorKind::NotFound => {
            Ok(include_str!("../agents.toml").to_string())
        }
        r => Ok(r?),
    }
}
impl Catalog {
    pub(crate) fn parse(raw: &str) -> Result<Self> {
        let c: Self = toml::from_str(raw)
            .map_err(|_| anyhow::anyhow!("Check ~/.config/dev/agents.toml syntax"))?;
        ensure!(
            !c.agents.is_empty() && c.agents.len() <= 24,
            "Use 1–24 profiles"
        );
        for (k, a) in &c.agents {
            ensure!(
                !k.is_empty()
                    && k.len() <= 24
                    && k.bytes()
                        .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'_'),
                "Use simple agent IDs"
            );
            ensure!(
                !a.name.is_empty()
                    && a.name.chars().count() <= 18
                    && clean(&a.name) == a.name
                    && a.warm <= 4
                    && a.color.len() == 6
                    && u32::from_str_radix(&a.color, 16).is_ok(),
                "Invalid agent settings for {k}"
            );
            ensure!(
                !a.command.is_empty()
                    && a.command
                        .iter()
                        .chain(a.ready.iter())
                        .chain(a.prompt.iter().flatten())
                        .all(|s| !s.is_empty() && !s.chars().any(char::is_control)),
                "Invalid arguments for {k}"
            );
        }
        ensure!(
            c.agents.values().map(|a| a.warm).sum::<usize>() <= 20,
            "Maximum 20 spares"
        );
        Ok(c)
    }
    pub fn agent(&self, key: &str, task: bool) -> Result<&Agent> {
        let a = self
            .agents
            .get(key)
            .context("Choose an installed profile")?;
        ensure!(a.installed(), "{} is missing on the host", a.name);
        ensure!(
            !task || a.prompt.is_some(),
            "No task adapter for {}",
            a.name
        );
        Ok(a)
    }
}
fn add(r: &Value) -> Result<Value> {
    let name = clean(&text(r, "name"));
    let id = name
        .to_ascii_lowercase()
        .chars()
        .filter(|c| c.is_ascii_alphanumeric())
        .collect::<String>();
    let a = Agent {
        name,
        command: shlex::split(&text(r, "command")).context("Invalid quoting")?,
        color: "A6CBF5".into(),
        warm: r["warm"].as_u64().unwrap_or(0) as usize,
        prompt: r["positional"]
            .as_bool()
            .unwrap_or(false)
            .then(|| vec!["--".into()]),
        ..Agent::default()
    };
    let raw = format!("{}\n[agents.{id}]\n{}", contents()?, toml::to_string(&a)?);
    let c = Catalog::parse(&raw)?;
    c.agent(&id, false)?;
    private(&config().join("agents.toml"), raw.as_bytes())?;
    Ok(json!({"chosen":id}))
}
fn socket_command() -> Command {
    let mut cmd = Command::new("tmux");
    cmd.args([
        "-L",
        &env::var("DEV_SOCKET").unwrap_or_else(|_| {
            if native::active() {
                "dev-local".into()
            } else {
                "dev".into()
            }
        }),
    ]);
    cmd
}
pub fn tm() -> Command {
    // Noninteractive SSH often has no locale. In that case tmux replaces even
    // literal tabs in formatted output, destroying Dev's field boundaries.
    let mut cmd = socket_command();
    cmd.arg("-u");
    cmd
}
fn t(args: &[&str]) -> Result<String> {
    checked(tm().args(args))
}
fn workspace() -> PathBuf {
    expand(
        fs::read_to_string(config().join("workspace"))
            .unwrap_or_else(|_| "~/wiki".into())
            .trim(),
    )
}
fn short(path: &str) -> String {
    path.strip_prefix(&home().to_string_lossy().to_string())
        .map(|r| format!("~{r}"))
        .unwrap_or_else(|| path.into())
}
fn slug(s: &str) -> String {
    clean(s)
        .chars()
        .filter(|c| c.is_alphanumeric() || " .,+/&()'’-".contains(*c))
        .take(58)
        .collect::<String>()
        .trim()
        .to_string()
}
fn approval(s: &str) -> bool {
    matches!(
        s.trim_matches(|c: char| !c.is_alphabetic())
            .to_lowercase()
            .as_str(),
        "approve"
            | "approval"
            | "approval requested"
            | "approval required"
            | "awaiting approval"
            | "needs approval"
            | "action required"
    )
}
fn now() -> u64 {
    SystemTime::now()
        .duration_since(SystemTime::UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs()
}
fn slot_name(agent: &str, i: usize) -> String {
    if i == 1 && agent == "codex" {
        "dev-ready".into()
    } else {
        format!("dev-ready-{agent}-{i}")
    }
}
fn spare_marker(marker: &str, session: &str, agent: &str) -> bool {
    if agent.is_empty() {
        return false;
    }
    match marker {
        "1" => true,
        // Older Dev panes carry @dev-agent but no marker. Only accept exact pool slots.
        "" if session.starts_with("dev-ready") => (1..=24).any(|i| slot_name(agent, i) == session),
        _ => false,
    }
}
fn windows(c: &Catalog) -> Result<Vec<Tab>> {
    let fields = [
        "session_id",
        "window_id",
        "PORT",
        "session_name",
        "window_index",
        "session_attached",
        "window_active",
        "window_activity",
        "pane_id",
        "pane_current_command",
        "@dev-agent",
        "pane_pid",
        "session_created",
        "session_last_attached",
        "@dev-state",
        "@dev-last",
        "@dev-task",
        "@dev-source",
        "@dev-base",
        "pane_start_path",
        "pane_current_path",
        "@dev-spare",
        "?#{==:#{@dev-mail-pid},#{pane_pid}},#{@dev-unread},0",
        "pane_title",
    ];
    let fmt = fields.map(|f| format!("#{{{f}}}")).join("\t");
    let mut tabs = vec![];
    // A server kept alive by tmux -D can have no current target at boot.
    let listing = match t(&["list-windows", "-a", "-F", &fmt]) {
        Ok(rows) => rows,
        Err(_) if t(&["list-sessions", "-F", "#{session_id}"])?.is_empty() => return Ok(tabs),
        Err(error) => return Err(error),
    };
    for row in listing.lines() {
        let v = row.splitn(fields.len(), '\t').collect::<Vec<_>>();
        if v.len() != fields.len() {
            continue;
        }
        let Ok(port) = v[2].parse::<u16>() else {
            continue;
        };
        let target = format!("{}:{}", v[0], v[1]);
        if !valid_target(&target) || port < 1024 {
            continue;
        }
        let key = if !v[10].is_empty() {
            v[10]
        } else if matches!(v[9], "zsh" | "bash" | "fish" | "sh") {
            "shell"
        } else {
            v[9]
        };
        let a = c.agents.get(key);
        let mut cwd = short(v[20]);
        let title = clean(v[23]);
        let mut parts = title.split(" | ");
        let first = parts.next().unwrap_or("");
        let pending = key != "shell" && approval(first);
        let native = slug(if pending {
            parts.next().unwrap_or("")
        } else {
            first
        });
        let dir = Path::new(&cwd)
            .file_name()
            .unwrap_or_default()
            .to_string_lossy()
            .to_string();
        if title.ends_with(" | wiki") && key == "codex" {
            cwd = short(&workspace().to_string_lossy());
        }
        let placeholder = native.is_empty()
            || native.eq_ignore_ascii_case(key)
            || native.eq_ignore_ascii_case(&dir)
            || native
                == fs::read_to_string("/etc/hostname")
                    .unwrap_or_default()
                    .trim()
            || matches!(
                native.to_lowercase().as_str(),
                "openai codex"
                    | "claude code"
                    | "antigravity"
                    | "working"
                    | "thinking"
                    | "review"
                    | "completed"
                    | "done"
                    | "question"
            );
        let task = if key == "shell" {
            format!("Shell in {dir}")
        } else if !v[16].is_empty() && (v[17].is_empty() || placeholder || v[17] == native) {
            slug(v[16])
        } else if !placeholder {
            native
        } else if !v[15].is_empty() {
            slug(v[15])
        } else {
            "Waiting for a task".into()
        };
        tabs.push(Tab {
            target,
            port,
            name: format!("{}:{}", v[3], v[4]),
            is_spare: spare_marker(v[21], v[3], v[10])
                && (!v[21].is_empty() || v[14..=18].iter().all(|field| field.is_empty())),
            attached: v[5] != "0",
            active: v[6] == "1",
            activity: v[7].parse().unwrap_or(0),
            pane: v[8].into(),
            unread: v[22].parse().unwrap_or_default(),
            app: v[9].into(),
            agent: key.into(),
            pid: v[11].parse().unwrap_or(0),
            created: v[12].parse().unwrap_or(0),
            ever: !v[13].is_empty() && v[13] != "0",
            previous: v[14].into(),
            last: v[15].into(),
            base: v[18].into(),
            start_dir: v[19].into(),
            tree: if v[18].is_empty() {
                String::new()
            } else {
                v[19].into()
            },
            program: a.map_or(key, |a| &a.name).to_string(),
            color: a.map_or("9CC2CD", |a| &a.color).to_string(),
            cwd,
            task,
            pending,
            title,
            ..Tab::default()
        });
    }
    tabs.sort_by_key(|t| (t.created, t.port, t.target.clone()));
    Ok(tabs)
}
fn status(tab: &Tab, a: Option<&Agent>, screen: &str) -> &'static str {
    if tab.pending {
        return "Needs approval";
    }
    if tab.agent == "shell" && !tab.spare() {
        return "Idle";
    }
    let tail = screen
        .lines()
        .rev()
        .filter(|s| !s.trim().is_empty())
        .take(if tab.spare() { 60 } else { 12 })
        .collect::<Vec<_>>()
        .join("\n")
        .to_lowercase();
    let has = |list: &[&str]| list.iter().any(|s| tail.contains(*s));
    let title = tab.title.split(" | ").next().unwrap_or("").to_lowercase();
    if has(&[
        "not signed in",
        "sign in to",
        "select login method",
        "authentication required",
        "please log in",
        "login expired",
        "log in to",
        "invalid api key",
        "choose a login",
    ]) {
        return "Sign in";
    }
    if has(&[
        "trust project folder",
        "do not trust",
        "trust parent folder",
        "trust this folder",
        "trust the files",
        "trust this directory",
        "quick safety check",
        "trust this project",
        "select a theme",
        "connect a provider",
    ]) {
        return "Setup";
    }
    if tab.spare() {
        let age = now().saturating_sub(tab.created);
        if a.is_some_and(|s| {
            if s.ready.is_empty() {
                age >= 2 && !tail.is_empty()
            } else {
                s.ready.iter().any(|m| tail.contains(&m.to_lowercase()))
            }
        }) {
            return "Ready";
        }
        return if age >= 25 { "Check setup" } else { "Warming" };
    }
    if has(&[
        "allow this action",
        "do you want to proceed?",
        "would you like to run",
        "requires approval",
        "permission required",
        "allow once",
        "yes, and don’t ask",
    ]) {
        return "Needs approval";
    }
    if matches!(
        title.as_str(),
        "question" | "needs input" | "waiting for input"
    ) || has(&[
        "enter to select",
        "type your answer",
        "submit answers",
        "answer questions",
        "waiting for your input",
    ]) {
        return "Needs input";
    }
    if has(&[
        "esc to interrupt",
        "esc to cancel",
        "ctrl+c to interrupt",
        "esc interrupt",
        "esc to stop",
    ]) || matches!(title.as_str(), "working" | "thinking" | "running")
    {
        return "Working";
    }
    if !tab.attached
        && (matches!(tab.previous.as_str(), "Working" | "Review")
            || matches!(
                title.as_str(),
                "review" | "done" | "completed" | "ready for review"
            ))
    {
        return "Review";
    }
    "Idle"
}
fn set(tab: &Tab, key: &str, value: &str) -> Result<()> {
    t(&["set-option", "-p", "-t", &tab.pane, key, value])?;
    Ok(())
}
fn rename(tab: &mut Tab, name: &str) -> Result<()> {
    t(&[
        "rename-session",
        "-t",
        tab.target.split(':').next().unwrap(),
        name,
    ])?;
    tab.name = format!("{}:{}", name, tab.name.split(':').nth(1).unwrap_or("0"));
    Ok(())
}
fn promote(tab: &mut Tab) -> Result<()> {
    let name = format!(
        "session-{}",
        tab.target
            .split(':')
            .next()
            .unwrap()
            .trim_start_matches('$')
    );
    set(tab, "@dev-spare", "0")?;
    tab.is_spare = false;
    rename(tab, &name)
}

fn same_workspace(start: &str, expected: &Path) -> bool {
    Path::new(start)
        .canonicalize()
        .is_ok_and(|path| path.is_dir() && expected.canonicalize().is_ok_and(|dir| path == dir))
}
fn assess(tabs: &mut [Tab], c: &Catalog, maintain: bool) -> Result<()> {
    let mut counts = HashMap::<String, usize>::new();
    for tab in tabs.iter() {
        *counts.entry(tab.session().into()).or_default() += 1
    }
    // Capture all visible prompts in one tmux client. Fresh random-ish
    // delimiters keep ordinary prompt text separate. On pane churn fall back
    // to individual reads, never assign a shifted status to a neighbour.
    let mut capture = tm();
    let marker = format!(
        "__dev_{}_{:?}__",
        std::process::id(),
        SystemTime::now()
            .duration_since(SystemTime::UNIX_EPOCH)?
            .as_nanos()
    );
    let mut ids = vec![];
    for tab in tabs.iter().filter(|t| t.agent != "shell" || t.spare()) {
        if !ids.is_empty() {
            capture.arg(";");
        }
        capture.args([
            "capture-pane",
            "-p",
            "-t",
            &tab.pane,
            ";",
            "display-message",
            "-p",
            &marker,
        ]);
        ids.push(tab.pane.clone());
    }
    let mut screens = HashMap::new();
    if !ids.is_empty()
        && let Ok(output) = checked(&mut capture)
    {
        let pieces = output.split(&marker).collect::<Vec<_>>();
        if pieces.len() == ids.len() + 1 {
            for (pane, body) in ids.into_iter().zip(pieces) {
                screens.insert(pane, body.to_owned());
            }
        }
    }
    for tab in tabs {
        // Preserve an old spare as a regular session on workspace change.
        // Never hand out a warm terminal rooted in the previous project.
        if tab.spare()
            && (tab.ever
                || tab.attached
                || counts[tab.session()] > 1
                || !same_workspace(&tab.start_dir, &workspace()))
        {
            promote(tab)?
        }
        let screen = if tab.agent == "shell" && !tab.spare() {
            String::new()
        } else {
            screens
                .remove(&tab.pane)
                .unwrap_or_else(|| t(&["capture-pane", "-p", "-t", &tab.pane]).unwrap_or_default())
        };
        tab.state = status(tab, c.agents.get(&tab.agent), &screen).into();
        tab.pending = tab.state == "Needs approval";
        tab.attention = matches!(
            tab.state.as_str(),
            "Needs approval" | "Needs input" | "Review" | "Setup" | "Sign in"
        );
        if tab.spare() {
            continue;
        }
        if tab.previous != tab.state {
            let _ = set(tab, "@dev-state", &tab.state);
        }
        if maintain {
            if tab.last != tab.task && tab.task != "Waiting for a task" {
                let _ = set(tab, "@dev-last", &tab.task);
            }
            if tab.active && !tab.pending {
                let slug = tab
                    .task
                    .split(|c: char| !c.is_alphanumeric())
                    .filter(|s| !s.is_empty())
                    .collect::<Vec<_>>()
                    .join("-")
                    .to_lowercase();
                let name = format!(
                    "{}{}-{}",
                    if slug == "dev-ready" || slug.starts_with("dev-ready-") {
                        "task-"
                    } else {
                        ""
                    },
                    slug,
                    tab.target
                        .split(':')
                        .next()
                        .unwrap()
                        .trim_start_matches('$')
                );
                if !slug.is_empty() && name != tab.session() {
                    let _ = rename(tab, &name);
                }
            }
        }
    }
    Ok(())
}

pub(crate) fn launch(
    tabs: &mut Vec<Tab>,
    key: &str,
    a: &Agent,
    cwd: &Path,
    slot: Option<&str>,
    task: Option<&str>,
    base: &str,
) -> Result<Tab> {
    ensure!(
        cwd.is_dir(),
        "Workspace missing. Check ~/.config/dev/workspace"
    );
    let port = (if native::active() {
        32000u16..49000
    } else {
        12000u16..32000
    })
    .find(|p| !tabs.iter().any(|t| t.port == *p) && TcpListener::bind(("127.0.0.1", *p)).is_ok())
    .context("No preview port")?;
    let name = slot
        .map(str::to_owned)
        .unwrap_or_else(|| format!("session-{}-{port}", now()));
    let mut args = a.command.clone();
    args[0] = expand(&args[0]).to_string_lossy().into();
    if let Some(prompt) = task {
        args.extend(a.prompt.as_ref().context("No task adapter")?.clone());
        args.push(prompt.into());
    }
    // A single properly quoted shell command avoids tmux's argv separator parsing.
    let questions = if home().join(".local/libexec/dev-q").is_file() {
        let socket = if native::active() { "dev-local" } else { "dev" };
        format!(
            r#"export DEV_Q_SOCKET={socket} DEV_Q_OWNER="$(tmux display-message -pt "$TMUX_PANE" '#{{pid}}:#{{pane_id}}:#{{pane_pid}}:#{{pane_dead}}')" Q_FROM="{key}/{socket}-$PORT" DEV_QUESTIONS="$HOME/.local/bin/q"; "#
        )
    } else {
        String::new()
    };
    let shell = format!(
        "export PATH=\"$HOME/.local/bin:$HOME/.cargo/bin:$PATH\"; {questions}exec {}",
        shlex::try_join(args.iter().map(String::as_str))?
    );
    let target = format!("={name}:");
    let mut cmd = tm();
    cmd.args([
        "new-session",
        "-d",
        "-P",
        "-F",
        "#{session_id}:#{window_id}",
        "-s",
        &name,
        "-x",
        "116",
        "-y",
        "32",
        "-c",
    ])
    .arg(cwd)
    .args([
        "-e",
        &format!("PORT={port}"),
        "-e",
        if native::active() {
            "DEV_CLIENT=Local"
        } else {
            "DEV_CLIENT=SSH"
        },
        "-e",
        &format!("DEV_BIN={}", env::current_exe()?.display()),
        "-n",
        key,
        &shell,
        ";",
        "set-option",
        "-p",
        "-t",
        &target,
        "@dev-agent",
        key,
        ";",
        "set-option",
        "-pF",
        "-t",
        &target,
        "@dev-launch-pid",
        "#{pane_pid}",
        ";",
        "set-option",
        "-p",
        "-t",
        &target,
        "@dev-spare",
        if slot.is_some() { "1" } else { "0" },
    ]);
    if !base.is_empty() {
        cmd.args([";", "set-option", "-p", "-t", &target, "@dev-base", base]);
    }
    if let Some(task) = task {
        cmd.args([
            ";",
            "set-option",
            "-p",
            "-t",
            &target,
            "@dev-task",
            &slug(task),
        ]);
    }
    let id = checked(&mut cmd)?;
    ensure!(valid_target(&id), "Agent could not start");
    let tab = Tab {
        target: id,
        port,
        name: format!("{name}:0"),
        is_spare: slot.is_some(),
        agent: key.into(),
        state: "Warming".into(),
        ..Tab::default()
    };
    tabs.push(tab.clone());
    Ok(tab)
}
fn budget(tabs: &[Tab], limits: &Limits) -> u64 {
    #[cfg(target_os = "macos")]
    let free = native::available_memory();
    #[cfg(not(target_os = "macos"))]
    let free = fs::read_to_string("/proc/meminfo")
        .unwrap_or_default()
        .lines()
        .find_map(|l| {
            l.strip_prefix("MemAvailable:")?
                .split_whitespace()
                .next()?
                .parse::<u64>()
                .ok()
        })
        .unwrap_or(0)
        / 1024;
    let Ok(ps) = checked(Command::new("ps").args(["-e", "-o", "pid=,ppid=,rss="])) else {
        return 0;
    };
    let mut rss = HashMap::new();
    let mut children = HashMap::<u32, Vec<u32>>::new();
    for line in ps.lines() {
        let mut nums = line
            .split_whitespace()
            .filter_map(|v| v.parse::<u32>().ok());
        if let (Some(pid), Some(ppid), Some(size)) = (nums.next(), nums.next(), nums.next()) {
            rss.insert(pid, size);
            children.entry(ppid).or_default().push(pid);
        }
    }
    let used = tabs
        .iter()
        .filter(|t| t.spare())
        .map(|t| {
            let mut todo = vec![t.pid];
            let mut total = 0;
            while let Some(pid) = todo.pop() {
                if let Some(kb) = rss.remove(&pid) {
                    total += u64::from(kb);
                    if let Some(ids) = children.remove(&pid) {
                        todo.extend(ids)
                    }
                }
            }
            (total / 1024).max(256)
        })
        .sum::<u64>();
    limits
        .memory_mib
        .unwrap_or(4096)
        .saturating_sub(used)
        .min(free.saturating_sub(limits.reserve_mib.unwrap_or(4096)))
}
fn fill(tabs: &mut Vec<Tab>, c: &Catalog) {
    if !c.agents.values().any(|a| a.warm > 0) {
        return;
    }
    let mut room = budget(tabs, &c.pool);
    for (key, a) in &c.agents {
        if room < 384 || a.warm == 0 || !a.installed() {
            continue;
        }
        let mut n = 0;
        let mut blocked = false;
        for t in tabs.iter().filter(|t| t.agent == *key) {
            if t.spare() {
                n += 1;
                blocked |= t.state != "Ready";
            } else {
                blocked |= matches!(t.state.as_str(), "Sign in" | "Setup");
            }
        }
        if blocked || n >= a.warm {
            continue;
        }
        let stamp = state().join(format!("started-{key}"));
        if stamp
            .metadata()
            .and_then(|m| m.modified())
            .ok()
            .and_then(|m| m.elapsed().ok())
            .is_some_and(|v| v.as_secs() < 25)
        {
            continue;
        }
        let slot = (1..=24)
            .map(|i| slot_name(key, i))
            .find(|s| !tabs.iter().any(|t| t.session() == s.as_str()));
        if let Some(slot) = slot {
            let _ = private(&stamp, b"");
            if launch(tabs, key, a, &workspace(), Some(&slot), None, "").is_ok() {
                room -= 384
            } else {
                eprintln!("Failed to warm {key}");
            }
        }
    }
}
fn snapshot(tabs: &[Tab], c: &Catalog) -> Snapshot {
    let mut agents = vec![];
    for (id, a) in &c.agents {
        let waiting = tabs
            .iter()
            .filter(|t| t.spare() && t.agent == *id)
            .collect::<Vec<_>>();
        let ready = waiting.iter().filter(|t| t.state == "Ready").count();
        let installed = a.installed();
        let status = if ready > 0 {
            "Ready"
        } else if let Some(t) = waiting.first() {
            &t.state
        } else if installed {
            "Start"
        } else {
            "Missing"
        };
        agents.push(Card {
            id: id.clone(),
            name: a.name.clone(),
            color: a.color.clone(),
            ready,
            warm: a.warm,
            state: status.into(),
            installed,
            tasks: a.prompt.is_some(),
        });
    }
    agents.sort_by_key(|a| {
        ["codex", "claude", "agy", "opencode", "pi", "shell"]
            .iter()
            .position(|id| *id == a.id)
            .unwrap_or(99)
    });
    Snapshot {
        monitor: true,
        stamp: SystemTime::now()
            .duration_since(SystemTime::UNIX_EPOCH)
            .unwrap_or_default()
            .as_micros() as u64,
        tabs: tabs.iter().filter(|t| !t.spare()).cloned().collect(),
        agents,
        spare: tabs
            .iter()
            .find(|t| t.spare() && t.session() == "dev-ready")
            .cloned(),
        workspace: short(&workspace().to_string_lossy()),
    }
}
fn open(tabs: &mut Vec<Tab>, c: &Catalog, key: &str) -> Result<Value> {
    let a = c.agent(key, false)?;
    let chosen = tabs
        .iter_mut()
        .filter(|t| t.spare() && !t.attached && !t.ever && t.agent == key)
        .min_by_key(|t| t.state != "Ready");
    let tab = if let Some(t) = chosen {
        promote(t)?;
        let _ = fs::remove_file(state().join(format!("started-{key}")));
        t.clone()
    } else {
        launch(tabs, key, a, &workspace(), None, None, "")?
    };
    if !native::active() && env::var_os("DEV_SOCKET").is_none() {
        // Queue a refill without waiting for the next CLI to initialise.
        let _ = Command::new("systemctl")
            .args(["--user", "start", "--no-block", "dev-ready.service"])
            .output();
    }
    Ok(tab.reference())
}

fn paste_target(tabs: &[Tab], c: &Catalog, port: u16) -> Result<String> {
    let panes = tabs
        .iter()
        .filter(|t| {
            t.port == port
                && t.attached
                && t.active
                && !t.spare()
                && c.agents
                    .get(&t.agent)
                    .is_some_and(|a| a.images.unwrap_or(true))
                && ((t.agent == "shell")
                    == matches!(
                        t.app.as_str(),
                        "bash" | "sh" | "fish" | "zsh" | "dash" | "nu" | "ksh" | "tcsh"
                    ))
        })
        .collect::<Vec<_>>();
    ensure!(panes.len() == 1, "Select one attached image-capable agent");
    Ok(panes[0].pane.clone())
}
fn paste(c: &Catalog, port: u16, bytes: &[u8]) -> Result<()> {
    ensure!(
        bytes.len() <= 32 * 1024 * 1024
            && bytes.starts_with(b"\x89PNG\r\n\x1a\n")
            && bytes.ends_with(b"IEND\xaeB\x60\x82"),
        "Invalid PNG"
    );
    let tabs = windows(c)?;
    let pane = paste_target(&tabs, c, port)?;
    let shell = tabs.iter().any(|t| t.pane == pane && t.agent == "shell");
    let dir = home().join(if native::active() {
        ".cache/dev-paste-local"
    } else {
        ".cache/dev-paste"
    });
    mkdir(&dir)?;
    ensure!(dir.canonicalize()? == dir, "Unsafe image directory");
    fs::set_permissions(&dir, fs::Permissions::from_mode(0o700))?;
    let id = format!(
        "{}-{}-{}",
        pane.trim_start_matches('%'),
        now(),
        std::process::id()
    );
    let path = dir.join(format!("{id}.png"));
    private(&path, bytes)?;
    let result = (|| -> Result<()> {
        let path_str = path.to_string_lossy();
        let payload = if shell {
            shlex::try_quote(&path_str)?.into_owned()
        } else {
            path_str.into_owned()
        };
        t(&["set-buffer", "-b", &id, &payload])?;
        ensure!(
            paste_target(&windows(c)?, c, port)? == pane
                && t(&["display-message", "-p", "-t", &pane, "#{pane_in_mode}"])? == "0",
            "Pane changed"
        );
        t(&["paste-buffer", "-d", "-p", "-b", &id, "-t", &pane])?;
        Ok(())
    })();
    if result.is_err() {
        let _ = fs::remove_file(path);
        let _ = t(&["delete-buffer", "-b", &id]);
    }
    result
}
fn sweep_questions() {
    if env::var_os("DEV_SOCKET").is_some() {
        return;
    }
    let socket = if native::active() { "dev-local" } else { "dev" };
    let folder = home().join(".local/state/dev/question-owners").join(socket);
    if fs::read_dir(folder).is_ok_and(|mut entries| entries.next().is_some())
        && let Ok(mut child) = Command::new(home().join(".local/libexec/dev-q"))
            .args(["--sweep", socket])
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .process_group(0)
            .spawn()
    {
        // The local maintenance process stays alive across many sweeps.
        thread::spawn(move || {
            let _ = child.wait();
        });
    }
}
fn expire() {
    let dir = home().join(if native::active() {
        ".cache/dev-paste-local"
    } else {
        ".cache/dev-paste"
    });
    if dir.canonicalize().ok() != Some(dir.clone()) {
        return;
    }
    let Ok(live) = t(&["list-panes", "-a", "-F", "#{pane_id}"]) else {
        return;
    };
    let Ok(files) = fs::read_dir(dir) else { return };
    for f in files.flatten() {
        let name = f.file_name();
        let name = name.to_string_lossy();
        if let Some((pane, _)) = name.split_once('-')
            && pane.parse::<u32>().is_ok()
            && name.ends_with(".png")
            && !live.lines().any(|l| l.trim_start_matches('%') == pane)
            && f.metadata()
                .and_then(|m| m.modified())
                .ok()
                .and_then(|m| m.elapsed().ok())
                .is_some_and(|d| d.as_secs() > 86400)
        {
            let _ = fs::remove_file(f.path());
        }
    }
}

fn handle(args: &[String], request: Option<&Value>) -> Result<Value> {
    let action = args.first().map(String::as_str).unwrap_or("");
    let c = Catalog::parse(&contents()?)?;
    let lock = picker_lock(action != "title")?;
    if action != "title" && t(&["show-options", "-g"]).is_err() {
        if native::active() {
            native::start()?;
        } else {
            ensure!(env::var_os("DEV_SOCKET").is_none(), "No test server");
            checked(Command::new("systemctl").args(["--user", "start", "dev.service"]))?;
            for _ in 0..60 {
                if t(&["show-options", "-g"]).is_ok() {
                    break;
                }
                thread::sleep(Duration::from_millis(50));
            }
        }
    }
    let mut tabs = windows(&c)?;
    if action == "title" {
        let pane = env::var("TMUX_PANE")?;
        let tab = tabs
            .iter()
            .find(|t| t.pane == pane && !t.spare() && t.agent != "shell")
            .context("No agent here")?;
        let task = slug(args.get(1).context("Missing title")?);
        ensure!(!task.is_empty(), "Empty title");
        set(tab, "@dev-task", &task)?;
        set(tab, "@dev-last", &task)?;
        set(
            tab,
            "@dev-source",
            &slug(tab.title.split(" | ").next().unwrap_or("")),
        )?;
        if tab.unread > 0 {
            eprintln!("Dev agent mail waiting. Run dev agents inbox to read it.");
        }
        return Ok(Value::Null);
    }
    if matches!(action, "ensure" | "picker" | "list" | "rpc") {
        assess(&mut tabs, &c, action == "ensure")?;
        if action == "ensure" {
            fill(&mut tabs, &c);
            expire();
            sweep_questions();
            return Ok(Value::Null);
        }
        if let Some(r) = request {
            match text(r, "action").as_str() {
                "open" => return open(&mut tabs, &c, &text(r, "agent")),
                "add" => return add(r),
                "refresh" => {}
                _ => return projects::rpc(&mut tabs, &c, r),
            }
        }
        let data = snapshot(&tabs, &c);
        return Ok(if action == "list" {
            json!(data.tabs)
        } else {
            json!(data)
        });
    }
    let close = matches!(action, "close" | "close-picker");
    let offset = usize::from(close || action == "claim");
    let target = args.get(offset).context("Missing target")?;
    let port = args
        .get(offset + 1)
        .context("Missing port")?
        .parse::<u16>()?;
    let tab = tabs
        .iter_mut()
        .find(|t| t.target == *target && t.port == port);
    if close {
        ensure!(tab.is_some() || action == "close-picker", "Session changed");
        if let Some(tab) = tab {
            ensure!(!tab.spare(), "Protected spare");
            // tmux may reuse both the target and port after a server restart.
            let same_session = match &args[offset + 2..] {
                [] => true, // Older clients only send target and port.
                [pane, created] => *pane == tab.pane && created.parse().ok() == Some(tab.created),
                _ => false,
            };
            ensure!(same_session, "Session changed. Refresh before closing.");
            t(&["unlink-window", "-k", "-t", target])?;
            sweep_questions();
        }
        if action == "close-picker" {
            let mut tabs = windows(&c)?;
            assess(&mut tabs, &c, false)?;
            return Ok(json!(snapshot(&tabs, &c)));
        }
        return Ok(Value::Null);
    }
    let tab = tab.context("Session is no longer open. Refresh the picker.")?;
    if action == "claim" {
        ensure!(
            tab.spare()
                && !tab.ever
                && !tab.attached
                && same_workspace(&tab.start_dir, &workspace()),
            "Session already claimed"
        );
        promote(tab)?;
    } else {
        ensure!(!tab.spare(), "Protected spare")
    }
    drop(lock);
    Err(socket_command()
        .args(["attach-session", "-t", target])
        .exec()
        .into())
}

pub(crate) fn picker_lock(create: bool) -> Result<fs::File> {
    if create {
        mkdir(&state())?;
    }
    let lock = fs::OpenOptions::new()
        .read(true)
        .write(create)
        .create(create)
        .truncate(false)
        .mode(0o600)
        .open(state().join("picker.lock"))?;
    lock.lock()?;
    Ok(lock)
}

pub fn main(args: &[String]) -> Result<()> {
    let action = args.first().map(String::as_str).unwrap_or("");
    if native::active() && action == "maintain" {
        return native::maintain();
    }
    if action == "dashboard" {
        let picker = ["picker".into()];
        println!("{}", handle(&picker, None)?);
        if native::active() {
            native::start_worker()?;
        }
        let sampler = monitor::Sampler::start(true);
        for req in io::stdin().lock().lines() {
            match req?.as_str() {
                "refresh" => println!("{}", handle(&picker, None)?),
                "?2" => println!("{}", serde_json::to_string(&sampler.get())?),
                "?" => {
                    let m = sampler.get();
                    println!("{}", json!([m.cpu, m.down, m.up]));
                }
                _ => break,
            }
        }
        return Ok(());
    }
    if action == "paste" {
        let mut bytes = vec![];
        io::stdin()
            .take(32 * 1024 * 1024 + 1)
            .read_to_end(&mut bytes)?;
        return paste(
            &Catalog::parse(&contents()?)?,
            args.get(1).context("Missing port")?.parse()?,
            &bytes,
        );
    }
    let out = if action == "rpc" {
        let r: Value = serde_json::from_reader(io::stdin().take(65536))?;
        handle(args, Some(&r)).unwrap_or_else(|e| json!({"error":e.to_string()}))
    } else {
        handle(args, None)?
    };
    if native::active() && action == "rpc" && out.get("error").is_none() {
        native::start_worker()?;
    }
    if !out.is_null() {
        println!("{out}");
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn marker_overrides_names_and_legacy_slots_are_agent_specific() {
        assert!(spare_marker("1", "renamed", "pi"));
        assert!(spare_marker("", "dev-ready", "codex"));
        assert!(spare_marker("", "dev-ready-pi-1", "pi"));
        assert!(!spare_marker("0", "dev-ready-pi-1", "pi"));
        assert!(!spare_marker("", "dev-ready-pi-1", "codex"));
        assert!(!spare_marker("", "dev-ready-pi-1", ""));
        assert!(!spare_marker("", "dev-ready-pi-25", "pi"));
        assert!(!spare_marker("", "dev-ready-fix-1", "pi"));
    }
    #[test]
    fn workspace_requires_a_known_matching_directory() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().to_str().unwrap();
        let link = dir.path().join("alias");
        std::os::unix::fs::symlink(path, &link).unwrap();
        assert!(same_workspace(path, &link));
        assert!(!same_workspace("", dir.path()));
        assert!(!same_workspace(path, dir.path().parent().unwrap()));
        assert!(!same_workspace("missing", &dir.path().join("missing")));
    }
    #[test]
    fn trust_beats_generic_readiness() {
        let c = Catalog::parse(include_str!("../agents.toml")).unwrap();
        let tab = Tab {
            agent: "pi".into(),
            name: "dev-ready-pi-1:0".into(),
            is_spare: true,
            ..Tab::default()
        };
        assert_eq!(
            status(
                &tab,
                c.agents.get("pi"),
                &format!("Trust project folder?{}ctrl+c cancel", "\n".repeat(18))
            ),
            "Setup"
        );
        assert_eq!(
            status(&tab, c.agents.get("pi"), "not signed in\nctrl+c"),
            "Sign in"
        );
        assert_eq!(status(&tab, c.agents.get("pi"), "ctrl+j for help"), "Ready");
    }
    #[test]
    fn approval_keeps_task_titles_distinct() {
        assert!(approval("• Approve"));
        assert!(!approval("Approve invoices"));
        let mut t = Tab {
            previous: "Working".into(),
            agent: "codex".into(),
            ..Tab::default()
        };
        assert_eq!(status(&t, None, "Ready"), "Review");
        t.attached = true;
        assert_eq!(status(&t, None, "Ready"), "Idle");
        assert_eq!(status(&t, None, "working · esc to interrupt"), "Working");
    }
    #[test]
    fn refuses_invalid_profiles() {
        for s in ["warm=5", "command=[]", "color='red'", "unsupported=true"] {
            let raw = format!("[agents.test]\nname='Test'\ncommand=['test']\ncolor='abcdef'\n{s}");
            assert!(Catalog::parse(&raw).is_err());
        }
    }
    #[test]
    fn paste_profiles_and_opt_out() {
        let mut c = Catalog::parse(include_str!("../agents.toml")).unwrap();
        let mut t = Tab {
            active: true,
            attached: true,
            port: 12000,
            pane: "%1".into(),
            ..Tab::default()
        };
        for key in c.agents.keys() {
            t.agent = key.clone();
            t.app = if key == "shell" {
                "zsh".into()
            } else {
                key.clone()
            };
            assert!(
                paste_target(std::slice::from_ref(&t), &c, 12000).is_ok(),
                "{key}"
            );
        }
        let mut custom = c.agents["pi"].clone();
        custom.images = None;
        c.agents.insert("custom".into(), custom);
        t.agent = "custom".into();
        t.app = "custom".into();
        assert!(paste_target(std::slice::from_ref(&t), &c, 12000).is_ok());
        c.agents.get_mut("custom").unwrap().images = Some(false);
        assert!(paste_target(std::slice::from_ref(&t), &c, 12000).is_err());
        t.agent = "shell".into();
        t.app = "ssh".into();
        assert!(paste_target(std::slice::from_ref(&t), &c, 12000).is_err());
    }
    #[test]
    fn paste_requires_a_unique_visible_agent() {
        let c = Catalog::parse(include_str!("../agents.toml")).unwrap();
        let mut t = Tab {
            agent: "codex".into(),
            app: "codex".into(),
            active: true,
            attached: true,
            port: 12000,
            pane: "%1".into(),
            ..Tab::default()
        };
        assert!(paste_target(&[t.clone()], &c, 12000).is_ok());
        assert!(paste_target(&[t.clone(), t.clone()], &c, 12000).is_err());
        t.name = "dev-ready-codex-2:0".into();
        t.is_spare = true;
        assert!(paste_target(&[t], &c, 12000).is_err());
    }
}
