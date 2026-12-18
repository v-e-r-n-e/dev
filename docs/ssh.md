# Connect an SSH host

[Back to Dev](../README.md) · [Agent profiles](agents.md) · [Troubleshooting](operations.md#troubleshooting)

Use one picker for your computer and one Linux machine. The client draws the interface and filters sessions locally. The host owns its tmux sessions, agent CLIs, Git worktrees, and builds. You can use an SSH alias over a private network such as Tailscale. The client needs no inbound port.

## Prepare the Linux machine

Use an account you control with a running systemd user manager. Install OpenSSH, Git, Rust 1.89 or newer, Cargo, a C toolchain, and tmux 3.3+ at `/usr/bin/tmux`. Install and sign in to the CLIs you want on this machine. Shell alone is enough to test.

Build the same Dev revision on both machines. For a fresh host, start with a trusted empty folder and a private copy of the profiles. On an existing installation, keep your configuration and [follow the update notes](operations.md#updates-and-removal).

```sh
git clone https://github.com/v-e-r-n-e/dev.git
cd dev
mkdir -p ~/.config/dev
cp -n agents.toml ~/.config/dev/agents.toml
```

Fresh hosts start in `~/projects`. The installer creates that directory if needed. To start elsewhere, create the directory and put its absolute path on one line in `~/.config/dev/workspace` before installing.

**Review `~/.config/dev/agents.toml` before installing.** The [example](../agents.toml) starts every profile on demand. To keep a trusted CLI ready, set `warm = 1` for that profile. A warm process can run hooks, contact providers and use account resources. The installer preserves existing settings.

```sh
./install host
systemctl --user status dev-ready.timer
~/.local/libexec/dev-session picker
```

The installer sets up three user units, starts the timer, and attempts a first fill. It preserves existing workspace, profile, and tmux settings. Older installations using `~/wiki` without a workspace file keep that directory. Review the [installed files](operations.md#files-installed) for possible conflicts with existing units or a tmux server named `dev`.

The last command should print a JSON snapshot. Keep this output private. Session titles and paths can reveal project information.

## Connect from the client

[Install the client](../README.md#install) first. Replace `workbox` below with your SSH alias or `user@hostname`. Connect once using ordinary SSH and verify the host key independently. The second command checks that authentication works without a prompt.

```sh
ssh workbox 'hostname'
ssh -o BatchMode=yes workbox 'test -x ~/.local/libexec/dev-session && systemctl --user is-active dev-ready.timer'
dev --setup
```

Select **SSH host**, set **Destination**, then choose **Check & connect**. Enter only the destination. OpenSSH handles authentication. Dev saves the verified destination in `~/.config/dev/host`. Use `dev --local --setup` to configure the client machine as well.

## Verify your first session

1. Run `dev`. On **New session**, switch to the SSH host with **← →** if needed. Choose **Shell** with **Ctrl-A**, then press **Enter** to launch.
2. Check `hostname`, `pwd`, and `echo "$PORT"`. Run `sleep 300`.
3. Close the client tab. Reopen `dev`, select the task on the same host and press **Ctrl-C** to stop the timer.

If the session disappears at logout, [check the host’s user manager](operations.md#sessions-disappear-when-the-last-login-ends). When attached, the client attempts a loopback forward for the session’s preview port. [Test a preview](workflows.md#view-a-running-app).

## Daily use

- **Ctrl-L** changes the preferred host in the picker. Use `dev --setup` to change the saved preference.
- Give machines short labels by writing one name per file in `~/.config/dev/local-name` and `~/.config/dev/remote-name`. Labels affect display and search. Your SSH destination stays the same.
- Click a host in the picker footer to see its activity. [How to read host activity](operations.md#host-activity).
- Separate machines keep their own profiles, worktrees, and remembered agent. Dev does not synchronize repositories between machines.
