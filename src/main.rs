mod monitor;
use monitor::Meter;
mod client;
mod feed;
mod hub;
mod native;
mod peers;
mod projects;
mod ui;

use anyhow::{Context, Result, bail, ensure};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::{
    env, fs,
    io::{self, BufRead, Read, Write},
    os::unix::{
        fs::{DirBuilderExt, OpenOptionsExt, PermissionsExt},
        process::CommandExt,
    },
    path::{Path, PathBuf},
    process::{Command, Stdio},
    time::{Duration, Instant, SystemTime},
};

fn home() -> PathBuf {
    PathBuf::from(env::var_os("HOME").expect("HOME is required"))
}
fn config() -> PathBuf {
    if native::active() {
        native::root().join("local")
    } else {
        native::root()
    }
}
fn state() -> PathBuf {
    let root = home().join(".local/state/dev");
    if native::active() {
        root.join("local")
    } else {
        root
    }
}
fn mkdir(path: &Path) -> Result<()> {
    fs::DirBuilder::new()
        .recursive(true)
        .mode(0o700)
        .create(path)?;
    Ok(())
}
fn private(path: &Path, data: &[u8]) -> Result<()> {
    let parent = path.parent().context("Missing parent")?;
    mkdir(parent)?;
    let tmp = parent.join(format!(".dev-tmp-{}", std::process::id()));
    let mut f = fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .mode(0o600)
        .open(&tmp)?;
    f.write_all(data)?;
    fs::rename(tmp, path)?;
    Ok(())
}
fn expand(s: &str) -> PathBuf {
    if s == "~" {
        home()
    } else if let Some(rest) = s.strip_prefix("~/") {
        home().join(rest)
    } else {
        PathBuf::from(s)
    }
}
fn clean(s: &str) -> String {
    s.chars()
        .map(|c| {
            if c.is_control() || matches!(c,'\u{202a}'..='\u{202e}'|'\u{2066}'..='\u{2069}') {
                ' '
            } else {
                c
            }
        })
        .collect::<String>()
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
}
fn text(v: &Value, k: &str) -> String {
    v[k].as_str().unwrap_or_default().to_owned()
}
fn checked(cmd: &mut Command) -> Result<String> {
    let r = cmd.output()?;
    ensure!(
        r.status.success(),
        "{}",
        clean(&String::from_utf8_lossy(&r.stderr))
            .chars()
            .take(240)
            .collect::<String>()
    );
    Ok(String::from_utf8_lossy(&r.stdout)
        .trim_end_matches('\n')
        .into())
}
fn valid_target(t: &str) -> bool {
    t.strip_prefix('$')
        .and_then(|s| s.split_once(":@"))
        .is_some_and(|(a, b)| {
            [a, b]
                .iter()
                .all(|v| !v.is_empty() && v.bytes().all(|c| c.is_ascii_digit()))
        })
}

#[derive(Clone, Serialize, Deserialize, Default, Debug)]
#[serde(default)]
struct Tab {
    #[serde(skip)]
    local: bool,
    #[serde(skip)]
    host: String,
    target: String,
    port: u16,
    name: String,
    pane: String,
    task: String,
    cwd: String,
    app: String,
    agent: String,
    program: String,
    unread: usize,
    color: String,
    state: String,
    attached: bool,
    pending: bool,
    active: bool,
    attention: bool,
    tree: String,
    base: String,
    activity: u64,
    #[serde(skip)]
    visited: u64,
    #[serde(skip)]
    is_spare: bool,
    #[serde(skip)]
    start_dir: String,
    #[serde(skip)]
    title: String,
    #[serde(skip)]
    last: String,
    #[serde(skip)]
    previous: String,
    #[serde(skip)]
    ever: bool,
    #[serde(skip)]
    pid: u32,
    #[serde(default)]
    created: u64,
}
impl Tab {
    fn key(&self) -> String {
        if self.local {
            format!("local/{}", self.target)
        } else {
            self.target.clone()
        }
    }

