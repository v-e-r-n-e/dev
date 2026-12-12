# A day with dev

[Home](../README.md) · [Profiles](agents.md) · [Operations](operations.md)

## First connection and detaching

Open `dev` and choose **Shell** under **Actions → Choose agent**. Press Enter on **New session**. Check that `hostname` and `pwd` refer to the host. Try a long-lived process such as `sleep 300`. Detach, reopen the session, then use Ctrl-C to stop your example process.

- With only remote tmux, the default detach sequence is **Ctrl-B**, then **D**.
- With local and remote tmux both using the default prefix, press **Ctrl-B** twice, then **D**. The first pair passes the prefix through.
- Closing the local terminal or losing SSH leaves the remote session running, subject to the host's login and power policy. Closing a session in dev explicitly ends the remote window and its processes. An agent can also terminate its own session by exiting.

**Session details** shows the full directory, attachment state, task ID and preview port. The main view shows the final directory component. The project column hides at smaller widths. Session identity stays tied to tmux IDs even as the title changes.

## Find a task

![Searching for orb shows the two sessions in the Orbit project](switch.png)

Type `orb` in the demo to find two fictional tasks. Type `pi` to see matching sessions and a launcher for Pi. You can combine words from the title, program, folder, status and ID. Filtering happens on the client.

Use **Ctrl-K** while attached through local tmux. Selecting a connection already open in that local tmux session focuses its window when the saved target and port match. Otherwise dev opens a local window and attaches over SSH. This keeps other local tmux sessions independent. Use Esc to dismiss the switcher. Inside the regular picker, Esc first clears the filter or exits a subview.

To use the optional rail, choose **Show side tabs** in Actions, or use Ctrl-T. The local tmux session needs room for a 29-column split. To use a mouse in local tmux, enable `set -g mouse on` in the local tmux configuration. The host tmux configuration is separate.

## Find work that needs you

![Two attention rows, one approval and one review](inbox.png)

Open **Inbox** to filter the list. Open a session to respond directly in its CLI. Approval stays an explicit interaction with the agent. The picker never sends an approval key.

The host looks at the title and current terminal text. A detected working session that becomes idle while detached can be marked for review. The next observation while attached clears that review state. Output that resembles a prompt can be misclassified, and a short task can finish between samples. Use the full session as the authority.

From a running agent pane on the host, a tool with access to the tmux socket can set a better title.

```sh
~/.local/libexec/dev-session title 'Review cache eviction strategy'
```

Avoid sensitive data in titles. A shell pane is named after its current directory.

## Compare two approaches

![Choosing two agents for the same task](parallel.png)

1. Use a trusted Git repository with at least one commit. Commit the baseline that both agents should see.
2. Choose **Run in parallel**. Use Enter to toggle two to six agents, then select **Continue**.
3. Enter the absolute host repository root or a path beginning with `~/`. Give the agents a concrete shared task, such as “Add a regression test for empty search results and explain what it covers.”
4. Review the destination and task. Confirm once. Each CLI starts with that task as an initial argument. Open individual sessions to complete trust or login prompts.
5. Select a resulting session and choose **Compare changes**. The report shows recent commits, a diffstat from the pinned base and untracked paths. Inspect the actual diff before adopting changes.

Branches are named `dev/<group>/<agent>`. Worktrees live under `~/.local/state/dev/worktrees/<group>/<agent>`. The group identifies one parallel launch. Each agent starts from the same commit, even if another client changes HEAD during launch. Uncommitted edits, ignored files and per-checkout dependencies do not come along. Agents still share a user account and Git object database.

A failed launch may leave a branch or worktree. Closing the terminal preserves that work. Use the following commands from the original repo to inspect it.

```sh
git worktree list
git branch --list 'dev/*'
git -C /path/to/worktree status --short
git -C /path/to/worktree diff HEAD
```

Commit the work you intend to keep, then merge or cherry-pick it according to your normal process. When finished and the corresponding sessions have stopped, `git worktree remove /path/to/worktree` removes a clean checkout. The branch remains. Avoid forced removal when there may be uncommitted work.

## Hand off without sending a transcript

Highlight the source, choose **Hand off to**, select a destination and verify the actual host project folder. Some agents change their internal working directory independently of their terminal process.

The host builds a short summary from the task, status, directory, Git branch, commit and up to ten changed paths. Add the remaining work and review the message. Cancel if a filename, title or path is sensitive. The final decision defaults to Cancel.

The receiving CLI starts in that same directory. The source stays alive. Pause it before both agents edit the same files. For independent writes, use separate worktrees instead. The receiving CLI may inspect the project according to its own access policy.

## View a running app

Each session has a host-side `PORT` between 12000 and 31999. From an attached Shell in a folder of public test files, try the following.

```sh
python3 -m http.server "$PORT" --bind 127.0.0.1
```

Visit the loopback URL from **Session details** on the client. The SSH forward exists while the client is connected. A busy local port causes dev to skip a second forward. Verify the listener before relying on the URL. Only serve directories you intend to expose to that local user.

## Paste a screenshot

In a connected local tmux pane, copy an image and press **Ctrl-V**. macOS reads PNG or TIFF through AppKit. Linux needs `wl-paste` on Wayland or `xclip` on X11 and PNG clipboard data. The limit is 32 MiB after conversion.

For an image-enabled CLI, the host inserts a private file path using bracketed paste. It does not send Enter. Some CLIs show an image preview and others treat the path as text. Review before submitting. For ordinary text, use the terminal's standard paste command. See [privacy](../SECURITY.md) for retention.
