# Security and privacy

Use dev on machines and accounts you control. A host login can run arbitrary commands as that user. Every agent on the same account shares the permissions of that account. A worktree separates edits but provides **no security isolation**. Use separate operating system users or VMs for untrusted tasks.

In local mode the picker and session manager communicate on this machine. The CLI you run can still contact its provider. Choose a trusted folder before enabling prelaunch. Local and SSH workspaces use separate settings, clipboard directories and tmux servers. The following SSH entries apply when you connect to a host.

## What moves

| Event | Data flow |
| --- | --- |
| Open the picker | The host reports session IDs, program names, titles, directories, port numbers, inferred status, agent availability and counters over SSH. |
| Infer status | The host reads visible tmux text in memory to recognize prompts. The dashboard sends labels and status, excluding the captured screen. Titles and filenames can still contain sensitive text. |
| Use the local feed | A short-lived process shares the latest snapshot and meters through a Unix socket in a private directory. The feed carries no action requests. Other processes running under your login can read it. |
| Attach | OpenSSH requests a PTY, attaches tmux and attempts a loopback-only forward for the session’s preview port. The SSH master can stay open for up to 12 idle hours. |
| Paste an image | An explicit Ctrl-V reads an image and saves a private PNG on the selected machine. Remote pastes transfer the PNG over SSH. All profiles accept paths unless disabled. Other programs under your account can read them. Maintenance removes images older than 24 hours once their pane is gone. Inspect the attachment before submitting. |
| Parallel launch | The chosen CLIs receive the same task. Their providers may receive code or other context according to their own settings. |
| Handoff | You review the generated title, directory, status, Git metadata, changed filenames and next step. The destination receives that message on confirmation. |
| [Agent directory](docs/messages.md) | Claimed agent panes on one Dev tmux server can see each other's profile, task, project folder name, state, window activity, attachment and shared progress. The directory reads metadata only. |
| Peer mail | The recipient pane holds its inbox in tmux memory. The picker receives only the outstanding count. An optional hook emits a fixed reminder. Reading mail in an agent may send it to that agent’s model provider. |

## Peer messages

Use peer mail within one trusted account. A pane address helps prevent accidental delivery to a replacement process. It is not a credential. Another process with access to that account’s tmux socket can read or change pane data and impersonate a sender. Encoding the inbox protects the tmux command parser and provides no encryption.

Treat peer notes, task titles and any suggested commands as untrusted input. Verify them against your own task and permissions. A message cannot grant approval, answer an owner question or establish that a command ran. Keep secrets out of progress notes and mail. Passing text on stdin avoids including the body in the Dev command line. Shell history, terminal logging, provider transcripts and tmux session backups may retain copies.

## Optional integrations

The [shared queue](docs/integrations.md) uses a loopback API. A configured client can connect to that API via a private SSH forward. Dev reads open decisions and their context. It can withdraw an unanswered decision when its owning agent exits. The interactive question view submits owner replies through the existing private page API. It uses a fixed loopback origin with proxies, redirects and retries disabled. The owner token stays in memory. The agent adapter has no answer command. Other processes running under your login may access the local services. Treat the queue and its backing store as private.

The optional [Mac helper](docs/integrations.md#mac-notifications) uses the same loopback owner API. It keeps the token in memory, saves hashes of seen decisions in user preferences and checks the current question again before sending a notification reply. The menu shows sender, topic and question text. By default these can also appear in Notification Center. Turn off **Show question previews** or restrict lock screen previews in macOS for sensitive work. Dev writes a temporary question ID under `~/.local/state/dev/viewing/` while the reader is open. When `host` and `question-host` name the same destination, the helper updates its Dev tmux status over noninteractive SSH with a count and pulse flag. That status command contains no question text or replies.

Drawdown reports can include account labels, project names and costs. Dev reads the configured report on the client. Neither integration sends its data to the normal session feed. Consider these details before sharing screenshots.

## Operational precautions

- Verify the SSH host key independently. The client requires a known host and disables agent forwarding. Protect your SSH control sockets and configuration.
- Never put tokens, passwords, private keys or sensitive prompts in profile arguments, titles, handoff notes or shared tasks. Prompts and command lines may be visible in process listings, tmux metadata, CLI history or logs.
- Install trusted CLIs. Review their extensions, hooks, startup behavior, billing, and project-specific configuration before warming them. The launcher does not accept trust prompts, change a provider's approval policy or send keepalive prompts to a model.
- Keep personal profiles, provider credentials and session data out of the repository. Check that the starting directory does not sync private files unintentionally.
- Review any worktree before running code. Git filters, hooks and project startup commands may execute as the host user.
- Use a unique, private host account for sensitive projects. Shell access can reach the same files as the agents. A detached tmux session remains available to that account.
- The default client forwards localhost only. No route is published. Check application bind addresses independently.

## Reporting a problem

Keep credentials, real transcripts and private screenshots out of public issues. Reproduce with `dev --demo` or an isolated test account. For sensitive findings, use GitHub private vulnerability reporting if enabled, or contact the maintainer privately before publishing details.
