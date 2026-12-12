# dev

**A terminal switcher for coding agents that live on another machine.**

Run `dev` on your laptop. Pick a task, resume a running agent, or claim a fresh one that's already at its prompt. Close the laptop and the agents keep working on the host. Come back from any terminal with SSH access.

![The dev picker with five example sessions, an approval request, and host statistics](docs/picker.png)

[Install](#install) · [Keyboard shortcuts](#keyboard-shortcuts) · [Agent profiles](docs/agents.md) · [Workflows](docs/workflows.md) · [Operations](docs/operations.md) · [Privacy](SECURITY.md)

## Try it without a server

```sh
git clone https://github.com/v-e-r-n-e/dev.git
cd dev
cargo run --locked --release -- --demo
```

Press **Ctrl-A** to see the agent pool, **Ctrl-O** to open the inbox, or **Ctrl-K** and type `orb` to find the two sessions working in Orbit. Press **Esc** to step back. The demo runs offline after compilation. It uses the same interface as a live connection, with fictional data and no agent launches. All screenshots in this repo come from [that demo](docs/capture.py).

## What stays where

| On your terminal | On the Linux host |
| --- | --- |
| Rust picker, local filtering, mouse input, optional tmux popup and tabs | Agent CLIs, credentials, code, builds, Git worktrees |
| One SSH dashboard channel while the picker is open | Dedicated tmux server and a user timer for unattended upkeep |
| Loopback preview forwarding while attached | Persistent interactive sessions and a separate supply of unused terminals |

The picker speaks SSH. It needs no iTerm integration, inbound port on your laptop, web service, or hosted account. You can use a desktop, mini PC, or VM as the host. The same setup works over a private network such as Tailscale. For a single-machine setup, point SSH at a Linux account on the same computer.

## Install

Build the same checkout on both machines with **Rust 1.89+**, Cargo and a system linker. Use a current stable Rust toolchain. The client targets macOS and Linux. The host needs Linux, a running systemd user manager, Git, OpenSSH and tmux 3.3+ at `/usr/bin/tmux`. A compatible local tmux enables the popup, sidebar and clipboard bridge. A terminal with 24-bit color and a monospace font works best.

### 1. Prepare the host

Install and authenticate the agent CLIs you want to use under your own account. Shell alone is enough to test. Pick a trusted starting directory. The default is `~/wiki`.

```sh
git clone https://github.com/v-e-r-n-e/dev.git
cd dev
mkdir -p ~/.config/dev ~/projects
printf '%s\n' '~/projects' > ~/.config/dev/workspace
cp agents.toml ~/.config/dev/agents.toml
```

Review the [profiles](agents.toml) before starting. Each installed command with `warm > 0` may run unattended in the selected folder. Remove profiles you don't want. Set `warm = 0` for manual launches only. On an existing installation, edit the existing private config and skip the copy above.

```sh
./install host
systemctl --user status dev-ready.timer
~/.local/libexec/dev-session picker
```

The installer builds the binary, installs three user units, starts the timer and attempts a first fill. It preserves existing profile, workspace and tmux configuration files. Review [what it installs](docs/operations.md) if you already have a tmux server named `dev` or units with those names.

### 2. Connect from your laptop

Replace `workbox` with an SSH alias or `user@hostname`. Connect once with regular SSH and verify the host key. Use an SSH key or another authentication method that works for noninteractive connections.

```sh
ssh workbox 'command -v tmux && systemctl --user is-active dev-ready.timer'
git clone https://github.com/v-e-r-n-e/dev.git
cd dev
./install client
printf '%s\n' workbox > ~/.config/dev/host
export PATH="$HOME/.local/bin:$PATH"
dev
```

For the full experience, run `dev` inside **local tmux**. Starting outside tmux still gives you the full picker and remote session persistence. To launch directly in a dedicated tmux session from any terminal, use the following command.

```sh
tmux new-session -s desk 'DEV_INITIAL_PICKER=1 "$HOME/.local/bin/dev"'
```

Open **Shell** first. Check `pwd`, `hostname`, and `echo "$PORT"`. Leave a process running and disconnect the client. Open `dev` again and select the same task. See [first connection and detaching](docs/workflows.md) for nested tmux shortcuts.

## Go deeper

Press Enter to open the highlighted row. To see what else you can do, use **Actions**, right-click a session, or press **→**. The menu adapts to the selection. For instance, a parallel session offers a comparison with its siblings.

![Context menu on a fictional session showing session details, handoff and shortcuts](docs/actions.png)

## Keyboard shortcuts

| Key | In the picker |
| --- | --- |
| Type, ↑ ↓, Enter | Fuzzy search tasks, folders, status, IDs or agents, then open |
| → or ? | Open Actions for the highlighted item |
| Tab | Cycle installed agents and focus **New session** |
| Ctrl-A | Choose an agent, check warm counts or add a profile |
| Ctrl-K | Search existing sessions and agent launchers |
| Ctrl-O | Toggle the attention inbox |
| Ctrl-P | Send a task to 2–6 agents in separate worktrees |
| Ctrl-D | Compare changes in a parallel group |
| Ctrl-G | Prepare a handoff from the selected session |
| Ctrl-T | Toggle optional left tabs |
| Ctrl-X | Choose whether to stop the highlighted session |
| Ctrl-R | Request a fresh snapshot |
| Ctrl-U, Esc | Clear the search, go back or leave |

Hover to highlight, scroll to move, or click to select. The agent name on **New session**, the inbox, and **Actions** are clickable. The last successfully launched profile becomes the local default.

### Jump between agents

![Agent picker with warm counts and Add agent](docs/agents.png)

In a connected local tmux pane, **Ctrl-K** opens a searchable popup over your agent. Choose a session or type an agent name to launch another one. Esc returns to what you were doing. The popup and clipboard shortcuts use [two root key bindings](dev-shortcuts.conf). Review these before installing if you already bind Ctrl-K or Ctrl-V.

<table>
<tr><td width="29%"><img src="docs/tabs.png" alt="Optional vertical tabs with colored agent names and session states"></td><td>

**Prefer a visible list?** Press **Ctrl-K**, then **Ctrl-T**. A 29-column pane on the left shows the same sessions. Select a task to switch. Focus the sidebar and press **Ctrl-T** again to turn it off.

Tabs start off. The client remembers the preference and leaves windows narrower than 94 columns alone. A sidebar is a local tmux pane. It uses no terminal-specific tabs API.

**Want a calmer screen?** Set `DEV_REDUCE_MOTION=1` before starting the picker.

</td></tr>
</table>

## Work with multiple agents

- **Inbox** surfaces approvals, questions, sign-in, setup and completed work detected by the host. The indicators are best-effort. Open the session to see the actual prompt.
- **Parallel** pins one commit and creates a branch and worktree for each agent. You review the result and choose what to keep.
- **Handoff** generates a small Git-aware summary. Add the next step and review exactly what the receiving CLI gets. The original stays open.
- **Warm pools** start interactive CLIs ahead of time. If none is available, the launcher can start one directly. A CLI may still require trust, authentication or provider setup.

[Walk through a parallel run, compare branches and hand off the result →](docs/workflows.md)

## Development

```sh
cargo fmt --check
cargo clippy --locked --all-targets -- -D warnings
cargo test --locked
# Linux, Git and tmux required for the isolated integration test
cargo test --locked --test hub -- --ignored
```

The integration test uses stand-in agents, a unique tmux socket, a temporary home and a throwaway Git repository. See [architecture, tests and troubleshooting](docs/operations.md). Please read [security and data handling](SECURITY.md) before using the launcher with private repositories.
