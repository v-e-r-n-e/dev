# Security and privacy

Use dev on machines and accounts you control. A host login can run arbitrary commands as that user. Every agent on the same account shares the permissions of that account. A worktree separates edits but provides **no security isolation**. Use separate operating system users or VMs for untrusted tasks.

## What moves

| Event | Data flow |
| --- | --- |
| Open the picker | The host reports session IDs, program names, titles, directories, port numbers, inferred status, agent availability and counters over SSH. |
| Infer status | The host reads visible tmux text in memory to recognize prompts. The dashboard sends labels and status, excluding the captured screen. Titles and filenames can still contain sensitive text. |
| Use the local feed | A short-lived process shares the latest snapshot and meters through a Unix socket in a private directory. The feed carries no action requests. Other processes running under your login can read it. |
| Attach | OpenSSH requests a PTY, attaches tmux and attempts a loopback-only forward for the session’s preview port. The SSH master can stay open for up to 12 idle hours. |
| Paste an image | An explicit Ctrl-V can read the system clipboard and send PNG bytes over SSH. Files remain private on the host until cleanup. Inspect the attachment before submitting. |
| Parallel launch | The chosen CLIs receive the same task. Their providers may receive code or other context according to their own settings. |
| Handoff | You review the generated title, directory, status, Git metadata, changed filenames and next step. The destination receives that message on confirmation. |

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
