mod client;
mod feed;
mod hub;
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
    home().join(".config/dev")
}
fn state() -> PathBuf {
    home().join(".local/state/dev")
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
    target: String,
    port: u16,
    name: String,
    pane: String,
    task: String,
    cwd: String,
    app: String,
    agent: String,
    program: String,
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
    title: String,
    #[serde(skip)]
    last: String,
    #[serde(skip)]
    previous: String,
    #[serde(skip)]
    ever: bool,
    #[serde(skip)]
    pid: u32,
    #[serde(skip)]
    created: u64,
}
impl Tab {
    fn session(&self) -> &str {
        self.name.split(':').next().unwrap_or("")
    }
    fn spare(&self) -> bool {
        self.session() == "dev-ready" || self.session().starts_with("dev-ready-")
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
    stamp: u64,
    tabs: Vec<Tab>,
    agents: Vec<Card>,
    spare: Option<Tab>,
    workspace: String,
}

fn main() -> Result<()> {
    let args = env::args().collect::<Vec<_>>();
    let cmd = args.get(1).map(String::as_str).unwrap_or("");
    if args[0].ends_with("dev-session") {
        return hub::main(&args[1..]);
    }
    match cmd {
        "--feed" => feed::serve(),
        "server" => hub::main(&args[2..]),
        "--paste" => client::paste(args.get(2).context("Missing pane")?),
        "--join" => client::join(
            args.get(2).context("Missing target")?,
            args.get(3).context("Missing port")?.parse()?,
        ),
        "" | "--switch" | "--sidebar" | "--demo" | "--demo-tabs" => client::run(cmd),
        _ => {
            println!(
                "dev  [--demo | --switch | --sidebar]\nConfigure ~/.config/dev/host or DEV_HOST. Run dev server ensure on the Linux host."
            );
            Ok(())
        }
    }
}
