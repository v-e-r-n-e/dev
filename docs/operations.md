# Architecture and operations

[Home](../README.md) · [Profiles](agents.md) · [Workflows](workflows.md) · [Security](../SECURITY.md)

## How it works

One Rust binary has two entry points. The client renders Ratatui locally. Installed as `dev-session`, the same executable manages a separate tmux socket on Linux.

```text
Terminal
  ├─ dev picker ── local snapshot feed ── SSH ── dev-session dashboard
  ├─ attach ───────────────────────────── SSH ── tmux -L dev
  └─ preview on 127.0.0.1 ────────────── SSH ── 127.0.0.1:$PORT

Linux user manager
  ├─ dev.service ─────────── tmux server and agent processes
  └─ dev-ready.timer ─────── dev-ready.service → dev-session ensure
```

**Opening.** An owner-only runtime directory under `~/.cache/dev` holds a Unix socket and a lock. A short-lived feed process shares one SSH dashboard connection per host and executable version. The latest snapshot lives in memory. A second picker can render immediately while fresh data arrives. The feed shuts down after about ten minutes without viewers. Set `DEV_NO_FEED=1` to use a dedicated dashboard connection.

**Updating.** The dashboard sends JSON snapshots and samples host counters. SSH time measures one request and response over that channel. CPU is the change in busy ticks across all CPUs. Transfer rates are bytes per second across the host's `tailscale0` interface. A dash means that counter is unavailable. Metrics arrive about once per second, lists about every four seconds. Terminal text for status detection is batched on the host. The sidebar uses the same feed as the picker.

**Acting.** The feed is read-only. Launches, attachments, image paste and close requests go to the host directly. The server serializes claims with a file lock. A displayed title can change without changing its tmux session or window ID. The host checks the requested ID and port and protects unclaimed spares. Handoffs also check the pane. Concurrent edits to a repository are still the responsibility of the user.

**Staying alive.** The timer requests a refresh every 15 seconds and queues replacements after claims. tmux survives SSH disconnects. A reboot ends the running processes and the next timer run replenishes the spares. There is no automatic replay of agent conversations.

## Files installed

| Machine | Location | Purpose |
| --- | --- | --- |
| Client | `~/.local/bin/dev` | Native picker and SSH attachment |
| Client | `~/.local/libexec/dev-shortcuts.conf` | Local tmux popup and image shortcuts |
| Client | `~/.config/dev/host`, `~/.config/dev/tabs` | SSH destination and optional sidebar preference |
| Client | `~/.local/state/dev/agent` | Last profile launched |
| Client | `~/.cache/dev/` | Local feed sockets and empty lock files |
| Host | `~/.local/libexec/dev-session` | Native SSH and timer endpoint |
| Host | `~/.config/dev/` | Private agent catalog, workspace setting and tmux configuration |
| Host | `~/.config/systemd/user/dev*` | tmux service, refresh service and timer |
| Host | `~/.local/state/dev/` | Locks, launch timestamps and parallel worktrees |
| Host | `~/.cache/dev-paste/` | Private clipboard images. Maintenance removes files older than 24 hours after their pane is gone. |

### Client options

| Setting | Purpose |
| --- | --- |
| `DEV_HOST` | Override the SSH destination for one launch. Use the persistent host file for tmux popups and separate windows. |
| `DEV_INITIAL_PICKER=1` | Reuse the launching local pane for the first connection. |
| `DEV_NO_FEED=1` | Bypass the shared dashboard. Useful for diagnosing connectivity. |
| `DEV_REDUCE_MOTION=1` | Keep background points still. |
| `dev --switch` | Start with open sessions and profile launchers in one list. |
| `dev --demo` and `dev --demo-tabs` | Run the synthetic dashboard or rail. Neither requires a host. |

## Troubleshooting

### The picker cannot connect

Start with the exact SSH destination from your host file.

```sh
ssh workbox 'hostname && test -x ~/.local/libexec/dev-session'
ssh workbox '~/.local/libexec/dev-session picker'
DEV_NO_FEED=1 dev
```

Verify your host key and authentication. If the JSON response is preceded by shell banners or debug output, limit that output to interactive shells. Check permissions on `~/.ssh` and `~/.cache/dev`. The latter must be private for sharing. Select **Refresh** after reconnecting. Do not paste the raw session listing into a public issue.

### Sessions disappear when the last login ends

Inspect the Linux user manager and the host's sleep settings.

```sh
systemctl --user status dev.service dev-ready.timer
journalctl --user -u dev-ready.service -n 50
loginctl show-user "$USER" -p Linger
tmux -L dev list-sessions
```

If local policy ends user services at logout, discuss enabling user lingering with the host administrator. Do not restart the tmux service to refresh the list. That can terminate active work.

### A spare never appears

Check `~/.config/dev/workspace` and the executable path in the profile. Run `~/.local/libexec/dev-session ensure` once and inspect `~/.local/libexec/dev-session picker`. A blocked login or trust screen can pause additional launches. See [status indicators and memory controls](agents.md).

### Ctrl-K or Ctrl-V behaves differently

Check whether the client is inside **local** tmux. Run `tmux list-keys -T root C-k` in a separate local shell. Local dev connections source the shortcut file. In ordinary panes it passes the original key through. Sourcing replaces any existing bindings for those keys. Customize the installed file if needed or keep a separate tmux server for dev. An update reinstalls the supplied file.

### Updates and removal

Build and install from the same reviewed revision on each machine. Update the host first, then the client. Existing agent processes keep their settings. Review changes to the example config and merge them manually into your private copy. Reopen old pickers to load new client code.

To pause replenishment, run `systemctl --user disable --now dev-ready.timer` on the host. This leaves active terminals running. Review worktrees and save changes before stopping the server. Stopping `dev.service` can end every session. Remove only the installed files you no longer need, restore any earlier local tmux bindings and preserve project directories.

## Reproduce the screenshots

From the repository root, run `cargo build --locked --release`, install Pillow in a disposable Python environment and run `python3 docs/capture.py`. The renderer uses Menlo on macOS. On Linux set `DEV_FONT` to a monospace font supporting the displayed glyphs. The script captures terminal cells from a private tmux server with a synthetic data source and exits that server. It writes PNGs under `docs/`.

## Source map

| File | Responsibility |
| --- | --- |
| [main.rs](../src/main.rs) | Entry points, shared types, path handling |
| [ui.rs](../src/ui.rs) | Layout, keyboard and mouse handling, dialogs, synthetic data |
| [client.rs](../src/client.rs) | SSH, port forwarding, local tmux, clipboard |
| [feed.rs](../src/feed.rs) | Owner-only dashboard sharing and idle expiry |
| [hub.rs](../src/hub.rs) | Session identity, catalog, status, warm pool and RPC dispatch |
| [projects.rs](../src/projects.rs) | Pinned worktrees, Git summaries, comparison and handoff |
| [tests/hub.rs](../tests/hub.rs) | Isolated lifecycle integration test |
