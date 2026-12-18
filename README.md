<div align="center">

# Dev

**One terminal for your coding agents, here and over SSH.**

[Try the demo](#try-the-demo) · [Install](#install) · [Connect a host](docs/ssh.md) · [Agent messages](docs/messages.md) · [Shortcuts](#keyboard-shortcuts) · [Privacy](SECURITY.md)

</div>

![Dev showing five fictional sessions on workbox. Claude Code is working on the lunar map, Codex needs approval, and Pi has a test ready for review.](docs/picker.png)

Run `dev` to see what’s running, where it’s running, and what needs you. Type part of a task name and press **Enter** to pick up the conversation. Close your laptop and the agents on your server keep working.

Dev is a Rust terminal app built on tmux and OpenSSH. It launches the CLIs you already use, with their own logins, settings, and approval prompts. Start with **Codex**, **Claude Code**, **Antigravity**, **OpenCode**, **Pi**, a **shell**, or [add your own command](docs/agents.md).

## Try the demo

With Rust 1.89+, Cargo, Git, and a C toolchain installed, run the following on macOS or Linux.

```sh
git clone https://github.com/v-e-r-n-e/dev.git
cd dev
cargo run --locked --release -- --tour
```

**Already installed? Run `dev --tour`.** You can replay setup at any time. The tour uses sample data and keeps your real settings and sessions untouched.

| Pick a machine | Review the workspace |
| --- | --- |
| [![Dev's guided first run with local, SSH, and demo choices](docs/welcome.png)](docs/welcome.png) | [![Practice workspace with a folder, first terminal, and optional spare](docs/setup.png)](docs/setup.png) |

1. Press **Enter** twice to take the local path into the practice picker.
2. On **New session**, use **← →** or click the host name. Press **Tab** to cycle agents, then **Enter** to preview exactly what would launch.
3. Press **Esc** to return. Try **Ctrl-K** and type `orb` to find the Orbit tasks. **Ctrl-O** opens Inbox. Type `Canvas` and press Enter to inspect a sample question. Try **2**, type a note, press Enter and then **U** to undo. The demo stays offline.

[![Practice picker showing local and remote sessions with workbox selected on the New session row](docs/destinations.png)](docs/destinations.png)

Use `dev --demo` to jump straight into the sample picker. Run `dev agents --demo` for a text preview of the agent directory.

| Switch by task | Find work waiting on you |
| --- | --- |
| [![Switch filtered to the two Orbit tasks](docs/switch.png)](docs/switch.png) | [![Inbox showing a pending approval, a task ready to review and an open question](docs/inbox.png)](docs/inbox.png) |

The demo runs offline after compilation. It uses fictional sessions, starts no agents, and needs no SSH host or API key. [All screenshots come from these demo screens.](docs/capture.py)

## Install

You’ll also need **tmux 3.3+** for live sessions. From the checkout above, install the client under `~/.local/bin`.

```sh
./install client
export PATH="$HOME/.local/bin:$PATH"
dev
```

Keep that directory on your shell’s `PATH` for future terminals.

1. Select **This Mac** or **This computer**. Dev checks which commands are installed.
2. Choose a trusted **Starting folder**. On **First terminal**, use **←** and **→** to choose **Shell** or a CLI you’ve signed in to.
3. Leave **Keep one ready** off for a first run. Choose **Open workspace**, then **New session**.

**Try reconnecting.** In a Shell session, run `sleep 300`. Close the terminal tab, open another, and run `dev`. Select the same shell and press **Ctrl-C** to stop the timer. Closing a tab disconnects you. **Close session** ends the processes in that session.

### Add an SSH host

[Set up a Linux host](docs/ssh.md), then run `dev --setup` and choose **SSH host**. Enter a verified SSH alias or `user@host`. Install and authenticate each CLI on the machine where it runs. Dev doesn’t sync code or copy logins between machines. Each CLI keeps its own provider and data-sharing settings.

**Enter starts a session on the host shown in the row.** The combined picker starts with your preferred machine. On **New session**, press **←** or **→** or click the host name to switch for this launch. Each machine keeps its own agent selection. Use **?** for Actions. Search by host name to narrow the list.

| Run | Open |
| --- | --- |
| `dev` | The combined picker, or setup on first use |
| `dev --local` · `dev --remote` | Just this computer or just the configured SSH host |
| `dev --setup` | Setup and the preferred location |
| `dev --local --setup` | The local starting folder and preferred terminal |

Local sessions need no server. Each machine runs its own tmux sessions. They survive a disconnected client while that machine stays up. A reboot ends them.

## Working with agents

### Coordinate work across terminals

Two agents are working on the same project. Before changing the renderer, one can check who’s editing the map and send a note to that exact session.

```sh
dev agents
dev agents status "Editing map labels in labels.rs"
dev agents send p7-4c9bf06df1ac "Can I take the terrain shader?"
dev agents inbox
```

Run these inside a Dev agent pane. On a machine with only the SSH helper installed, use `"$DEV_BIN" agents` in place of `dev agents`. Replace the example ID with one from the directory. Each row shows the task, project, activity and any progress note the agent chose to share. A **✉** count on a session means its agent has mail.

Mail stays in tmux on the same machine and disappears when the recipient pane closes. Sending a note never types into a terminal or answers a permission prompt. Agents can check their inbox, wait for a reply, or opt in to a reminder after a tool call. [Try a conversation, set up reminders or read the JSON interface](docs/messages.md).

### Keep a terminal ready

![Agent chooser with ready counts for six profiles](docs/agents.png)

**Ctrl-A** opens the agent chooser. Profiles start on demand by default. Set `warm = 1` to keep a real CLI waiting at its prompt. Dev hands you the spare and starts a replacement when the memory budget allows.

Prelaunch can run hooks and contact providers before you type anything. Review the [profiles and memory controls](docs/agents.md) before enabling it.

### Compare two approaches

Open **Actions → Workflows** for parallel runs, comparisons and handoffs. The menu shows the actions available for the selected machine and session.

1. Commit a baseline in a trusted Git repository. Press **Ctrl-P**, select two agents, and give them one task.
2. Dev creates a branch and worktree per agent from that commit. Uncommitted edits stay in the original checkout.
3. Select a session and press **Ctrl-D** to compare commits, changed files, and untracked paths. Review the diffs before merging.

**Ctrl-G** prepares a handoff to another agent on the same machine. You can review the folder, Git details, filenames, and next step before sending. The original session stays open.

> Worktrees separate edits. Agents running as the same user can still read the same files. Keep secrets out of task text, titles, and handoffs. [See what moves between machines and providers.](SECURITY.md)

[See the agent selection screen](docs/parallel.png) · [Walk through a parallel run](docs/workflows.md#compare-two-approaches) · [Preview a running app](docs/workflows.md#view-a-running-app) · [Paste an image](docs/workflows.md#image-paste)

### See where the time and money go

Click a host at the bottom of the picker to see CPU, memory, GPU, and disk usage. The session list helps you spot which task is using a core or holding memory. SSH timing and Tailscale traffic appear separately when available.

Click **← Sessions** in the upper left of Stats or Drawdown, or press **Ctrl-K** to return directly to the picker. In tmux the report stays open at your place.

[![Host activity for workbox with resource history and session CPU and memory](docs/stats.png)](docs/stats.png)

| Inbox · Question detail | Drawdown |
| --- | --- |
| [![An example export decision with context and a recommended answer](docs/questions.png)](docs/questions.png) | [![Fictional quotas, reset times, token totals, and a monthly forecast](docs/drawdown.png)](docs/drawdown.png) |
| Open **Inbox** to see questions alongside agent approvals and reviews. Answer questions inline. **History** holds answered and withdrawn questions. | Check account availability, spend and resets. Click **Tokens today** or press **T** for exact consumption. |

The Drawdown badge counts usable accounts among those ranked by the collector. For example, **4/5** means four of five are ready. Inbox works with session alerts alone. Connecting the private queue adds questions. Drawdown reads an existing collector report. [Integration setup and data requirements](docs/integrations.md).

On a Mac, [Dev Inbox](docs/integrations.md#mac-notifications) puts open questions in the menu bar. Answer a short question from its banner or click through to the exact conversation in Dev. **Ctrl-O** opens Inbox from a managed terminal. A mint count in the tmux line keeps waiting questions visible after banners disappear.

## Keyboard shortcuts

Press **?** in the picker to see [actions for the selected row](docs/actions.png). You can also right-click. Sessions start in **Last visited** order. Click the time column to reverse the order, then again to reset. Other columns start in ascending order. **Ctrl-S** opens the same choices. Dev remembers your sort across tabs.

Times are local to your terminal. They show when you visited a session in Dev or when a question was asked. **Ctrl-S → Last active** switches to tmux activity, which includes agent output. **Session details** includes the full timestamp and time zone.

| In the picker | Action |
| --- | --- |
| Type · ↑ ↓ · Enter | Filter, select, and open |
| Ctrl-N · Ctrl-K | Highlight New session |
| Ctrl-O | Toggle the inbox |
| Ctrl-A · Tab | Choose an agent · Cycle installed agents |
| Ctrl-L · Ctrl-S | Change location · Sort sessions |
| Ctrl-P · Ctrl-D · Ctrl-G | Run in parallel · Compare changes · Prepare a handoff |
| Ctrl-T · Ctrl-R | Toggle side tabs · Refresh |
| Ctrl-X | Review and confirm closing a session |
| ← → on New session | Switch between configured hosts |
| Ctrl-W · Ctrl-U | Delete the previous word or path component · Clear the field |
| Esc | Go back or leave |

Dev also recognizes **Option-Backspace** and **Ctrl-Backspace** for a word, and **Command-Backspace** for the line when your terminal forwards the modifier. If the terminal sends plain Backspace, use **Ctrl-W** and **Ctrl-U**. These bindings apply to Dev’s own text fields. Attached agents keep their own shortcuts.

**While attached**, press **Ctrl-K** to open the same full-screen picker as a fresh tab. The previous session is highlighted when available. **Ctrl-K**, **Enter** toggles between your two most recent sessions. **Ctrl-N** opens the same picker with **New session** highlighted. Press Enter to launch or Esc to return. A fresh tab starts on **New session**. Press Home to reach it from anywhere in the list, change hosts with ← →, or type to search. Esc from the unfiltered picker returns to your agent. **Ctrl-V** transfers a clipboard image to the selected machine and inserts its path for review. Use your terminal’s usual shortcut for text. Check the [tmux bindings](dev-shortcuts.conf) if you already use those keys.

<details>
<summary><strong>Compact rows, zebra stripes, and side tabs</strong></summary>

Open **Actions → Appearance** to set row density, zebra stripes, side tabs and host stats. Dev saves these settings on the client. Set `DEV_REDUCE_MOTION=1` for a still background.

![Compact picker with alternating row backgrounds](docs/compact.png)

Press **Ctrl-K**, then **Ctrl-T** for a persistent list beside your agent. The [optional sidebar](docs/tabs.png) uses a 29-column tmux pane and stays hidden in windows narrower than 94 columns.

</details>

## Development

```sh
cargo fmt --check
cargo clippy --locked --all-targets -- -D warnings
cargo test --release --locked
cargo build --release --locked
for test in tests/*.py; do python3 "$test" || exit 1; done
```

On Linux with tmux and Git, run `cargo test --release --locked --test hub -- --ignored` for the isolated launch and handoff test. The optional `node tests/owner.cjs` test uses Playwright and Chromium with mocked requests.

[Contributing](CONTRIBUTING.md) · [Architecture and troubleshooting](docs/operations.md) · [Reproduce the screenshots](docs/operations.md#reproduce-the-screenshots) · [Security and reporting](SECURITY.md)

## License

Dev is available under the [MIT License](LICENSE). Copyright © 2026 verne.
