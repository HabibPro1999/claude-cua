# Development

The Rust version and its tools are in `rust-toolchain.toml`; `rustup` installs them by itself.

## The parts

| Crate | What it does |
|---|---|
| `crates/cua` | The program: the MCP server, the `cua` API, notes, the call log, the commands |
| `crates/repl` | The JavaScript session (QuickJS): bindings that stay, and calls that can be stopped |
| `crates/chrome` | The tabs of every Chrome profile, through the Open Browser Use extension |
| `crates/desktop` | Hyprland windows: AT-SPI, keys, pointer, clipboard, screenshots |
| `crates/mac` | Mac apps: the Open Computer Use runtime and System Events |
| `crates/observe` | What the others share: diffs of states, and the masking of secrets |
| `crates/testsite` | The web pages of the browser tests and the evals |
| `crates/evals` | Small tasks for a real Claude Code, see [Evals](configuration.md#evals) |

The API that the model sees is JavaScript in `crates/cua/src/api`, and its documentation is in
`crates/cua/src/docs`.

## Checks

```sh
cargo fmt --check
cargo clippy --workspace --all-targets -- --deny warnings
cargo test --workspace
```

They need no desktop, and GitHub Actions runs them on Linux and macOS.

## Tests on the desktop

These work in real apps, so they only run when you ask for them. Those that say nothing about
the focus leave it to you:

```sh
# In background tabs of your Chrome: each file in crates/cua/tests/program/steps is one js call
cargo test -p claude-cua --test program browser -- --ignored --nocapture
# In a Zenity dialog on a hidden workspace, from the MCP call to the app
cargo test -p claude-cua --test program live -- --ignored
cargo test -p cua-desktop --test background -- --ignored
# In a Chrome window of its own, on a hidden workspace
cargo test -p cua-desktop --test chromium -- --ignored
# With the focus, the pointer and the clipboard
cargo test -p cua-desktop --test focus -- --ignored --test-threads=1
# In Calculator, on macOS
cargo test -p claude-cua --test program live_mac -- --ignored
```

To keep the focus during the `focus` tests, start a second `Hyprland` in a window, give it a
monitor with `hyprctl output create headless`, and pass its `HYPRLAND_INSTANCE_SIGNATURE` and
`WAYLAND_DISPLAY`.
