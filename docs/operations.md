# Architecture and operations

[Home](../README.md) · [Profiles](agents.md) · [Workflows](workflows.md) · [Security](../SECURITY.md)

## How it works

### One picker, two machines

The regular picker keeps a separate snapshot and refresh stream for each configured machine. The preferred host opens first. The second joins in the background. Task identity includes the host, tmux session and window. Open, close, compare and handoff use the selected session’s host. A new agent starts on the host chosen in the picker. A handoff stays on the source host so the destination can access the same directory.

The picker pins its SSH destination for its lifetime. If you change the saved destination, reopen the picker before taking action on remote rows. Dev checks the configured SSH name. Changing where that name resolves requires separate SSH host key verification. Updated clients and helpers check the pane and session creation time before closing a window. Older helpers only supply the target and port.

### Local mode

The picker launches the same binary as a local helper. It starts a private `tmux -L dev-local` server on demand. The local session engine needs no SSH or system service. The optional [shared queue](integrations.md) can use its own SSH connection. Agents see `DEV_CLIENT=Local` and a loopback preview port in the range 32000–48999. Run the preview server on that port and open it directly.

The local helper stores its settings in `~/.config/dev/local/`, runtime state in `~/.local/state/dev/local/`, and PNGs in `~/.cache/dev-paste-local/`. A single worker monitors live sessions every 15 seconds and replenishes configured spares. It exits when no sessions remain. Optional warming may keep a session alive. Set each profile's `warm` count to zero for on-demand starts. Existing sessions keep running. The worker checks for expired images during maintenance. Cleanup may wait until you next open Dev.

The client keeps up to 512 visit timestamps in `~/.local/state/dev/visits.json` keyed by destination identifier, tmux target and port. It stores no conversation titles or transcripts there. The client saves row density, stripes, sort order and host stats visibility in `~/.config/dev/appearance.toml`. Its tabs setting and appearance apply across workspaces. `~/.config/dev/default` holds the location chosen in setup. Outside tmux the installed client creates a temporary `dev-desk-<pid>` server for shortcuts on attach. Closing that outer session leaves the workspace server running.

### Open the shared sessions on the Linux host

If the Linux machine already runs Dev for SSH clients, you can open that same
workspace from a terminal on the machine itself. Install the client under the
same account as the helper and opt in once.

```sh
./install client
test -x ~/.local/libexec/dev-session && touch ~/.config/dev/local-service
dev --local
```

With this file present, Dev uses the installed `dev-session` helper for the
local picker, new sessions, shortcuts and attachments. The service owns the
workspace, profiles and warm pool. It uses the same `tmux -L dev` server that
SSH clients see. Each computer keeps its own visit history, preferences and
optional Drawdown report. A session running only on a laptop stays there.

To return to the separate local workspace, move `~/.config/dev/local-service`
aside and reopen Dev. Both sets of running sessions survive the change.

### SSH mode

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
| Client | `~/.local/libexec/dev-shortcuts.conf` | Local tmux picker and image shortcuts |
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
| `DEV_HOST` | Override the SSH destination for one launch. Use the persistent host file for separate tmux windows. |
| `DEV_INITIAL_PICKER=1` | Reuse the launching local pane for the first connection. |
| `DEV_NO_FEED=1` | Bypass the shared dashboard. Useful for diagnosing connectivity. |
| `DEV_REDUCE_MOTION=1` | Keep background points still. |
| `dev --switch` | Open the standard picker and reuse matching connections in this tmux session. |
| `dev --tour` | Replay first-run setup with two fictional hosts. No saved changes, SSH probes or agent launches. |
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

### Ctrl-K, Ctrl-N or Ctrl-V behaves differently

Check whether the client is inside **local** tmux. Run `tmux list-keys -T root C-k` in a separate local shell. Substitute `C-n` or `C-v` to check the other bindings. Local dev connections source the shortcut file. In ordinary panes it passes the original key through. Sourcing replaces any existing bindings for those keys. Customize the installed file if needed or keep a separate tmux server for dev. An update reinstalls the supplied file.

### Updates and removal

Build and install from the same reviewed revision on each machine. Update the host first, then the client. Existing agent processes keep their settings. Review changes to the example config and merge them manually into your private copy. Reopen old pickers to load new client code.

To pause replenishment, run `systemctl --user disable --now dev-ready.timer` on the host. This leaves active terminals running. Review worktrees and save changes before stopping the server. Stopping `dev.service` can end every session. Remove only the installed files you no longer need, restore any earlier local tmux bindings and preserve project directories.

## Reproduce the screenshots

From the repository root, run `cargo build --locked --release`, install Pillow in a disposable Python environment and run `python3 docs/capture.py`. The renderer uses Menlo on macOS. On Linux set `DEV_FONT` to a monospace font supporting the displayed glyphs. The script uses a temporary home and a private tmux socket. It accepts only demo commands and checks for fictional data before rendering each view. It writes PNGs under `docs/`.

## Source map

| File | Responsibility |
| --- | --- |
| [main.rs](../src/main.rs) | Entry points, shared types, path handling |
| [ui.rs](../src/ui.rs) | Layout, keyboard and mouse handling, dialogs, synthetic data |
| [fleet.rs](../src/ui/fleet.rs) | Combined session lists and host choice |
| [tools.rs](../src/ui/tools.rs) | Background queue and quota indicators |
| [layout.rs](../src/ui/layout.rs) | Shared terminal geometry, navigation and controls |
| [desk.rs](../src/ui/desk.rs) | Inbox question details, history and Drawdown |
| [monitor.rs](../src/monitor.rs) | Per-host sampling and process trees |
| [native.rs](../src/native.rs) | Local helper, workspace and maintenance |
| [onboarding.rs](../src/ui/onboarding.rs) | First run, location and workspace settings |
| [client.rs](../src/client.rs) | SSH, port forwarding, local tmux, clipboard |
| [feed.rs](../src/feed.rs) | Owner-only dashboard sharing and idle expiry |
| [hub.rs](../src/hub.rs) | Session identity, catalog, status, warm pool and RPC dispatch |
| [peers.rs](../src/peers.rs) | Per-pane directory, progress, bounded inboxes and notification hooks |
| [projects.rs](../src/projects.rs) | Pinned worktrees, Git summaries, comparison and handoff |
| [tests/hub.rs](../tests/hub.rs) | Isolated lifecycle integration test |

## Host activity

The combined picker displays both machines, including a Mac with no local agents. An explicit single-host picker shows only the selected machine. Click a host for its own full-screen Stats window. Switch machines using Tab, the arrow keys or a host name at the top. Gauges, recent history and session CPU and RSS refresh while the screen is open. Use the mouse wheel or Page Up and Page Down to scroll the list. Click **← Sessions** or press **Ctrl-K** to return to the picker. Escape closes Stats. One process CPU at 100% uses one core. Summed RSS can count shared pages more than once. Linux network counters cover the whole Tailscale interface. SSH timing includes a round trip to the dashboard helper. They are separate measurements. No SSH timing appears in local mode.

Dev's tmux server owns the bottom line. Its host comes from the local machine label or the server's short hostname. The title follows the same pane metadata as the picker, with the session name as a fallback. The outer desktop tmux server keeps its own line hidden. Fresh installs use [tmux.conf](../tmux.conf). Existing custom server configurations are preserved by the installer. Copy only the Dev session bar block to adopt the line on an existing installation.
