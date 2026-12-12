use super::*;
use hub::{Catalog, launch};
fn git(p: &Path, args: &[&str]) -> Result<String> {
    checked(
        Command::new("git")
            .arg("--no-optional-locks")
            .arg("-C")
            .arg(p)
            .args(args),
    )
}
fn workspace(s: &str) -> Result<PathBuf> {
    let p = expand(s)
        .canonicalize()
        .context("Choose a project folder on the host")?;
    ensure!(
        p.is_dir() && p.starts_with(home().canonicalize()?),
        "Choose a directory under your host home"
    );
    Ok(p)
}
fn brief(tab: &Tab, p: &Path) -> String {
    let mut lines = vec![
        format!("Continue {}", tab.task),
        format!("From {} in {}", tab.program, p.display()),
        format!("Last status: {}", tab.state),
    ];
    if let Ok(commit) = git(p, &["rev-parse", "--short", "HEAD"]) {
        let branch = git(p, &["rev-parse", "--abbrev-ref", "HEAD"]).unwrap_or_default();
        lines.push(format!("Git: {branch} at {commit}"));
        if let Ok(changes) = git(
            p,
            &["status", "--short", "--untracked-files=normal", "--", "."],
        ) {
            lines.push(if changes.is_empty() {
                "No changes under this directory.".into()
            } else {
                format!(
                    "Changed files (first 10): {}",
                    changes
                        .lines()
                        .take(10)
                        .map(clean)
                        .collect::<Vec<_>>()
                        .join(", ")
                )
            });
        }
    }
    lines.push("Inspect existing changes first. Preserve unrelated work.".into());
    lines.join("\n").chars().take(1600).collect()
}
fn parallel(tabs: &mut Vec<Tab>, c: &Catalog, r: &Value) -> Result<Value> {
    let repo = workspace(&text(r, "repo"))?;
    ensure!(
        Path::new(&git(&repo, &["rev-parse", "--show-toplevel"])?) == repo,
        "Select the repository root"
    );
    let base = git(&repo, &["rev-parse", "--verify", "HEAD^{commit}"])?;
    let keys: Vec<String> = serde_json::from_value(r["agents"].clone())?;
    ensure!((2..=6).contains(&keys.len()), "Choose 2–6 agents");
    for (i, k) in keys.iter().enumerate() {
        ensure!(!keys[..i].contains(k), "Duplicate agent");
        c.agent(k, true)?;
    }
    let task = clean(&text(r, "task"));
    ensure!(!task.is_empty(), "Enter a task");
    let group = format!(
        "{}-{}",
        SystemTime::now()
            .duration_since(SystemTime::UNIX_EPOCH)?
            .as_millis(),
        std::process::id()
    );
    let dir = state().join("worktrees").join(&group);
    mkdir(&dir)?;
    let mut results = vec![];
    for key in keys {
        let path = dir.join(&key);
        let branch = format!("dev/{group}/{key}");
        let mut start = || -> Result<Tab> {
            git(
                &repo,
                &[
                    "worktree",
                    "add",
                    "-q",
                    "-b",
                    &branch,
                    path.to_str().context("Invalid path")?,
                    &base,
                ],
            )?;
            launch(tabs, &key, &c.agents[&key], &path, None, Some(&task), &base)
        };
        results.push(match start() {
            Ok(t) => format!("{}   {branch}", t.number()),
            Err(e) => format!("{key} failed: {e}. Check {}", path.display()),
        });
    }
    Ok(json!({"text":results.join("\n")}))
}
fn compare(tab: &Tab) -> Result<Value> {
    let dir = Path::new(&tab.tree)
        .parent()
        .context("Select a parallel session")?
        .canonicalize()?;
    ensure!(
        dir.parent() == Some(state().join("worktrees").canonicalize()?.as_path())
            && matches!(tab.base.len(), 40 | 64)
            && tab.base.bytes().all(|b| b.is_ascii_hexdigit()),
        "Select a parallel session"
    );
    let mut sections = vec![];
    for item in fs::read_dir(dir)? {
        let entry = item?;
        let p = entry.path();
        if !entry.file_type()?.is_dir() || !p.join(".git").is_file() {
            continue;
        }
        let delta = git(
            &p,
            &[
                "diff",
                "--no-ext-diff",
                "--no-textconv",
                "--stat=74",
                &tab.base,
                "--",
            ],
        )?;
        let files = git(
            &p,
            &["ls-files", "--others", "--exclude-standard", "--directory"],
        )?;
        let commits = git(
            &p,
            &["log", "--oneline", "-6", &format!("{}..HEAD", tab.base)],
        )?;
        sections.push(
            format!(
                "{}   {}\n{}\n{}\n{}",
                entry.file_name().to_string_lossy(),
                p.display(),
                commits,
                if delta.is_empty() {
                    "No tracked changes yet"
                } else {
                    &delta
                },
                if files.is_empty() {
                    String::new()
                } else {
                    format!("Untracked\n{files}")
                }
            )
            .chars()
            .take(6000)
            .collect::<String>(),
        );
    }
    sections.sort();
    Ok(json!({"text":sections.join("\n\n")}))
}
pub(crate) fn rpc(tabs: &mut Vec<Tab>, c: &Catalog, r: &Value) -> Result<Value> {
    let action = text(r, "action");
    if action == "parallel" {
        return parallel(tabs, c, r);
    }
    let tab = tabs
        .iter()
        .find(|t| !t.spare() && t.reference() == r["source"])
        .context("Session changed. Refresh and try again.")?
        .clone();
    if action == "compare" {
        return compare(&tab);
    }
    let path = workspace(&text(r, "cwd"))?;
    if action == "brief" {
        return Ok(json!({"text":brief(&tab,&path),"cwd":path}));
    }
    ensure!(action == "handoff", "Unknown action");
    let key = text(r, "agent");
    let a = c.agent(&key, true)?;
    let message = text(r, "text");
    ensure!(
        !message.is_empty() && message.len() <= 16384,
        "Check handoff length"
    );
    let base = if Path::new(&tab.tree) == path {
        &tab.base
    } else {
        ""
    };
    Ok(launch(tabs, &key, a, &path, None, Some(&message), base)?.reference())
}
