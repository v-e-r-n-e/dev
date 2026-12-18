# Contributing to Dev

Start with [the offline tour](README.md#try-the-demo) and the [source map](docs/operations.md#source-map). You can build and test the picker without credentials, a provider account, a remote host or an existing Dev installation.

## Reproduce a problem

Include your operating system, Rust and tmux versions, terminal size and the smallest steps that show what happened. Say whether the affected terminal runs locally or on an SSH host. Use `dev --demo`, `dev --tour` or `dev agents --demo` for public examples.

Remove account names, hostnames, paths, questions and task text from reports. Keep real snapshots and pane captures private. For sensitive issues, follow the [reporting guidance](SECURITY.md#reporting-a-problem).

## Build and check

Install Rust 1.89 or later with Cargo, rustfmt and Clippy, a C compiler, Git, tmux 3.3 or later and Python 3.9 or later. Run the following from the checkout. To keep builds elsewhere, export an absolute `CARGO_TARGET_DIR` before starting.

```sh
cargo fmt --check
cargo clippy --locked --all-targets -- -D warnings
cargo test --locked --release
cargo build --locked --release
cargo test --locked --release --test hub -- --ignored
for test in tests/*.py; do python3 "$test" || exit 1; done
```

The terminal suite creates disposable tmux servers. The installation test uses a temporary home and a stand-in service manager. The hub test creates an isolated Git repository. Some tests require Unix sockets and loopback networking. The Mac notification fixture runs only on macOS with the Swift toolchain. For the optional owner page, run `node tests/owner.cjs` with Playwright and Chromium available. Set `CHROME` to a local Chromium executable if needed.

## Send a change

- Describe the behavior and how to test it. Include a regression test for a bug fix.
- Keep new fields backward compatible with older picker snapshots. Cover local and SSH-host behavior with synthetic data.
- For terminal changes, check narrow and wide layouts and both keyboard and mouse input. [Generate documentation images](docs/operations.md#reproduce-the-screenshots) only from offline fixtures.
- For [peer messaging](docs/messages.md), use `python3 tests/peers.py`. Preserve exact recipient checks, inactive-pane discovery and the separation between agent mail and owner decisions. Never simulate keystrokes to deliver peer messages.
- Keep build outputs, private profiles, logs and credentials out of your change. Review `git diff --check` and your staged paths before submitting.
