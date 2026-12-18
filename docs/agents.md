# Agent profiles and warm pools

[Home](../README.md) · [Agent messages](messages.md) · [Workflows](workflows.md) · [Operations](operations.md)

![Choose an agent and see available warm terminals](agents.png)

## From installed CLI to first session

1. Install the CLI on the machine where the agent runs. Local mode uses the current PATH and stores its profiles in `~/.config/dev/local/agents.toml`. For SSH, install the CLI on the **host**. Make sure the host account can run it from a noninteractive SSH command. Use an absolute executable path if a shell version manager normally adds it to your path.
2. Authenticate with the CLI's normal flow. Use the host account that will run the agents. Keys and login state stay outside dev.
3. In the picker, open **Actions → Choose agent → Add agent**. Enter a name and a trusted executable with any literal flags. Choose the number of unused terminals. Select interactive-only unless the CLI accepts a task after `--`.
4. Review the command, confirm, and launch it. The picker remembers your last successful choice.
5. For custom prompt flags or readiness detection, edit `~/.config/dev/agents.toml` on the host. The helper rereads it on each request. Existing processes keep their original arguments.

### Profile example

Add a block to the existing file. This example assumes you already have a command named `example-agent`.

```toml
[agents.example]
name = "Example"
command = ["example-agent", "--interactive"]
color = "98C7E1"
warm = 1
ready = ["ask a question"]
prompt = ["--prompt"]
images = false
```

| Field | Meaning |
| --- | --- |
| Table key | Unique lowercase ASCII ID, digits and underscores allowed, maximum 24 characters |
| `name` | Display label, up to 18 characters |
| `command` | Nonempty array of literal arguments. The executable can use a leading `~/`. Shell expressions in arguments are not expanded. |
| `color` | Six hex digits for the profile accent in selection menus |
| `warm` | Unused interactive sessions to maintain, 0–4 per agent, 20 total across up to 24 profiles |
| `ready` | Case-insensitive substrings checked on the visible start screen. Any match counts. Without markers, nonempty output after two seconds counts. |
| `prompt` | Arguments inserted before one literal task argument. Omit to disable parallel launches and handoffs. An empty array enables positional task input. |
| `images` | Allow the paste bridge to insert a PNG path. Enabled unless explicitly false. The CLI decides how to interpret it. |

See [the supplied file](../agents.toml) for Codex, Claude Code, Antigravity, OpenCode, Pi and Shell. Installing dev does not install or subscribe to any of those products. If a CLI changes its flags or startup text, check its local help, update the adapter and verify a fresh session. Custom commands can run with your account's permissions. Keep API keys out of TOML and argv.

## How a warm session works

A warm session is an unused tmux session running the actual interactive CLI in the configured workspace. A timer checks the supply every 15 seconds. It starts at most one additional instance per profile on a pass, skips missing executables and backs off after startup. It never submits a task to keep an agent awake. A CLI can still run its own hooks, network checks and extensions.

The host takes an exclusive file lock before assigning a session. It prefers a ready spare, otherwise lets you finish startup in a waiting one, and starts directly if the pool is empty. It renames the claimed session and queues a refill. Sessions seen attached or previously attached are kept out of the pool. A task requiring a specific worktree or handoff folder starts a new CLI in that directory.

| Indicator | What to do |
| --- | --- |
| Ready | The start screen matches a configured prompt. Open it. This does not verify provider balance or model access. |
| Warming | The process is starting. You can still open it. |
| Setup / Sign in | Open that profile and review the CLI's own prompt. One blocked spare can pause further warm launches for that profile. |
| Check setup | No marker was detected within 25 seconds. Inspect the session and the `ready` list. |
| Start | No unused session is available. Enter launches directly. |
| Missing | Install the command or correct its path. |

## Memory controls

The optional `[pool]` table belongs at the top level of the file.

```toml
[pool]
memory_mib = 4096
reserve_mib = 4096
```

The host reads Linux `MemAvailable` and estimates the resident memory of unused process trees. Each spare counts for at least 256 MiB. Each proposed launch reserves 384 MiB on that pass. The second setting leaves memory available for the rest of the host. This is a **startup budget**, not an enforced memory ceiling. Active terminals, builds, and manual launches can exceed it. Lowering a target stops replenishment above the new level. It does not terminate processes.

To run only on demand, set every `warm` value to zero before installing. Keep the timer enabled for title maintenance and attachment expiry.
