<div align="center">

<img src="assets/hero.png" alt="A person keeps typing in their editor while an agent works in a checklist and a browser window behind it." width="100%">

# claude-cua

**Let Claude Code use your desktop apps and your real Chrome, while you keep working.**

[![test](https://github.com/HabibPro1999/claude-cua/actions/workflows/test.yml/badge.svg)](https://github.com/HabibPro1999/claude-cua/actions/workflows/test.yml)
![Rust 1.101](https://img.shields.io/badge/rust-1.101-408572)
![Hyprland and macOS](https://img.shields.io/badge/desktop-Hyprland%20%7C%20macOS-408572)
[![MIT license](https://img.shields.io/badge/license-MIT-408572)](LICENSE)

[Quick start](#quick-start) · [What it can do](#what-it-can-do) · [Guide](docs/guide.md) · [Configuration](docs/configuration.md) · [Development](docs/development.md)

</div>

claude-cua is an MCP server with one main tool, `js`: a JavaScript session that stays open
and controls **Hyprland windows** (Omarchy Linux), **macOS apps** and your **signed-in Chrome
profiles**. It has the same design as the Codex app's `cua_repl`.

```js
var editor = await cua.getApp("plain");                                 // a running desktop app
var tab = await cua.createBrowserTab("chrome", "https://example.com");  // a tab in your Chrome
await tab.getByRole("link", { name: "More information" }).click();
await editor.typeText(await tab.title());                               // you keep the focus
await tab.getAXState();                                                 // look once, at the end
```

## Why it works this way

- **Many actions per call.** Claude clicks, types, submits and reads in one call, instead of
  one tool call per action.
- **Small observations.** After the first full state, Claude sees only the lines that changed.
- **You keep the focus.** Most work happens in background tabs and unfocused windows, also on a
  workspace you are not looking at.
- **Apps and browser together.** Copy from a web page into a desktop app in the same call.

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="assets/how-it-works-dark.svg">
  <img src="assets/how-it-works-light.svg" alt="Claude Code calls one persistent JavaScript REPL, which controls Hyprland apps, macOS apps and Chrome, and returns only the changed lines." width="100%">
</picture>

## Quick start

You need [Rust](https://rustup.rs) with a C compiler to build it, and the
[requirements](#requirements) of your desktop.

```sh
git clone https://github.com/HabibPro1999/claude-cua.git
cd claude-cua
cargo install --locked --path crates/cua   # puts claude-cua in ~/.cargo/bin

claude-cua doctor                          # checks the desktop and the Chrome connection
claude mcp add --scope user cua -- "$(command -v claude-cua)" mcp
claude-cua install-skill                   # writes the skill to ~/.claude/skills/cua
```

The result is one program. It needs neither Node.js nor this folder to run.

Start a new Claude Code session, then ask for something like *"open the release page in Chrome
and copy the version into my notes app"*. The tools are `mcp__cua__js` and `mcp__cua__js_reset`.
Run `cargo install` and `install-skill` again to update.

### Requirements

| For | You need |
|---|---|
| **Omarchy / Hyprland** | A logged-in Hyprland session with Lua dispatchers, plus `hyprctl`, `grim`, `wtype`, `wl-clipboard` and `xkbcli` (comes with Hyprland). Install missing tools with `omarchy pkg add grim wtype wl-clipboard` |
| **macOS 14+** | The Open Computer Use runtime: `npm i -g open-computer-use`, with Accessibility and Screen Recording permission |
| **Chrome tabs** | The Open Browser Use host and extension: `npm i -g open-browser-use && open-browser-use setup`, then approve the extension in each profile you want to use |

Desktop control works without Chrome. In that case `doctor` still reports the missing Chrome
connection, even when every desktop check passes.

## What it can do

| Surface | Highlights |
|---|---|
| **Hyprland apps** | Clicks, field values, typing and shortcuts on your keyboard layout, scrolling and screenshots, without taking the focus |
| **macOS apps** | Clicks, typing, menus, scrolling, drags and screenshots, with background-safe input |
| **Chrome tabs** | Playwright-style locators, stable element indices, frames and shadow DOM, network responses, popups, downloads, file upload, raw CDP |
| **Chrome profiles** | All connected profiles at once; calls go to the profile that owns the tab |
| **Sessions** | Agent tabs have their own group and close when the session ends. Tabs taken over from you stay open |

The [guide](docs/guide.md) explains each one.

## What to know first

- **It uses your real accounts.** The agent works in your signed-in Chrome. The skill tells Claude
  to ask before it sends, posts, deletes or buys something; that is an instruction, not a lock.
- **Secrets are masked.** Keys, tokens and passwords in connection strings are hidden in what
  observations print. [How it works](docs/guide.md#secrets).
- **Some actions need the focus on Hyprland.** Clicks at coordinates, drags and clipboard paste are
  refused until the agent focuses the window.
- **File upload needs a switch.** Turn on "Allow access to file URLs" for the Open Browser Use
  extension.

More in [Known limits](docs/guide.md#known-limits).

## Development

```sh
cargo test --workspace                                                    # no desktop needed
cargo test -p claude-cua --test program browser -- --ignored --nocapture  # in your Chrome
```

GitHub Actions runs the checks on Linux and macOS, and works in Calculator on a real Mac. See
[docs/development.md](docs/development.md) for the parts of the code, the desktop tests and the
evals.

## Credits

Mac apps are controlled through the runtime of
[open-codex-computer-use](https://github.com/iFurySt/open-codex-computer-use) (MIT), whose REPL
adapter was the model for the JavaScript session.
Chrome control goes through [open-browser-use](https://github.com/iFurySt/open-browser-use) (MIT).
See [THIRD_PARTY_NOTICES.md](THIRD_PARTY_NOTICES.md).

Released under the [MIT license](LICENSE). claude-cua is an independent project, not affiliated with Anthropic.
