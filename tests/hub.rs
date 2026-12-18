//! Run with cargo test --test hub -- --ignored on a Linux host with tmux and Git.
use serde_json::{Value, json};
use std::{
    fs,
    io::Write,
    path::Path,
    process::{Command, Stdio},
    thread,
    time::Duration,
};

fn exec(cmd: &mut Command) -> String {
    let out = cmd.output().unwrap();
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    String::from_utf8(out.stdout).unwrap()
}
struct Server(String);
impl Drop for Server {
    fn drop(&mut self) {
        let _ = Command::new("tmux")
            .args(["-L", &self.0, "kill-server"])
            .status();
    }
}
#[test]
#[ignore]
fn claim_launch_and_handoff() {
    let root = tempfile::tempdir().unwrap();
    let home = root.path().canonicalize().unwrap();
    let repo = home.join("wiki");
    fs::create_dir_all(&repo).unwrap();
    let server = Server(format!("dev-ci-{}", std::process::id()));
    exec(
        Command::new("tmux")
            .env_remove("PORT")
            .env_remove("TMUX")
            .args([
                "-L",
                &server.0,
                "-f",
                "/dev/null",
                "new-session",
                "-d",
                "-s",
                "empty",
                "sleep 90",
            ]),
    );
    let git = |args: &[&str]| exec(Command::new("git").current_dir(&repo).args(args));
    git(&["init", "-q"]);
    fs::write(repo.join("main.txt"), "one\n").unwrap();
    git(&["add", "main.txt"]);
    git(&[
        "-c",
        "user.name=Test",
        "-c",
        "user.email=test@example.invalid",
        "commit",
        "-qm",
        "fixture",
    ]);
    fs::write(repo.join("local.txt"), "private").unwrap();
    let cfg = home.join(".config/dev");
    fs::create_dir_all(&cfg).unwrap();
    fs::write(home.join("fixture.sh"),"printf 'ready for input\\n'; if [ -n \"$1\" ]; then printf '%s' \"$1\" >received; echo changed >>main.txt; fi; sleep 80\n").unwrap();
    let mut agents = String::new();
    for id in ["a", "b"] {
        agents += &format!(
            "[agents.{id}]\nname='{id}'\ncommand=['/bin/sh','{}']\nready=['ready for input']\nprompt=[]\ncolor='aaffee'\nwarm=1\n",
            home.join("fixture.sh").display()
        );
    }
    fs::write(cfg.join("agents.toml"), agents).unwrap();
    let binary = || {
        let mut cmd = Command::new(env!("CARGO_BIN_EXE_dev"));
        cmd.env("HOME", &home)
            .env("DEV_SOCKET", &server.0)
            .arg("server");
        cmd
    };
    let rpc = |v: Value| -> Value {
        let mut child = binary()
            .arg("rpc")
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()
            .unwrap();
        child
            .stdin
            .take()
            .unwrap()
            .write_all(v.to_string().as_bytes())
            .unwrap();
        let response = child.wait_with_output().unwrap();
        assert!(response.status.success());
        serde_json::from_slice(&response.stdout).unwrap()
    };
    exec(binary().arg("ensure"));
    thread::sleep(Duration::from_millis(300));
    let view = rpc(json!({"action":"refresh"}));
    assert_eq!(view["agents"][0]["ready"], 1, "{view}");
    assert_eq!(view["tabs"], json!([]));
    let first = rpc(json!({"action":"open","agent":"a"}));
    let second = rpc(json!({"action":"open","agent":"a"}));
    assert_ne!(first["target"], second["target"]);
    assert_ne!(first["port"], second["port"]);
    exec(binary().arg("ensure"));
    thread::sleep(Duration::from_millis(250));
    assert_eq!(rpc(json!({"action":"refresh"}))["agents"][0]["ready"], 1);
    let task = "Change the heading $(touch unsafe); 'quoted' ;";
    let results = rpc(json!({"action":"parallel","agents":["a","b"],"task":task,"repo":repo}));
    assert!(
        !results["text"].as_str().unwrap().contains("failed"),
        "{results}"
    );
    thread::sleep(Duration::from_millis(300));
    let snapshot = rpc(json!({"action":"refresh"}));
    let trees = snapshot["tabs"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|t| t["tree"] != "")
        .collect::<Vec<_>>();
    assert_eq!(trees.len(), 2, "{snapshot}");
    for t in &trees {
        let folder = Path::new(t["tree"].as_str().unwrap());
        assert_eq!(fs::read_to_string(folder.join("received")).unwrap(), task);
        assert!(!folder.join("local.txt").exists() && !folder.join("unsafe").exists());
    }
    let tab = trees[0];
    let created = tab["created"].as_u64().unwrap();
    assert!(created > 0);
    for (pane, stamp) in [
        ("%999999", created),
        (tab["pane"].as_str().unwrap(), created - 1),
    ] {
        let stale = binary()
            .args([
                "close-picker",
                tab["target"].as_str().unwrap(),
                &tab["port"].to_string(),
                pane,
                &stamp.to_string(),
            ])
            .output()
            .unwrap();
        assert!(!stale.status.success());
        assert!(String::from_utf8_lossy(&stale.stderr).contains("Session changed"));
    }
    let source = json!({"target":tab["target"],"port":tab["port"],"pane":tab["pane"]});
    let diff = rpc(json!({"action":"compare","source":source}));
    assert_eq!(
        diff["text"].as_str().unwrap().matches("main.txt").count(),
        2
    );
    let summary = rpc(json!({"action":"brief","cwd":tab["tree"],"source":source}));
    assert!(summary["text"].as_str().unwrap().contains("main.txt"));
    let hand = rpc(
        json!({"action":"handoff","agent":"b","source":source,"cwd":tab["tree"],"text":"Next: verify"}),
    );
    assert!(hand["target"].is_string(), "{hand}");
    assert_eq!(fs::read_to_string(repo.join("main.txt")).unwrap(), "one\n");
    assert!(
        !binary()
            .args(["close", first["target"].as_str().unwrap(), "123"])
            .output()
            .unwrap()
            .status
            .success()
    );
    exec(binary().args([
        "close",
        first["target"].as_str().unwrap(),
        &first["port"].to_string(),
    ]));
    assert_eq!(
        rpc(json!({"action":"refresh"}))["tabs"]
            .as_array()
            .unwrap()
            .len(),
        4
    );

    // A user name that matches a slot must not turn a normal session into a spare.
    let session = second["target"]
        .as_str()
        .unwrap()
        .split(':')
        .next()
        .unwrap();
    exec(Command::new("tmux").args([
        "-L",
        &server.0,
        "rename-session",
        "-t",
        session,
        "dev-ready-a-9",
    ]));
    let view = rpc(json!({"action":"refresh"}));
    assert!(
        view["tabs"]
            .as_array()
            .unwrap()
            .iter()
            .any(|t| t["target"] == second["target"]),
        "{view}"
    );
    assert_eq!(view["agents"][0]["ready"], 1);

    // Changing the host workspace preserves old spares as ordinary sessions.
    let next = home.join("other");
    fs::create_dir(&next).unwrap();
    fs::write(cfg.join("workspace"), next.to_str().unwrap()).unwrap();
    let view = rpc(json!({"action":"refresh"}));
    assert_eq!(view["agents"][0]["ready"], 0, "{view}");
    assert!(view["tabs"].as_array().unwrap().len() > 4);
    let fresh = rpc(json!({"action":"open","agent":"a"}));
    let path = exec(Command::new("tmux").args([
        "-L",
        &server.0,
        "display-message",
        "-p",
        "-t",
        fresh["target"].as_str().unwrap(),
        "#{pane_start_path}",
    ]));
    assert_eq!(Path::new(path.trim()), next);
}
