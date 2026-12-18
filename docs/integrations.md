# Questions and quota tracking

[Home](../README.md) · [Operations](operations.md) · [Privacy](../SECURITY.md)

These two integrations are optional. The picker loads them in the background on the client. A stock installation needs neither service.

Inbox and Drawdown share the picker’s density and row stripes. Type directly to search Inbox. In History and Drawdown, click the search field or press `/` to filter a section. Open **Actions** with `?` for contextual commands and **More** with `m` for the full section list. In Drawdown, History, Records and Sources live there. Escape clears the filter or returns from a detail view.

In Drawdown, **← Sessions** in the upper left or **Ctrl-K** goes straight to the picker, even during a search. Very narrow terminals show **← Home**. In tmux, Dev focuses the picker that opened the report and keeps the report window open with its search and selection. If that picker has closed, Dev opens Sessions in the report window. Use **q** to close the report instead.

## Open Questions

Use **Inbox** or **Ctrl-O** for open questions, reviews and approvals. The session picker keeps a summary of each open question on the client. Selecting a question loads its details by ID. The question view includes an inline reply field. Select a choice with its number or the mouse, type an optional note, then press Enter. For a text-only reply, type directly or press Enter first to start with a number. Use Ctrl-J for a line break. Esc stops editing. During the server’s undo window, **U** restores the draft and **S** commits immediately. Provider approvals stay in the agent CLI.

**History** holds answered and withdrawn questions and stays out of the badge count. **← Inbox** returns from a question or History to the filtered list. **Ctrl-K** goes straight to **New session**. The older `dev questions` shortcut opens this same Inbox.

A Dev agent can ask for a decision with the same command regardless of provider.

```sh
q ask --topic export --option "PNG" --option "SVG" --recommend "SVG" "Which format should the export use?"
q wait QUESTION_ID 600
```

Use the ID printed by the first command. Agents can continue independent work and check again after a timeout. A closed pane withdraws its own open questions. A renamed session, a detached client and a failed connection leave its questions open. Answers and questions without a verified owner stay intact. Dev checks after an explicit close and during maintenance, typically every 15 seconds. If the queue is unreachable, reconciliation needs both the queue and the session manager to be available again.

### Adapter setup

The [Python adapter](../dev-q) uses only the Python standard library. It talks to the private Open Questions HTTP API on port 8899. It has no answer command. Keep the server and its private data outside the repository. The [owner interface](../questions/) supplies the four page assets consumed by the API server. Install them in its runtime page directory after backing up any previous assets. Keep the server's same-origin policy, page nonce and owner token substitution enabled.

1. Run one server on the machine that owns the queue. Use the existing store and bind only to `127.0.0.1:8899`. The server should reject withdrawals while an answer is in the undo window.
2. Install `dev-q` as `~/.local/libexec/dev-q` on both machines, with mode 700. Link `~/.local/bin/q` to it after checking for any existing command. The adapter uses Python 3.9 or later.
3. On a client that needs a tunnel, put the SSH destination alone in `~/.config/dev/question-host`. The adapter requests a private localhost forward with verified host keys and noninteractive SSH. Leave this file absent on the queue server. Verify `q status` on each machine.
4. Point your agents at `~/.local/bin/q` for owner decisions. Dev sets `Q_FROM` and `DEV_QUESTIONS` for new launches. The adapter records only the question ID and pane identity under `~/.local/state/dev/question-owners/`. An agent using a separate API or a CLI's built-in interactive prompt bypasses that ownership link.

The question server stores exactly what you ask and answer according to its own retention rules. Keep secrets out of questions. The dedicated SSH connection can persist for an hour. The optional queue may use this connection even in a local workspace.

Use one decision per question, at most 160 characters. Put the background in `--context` or `--context-file`. The list extracts a brief headline and preserves the original question in the details. Browse open, answered and withdrawn records. Dev uses the private owner page’s existing token and loopback API in memory. It rechecks the question before submitting and never opens a browser. The standalone page also supports browser-local snoozing. Browser notifications require an explicit opt-in. No links or images from a question fetch external content. The terminal reads up to 500 closed records alongside the open queue.

### Mac notifications

Dev Inbox is an optional menu bar app for macOS 13 or later. Install Dev first, configure the question adapter above and verify `~/.local/libexec/dev-q status`. With the Xcode command line tools installed, run these from the repository root.

```sh
macos/install check
macos/install
```

The first command builds and verifies a disposable bundle. The second installs an ad hoc signed app in `~/Applications` and a user login job at `~/Library/LaunchAgents/dev.verne.inbox.plist`. Choose **Allow** when prompted. You can also enable **Dev Inbox** in **System Settings → Notifications**. The menu and tmux count work with banners disabled.