    fn session(&self) -> &str {
        self.name.split(':').next().unwrap_or("")
    }
    fn spare(&self) -> bool {
        self.is_spare
    }
    fn number(&self) -> String {
        let n = self
            .target
            .split(':')
            .next()
            .unwrap_or("")
            .trim_start_matches('$');
        let w = self.name.split(':').nth(1).unwrap_or("0");
        if w == "0" {
            format!("#{n}")
        } else {
            format!("#{n}.{w}")
        }
    }
    fn reference(&self) -> Value {
        json!({"target":self.target,"port":self.port,"pane":self.pane})
    }
}
#[derive(Clone, Serialize, Deserialize, Default, Debug)]
#[serde(default)]
struct Card {
    id: String,
    name: String,
    color: String,
    ready: usize,
    warm: usize,
    state: String,
    installed: bool,
    tasks: bool,
}
#[derive(Clone, Serialize, Deserialize, Default, Debug)]
#[serde(default)]
struct Snapshot {
    monitor: bool,
    stamp: u64,
    tabs: Vec<Tab>,
    agents: Vec<Card>,
    spare: Option<Tab>,
    workspace: String,
}

fn main() -> Result<()> {
    let mut args = env::args().collect::<Vec<_>>();
    // Agent operations must stay on the caller's own tmux server. Do not
    // consult picker preferences, start a service or forward these over SSH.
    if args.get(1).is_some_and(|arg| arg == "agents") {
        return peers::run(&args[2..]);
    }
    if args[0].ends_with("dev-session") {
        return hub::main(&args[1..]);
    }
    args.remove(0);
    if args.first().is_some_and(|a| a == "--local-server") {
        native::enable();
        ensure!(
            !native::service(),
            "Local sessions use the installed Dev service."
        );
        ensure!(native::ready(), "Run dev --local to finish setup.");
        return hub::main(&args[1..]);
    }
    if args.first().is_some_and(|a| a == "server") {
        return hub::main(&args[1..]);
    }
    let requested = match args.first().map(String::as_str) {
        Some("--local") => Some(true),
        Some("--remote") => Some(false),
        _ => None,
    };
    if requested.is_some() {
        args.remove(0);
    }
    let cmd = args.first().map(String::as_str).unwrap_or("");
    if cmd == "questions" {
        match &args[1..] {
            [] => {}
            [flag] if flag == "--demo" => return client::run("--demo-inbox"),
            [id] if ui::valid_question_id(id) && id.len() <= 91 && !id.starts_with('-') => {}
            _ => bail!("Use dev questions [ID | --demo]"),
        }
    }
    if cmd == "drawdown" {
        return ui::run_drawdown(&args[1..]);
    }
    if cmd == "stats" && args.get(1).is_some_and(|s| s == "--demo") {
        return client::run("--demo-stats");
    }
    if cmd == "--tour" {
        return ui::tour();
    }
    let interactive = matches!(cmd, "" | "--switch" | "--sidebar" | "--setup");
    if cmd == "--demo" || cmd == "--demo-tabs" {
        return client::run(cmd);
    }
    let local = if interactive {
        match ui::onboarding(requested, cmd == "--setup")? {
            Some(ui::Place::Local) => true,
            Some(ui::Place::Remote) => false,
            Some(ui::Place::Demo) => return client::run("--demo"),
            None => return Ok(()),
        }
    } else {
        requested.unwrap_or_else(native::default_local)
    };
    if local {
        native::enable();
    }
    match cmd {
        "questions" => client::inbox(args.get(1).cloned()),
        "stats" => match args.get(1).map(String::as_str) {
            Some("local") => client::run("stats-local"),
            Some("remote") if native::remote() => client::run("stats-remote"),
            None => client::run("stats"),
            _ => bail!("Use dev stats [local | remote | --demo]"),
        },
        "--feed" => feed::serve(),
        "--paste" => client::paste(args.get(1).context("Missing pane")?),
        "--join" => client::join(
            args.get(1).context("Missing target")?,
            args.get(2).context("Missing port")?.parse()?,
        ),
        "--setup" => client::run(""),
        "" if requested.is_some() => client::run("--single"),
        "" | "--switch" | "--sidebar" => client::run(cmd),
        _ => {
            println!(
                "dev [--local | --remote] [--setup | --switch | --sidebar]\ndev --tour | dev --demo\ndev agents --help    Find and message agents in this Dev workspace\nRun dev for setup. Local mode uses tmux directly. Remote mode uses your configured SSH destination."
            );
            Ok(())
        }
    }
}