- **Spot a question.** The menu shows open decisions, with blocking ones first. A filled dot marks an agent waiting on you. A brief mint pulse in the Dev status line announces arrivals. Its count excludes approvals, reviews and answers awaiting commit. Use the current [tmux status format](../tmux.conf) and [client shortcuts](../dev-shortcuts.conf) when upgrading an existing installation.
- **Answer.** Expand the banner for two short, distinct choices, or **Reply** on a free-text question. Click a banner or menu entry to read the full context in Dev. Dev opens a new tmux window for the question and brings the selected terminal forward. You can also run `dev questions ID` or press **Ctrl-O** in a managed session to open Inbox. Arrivals alone never raise a terminal window.
- **Choose a terminal.** In the Dev Inbox menu bar, choose **Open In → Automatic** to follow the most recently active Dev client. With no attached client, Automatic opens Terminal.app. You can pin an installed iTerm2, Terminal, Ghostty, Alacritty, WezTerm or kitty instead. Dev then prefers that app’s most recent attached Dev client and launches the selected app if needed. Your choice stays on this Mac. iTerm2 also gets a focus request for the specific session. If the terminal ignores it, macOS can still bring the app forward. Quick replies leave your focus alone.
- **Stay focused.** One listener handles all tabs. The initial backlog stays quiet. Already viewed arrivals, duplicate events and reconnects with unchanged data produce no extra alerts. Answered and withdrawn items disappear on refresh. Banners use normal macOS notification priority. **Quiet chime** starts off. Turn off **Show question previews** to hide banner content and disable quick replies. The menu still lists questions.
- **Reconnect.** The helper listens to the queue event stream and retries after sleep or a broken tunnel. Use **Reconnect** from the menu to retry immediately. If an answer cannot be confirmed, check Inbox before retrying.
- **Remove.** Use **Quit Dev Inbox** to stop the helper until the next login, or run `macos/install uninstall` to remove the login job and move the app to Trash. Uninstall leaves the shared queue, preferences and terminal configuration intact.

To test without posting a real question, run `python3 tests/notifications.py` on a Mac. It uses a disposable loopback queue and does not show a system notification.

## Drawdown

Select **Drawdown** in the header or in **Actions**. Use Tab or the left and right arrows for pages, up and down for entries, Page Up and Page Down for details, and `/` for search. Select a row with the mouse and scroll over either pane. Narrow terminals show one pane at a time. Enter opens the details and Escape returns. Press `q` to close. The same controls work in Questions. Inside tmux the picker creates or reuses a window for each tool. In a standalone terminal closing a tool returns to the picker.

Dev reads an existing JSON report on the client. Put its absolute or home-relative filename in `~/.config/dev/drawdown`. Without that setting Dev checks for `last_report.json` under `~/.local/share/dev`, `~/.local/share/drawdown` and `~/.local/share/tally`, in that order. The header counts usable accounts among enabled accounts with a known ranking. **4/5** means four of five are ready. An em dash means the collector supplied no usable ranking data. Dev marks a report old when the file or generation time is more than five minutes old. The window refreshes every 20 seconds or on `r`.

- **Overview** shows account availability, actual spend this month, monthly forecast and today’s tokens. Each enabled account with quota data has one row. The key limit is the one the collector uses for routing. If the collector omits that limit, Dev shows the lowest available reading. Click **Accounts ready** for routing details, or select a row and press Enter for its key limit. Escape returns to the previous selection. The **Budget** tab (0) includes the full spending report, account suggestions and unused capacity.
- **Tokens** opens from the top row, the **Tokens today** card or **T**. Compare today, the last seven days, month to date and the last 30 days. The panel shows exact counts from the collector and its provider and account breakdowns. Dev shows input, output, cache and reasoning details when account totals reconcile. These counters can overlap, so Dev uses reported totals directly. A dash means missing data.

![Token periods with exact provider and account counts](tokens.png)

- **Limits** shows every model group and time window separately, ordered by remaining percentage, with individual reset times. **Accounts** includes credits and usage by day and model.
- **Projects** and **Sessions** start with report data. Press `d` to cycle through the last 1, 7, 30 or 90 days in a sibling `ledger.db`, then back to the report. These read-only queries show the top 500 by tokens. Only turns with logged costs contribute to reported costs.
- **History** shows monthly totals and the latest 48 samples when a sibling `history.jsonl` exists. **Records**, **Alerts** and **Sources** use the corresponding report sections.

<details>
<summary>Existing scripts and offline demos</summary>

The standalone commands still work for scripts. Use `dev drawdown line` for the same readiness count as the header, `dev drawdown projects --days 7` for text or `dev drawdown --json` for the private report. The line format changed from a percentage to a count. Output can include account, project and cost information. Avoid putting it in shared logs.

Try the sample views with `dev questions --demo`, `dev drawdown --demo` and `dev stats --demo`.

</details>

Keep the collector active for fresh quotas, ingestion, provider authentication, account configuration and notifications. The native window reads its results. The independent desktop menu and web server remain separate.

## Verification

Run `cargo test --release --locked` followed by `cargo build --release --locked`. Run the Python scripts in `tests/` separately. They use synthetic data and disposable server sockets. The optional `node tests/owner.cjs` test needs Playwright and Chromium. Set `CHROME` for a custom browser executable. All page requests in this test are mocked.
