# claude-cua

Claude Code can drive **Omarchy Linux (Hyprland)**, **macOS apps**, and **your
signed-in Chrome profiles** through one persistent JavaScript REPL.
It has the same design as the Codex app's `cua_repl`: one `js` tool, one `cua` API,
and many actions per call.

```js
var editor = await cua.getApp("plain");                                // running on Omarchy
var tab = await cua.createBrowserTab("chrome", "https://example.com");  // a Chrome tab
await tab.getByRole("link", { name: "More information" }).click();
await editor.typeText(await tab.title());                              // works while you use another window
await tab.getAXState();                                                  // observe at the end
```

## Why one code-mode tool

- **Fewer round trips.** Claude batches predictable steps (click, type, submit, read)
  into one call, instead of one tool call per action.
- **Smaller observations.** After the first full state, observations show only the
  lines that changed. Element indices of unchanged lines stay valid.
- **Apps and browser together.** Copy from a web page into an app in one call.

## Requirements

Use Node.js 22 or later and run `npm ci` in this checkout.

- **Omarchy** requires a logged-in Hyprland session with Lua dispatchers,
  `hyprctl`, `grim`, `wtype`, and `wl-clipboard`. Install missing tools with
  `omarchy pkg add grim wtype wl-clipboard`. The bundled Linux runtime uses
  AT-SPI and the session D-Bus for accessible controls. Typing into a window without
  focus uses `xkbcli`, which comes with Hyprland (`libxkbcommon`).
- **macOS 14 or later** requires Accessibility and Screen Recording permission
  for Open Computer Use.
- **Chrome tabs** require the Open Browser Use native host and extension.
  Run `npm i -g open-browser-use && open-browser-use setup` and approve the
  extension in the desired Chrome profile. Desktop control works independently.

Run these checks from a terminal in the graphical session. The full doctor
reports a missing Chrome connection even when all desktop checks pass.

```sh
node bin/claude-cua.mjs doctor
node bin/claude-cua.mjs js 'await cua.listApps()'
```

## Install in Claude Code

Register the server from the checkout in your desktop session.

```sh
claude mcp add --scope user cua -- "$(command -v node)" "$PWD/bin/claude-cua.mjs" mcp
node bin/claude-cua.mjs install-skill     # copies skill/cua to ~/.claude/skills/cua
```

Run `install-skill` again after you change the skill. The tools are `mcp__cua__js`
and `mcp__cua__js_reset`. Start a new Claude Code session after installation.

## What you get

| Surface | Highlights |
|---|---|
| Omarchy apps | Work in a window while you use another one, also on a hidden workspace: accessibility tree, clicks, field values, typing and shortcuts on your keyboard layout, scrolling, screenshots. With the focus also pointer input and clipboard paste |
| macOS apps | Accessibility tree with element indices, click/type/keys/scroll/drag/set value, secondary actions, screenshots, background-safe input (`sky_click`, `sky_key`), invisible agent display for covered windows, paste with pasteboard restore |
| Chrome tabs | Accessibility tree with **stable** indices, Playwright-style locators (`getByRole`, `getByText`, `getByLabel`, …), typing, key chords (incl. macOS editing commands), paste (text/HTML), `setValue`, `selectText`, scroll, drag, screenshots with click-accurate coordinates, navigation, console logs, non-blocking dialogs, file upload, downloads, raw CDP |
| Chrome profiles | Every profile with the extension turned on is connected at the same time, also when its windows are minimized or behind other windows; tabs are listed with their profile and calls go to the profile that owns the tab |
| Session | Agent tabs in their own tab group; tabs close when the session ends unless marked `deliverable` or `handoff`; tabs taken over from you stay open and leave the agent group |

### Background tabs

Agent tabs open in the background so you can keep working. claude-cua turns on focus
emulation for the tab, so the page sees itself as visible and focused, and real mouse
and keyboard events reach it there, also when the Chrome window is minimized.
`tab.activate()` brings a tab to the front for the rare page that still ignores input.
(If Chrome ever reports the tab as hidden, pointer actions fall back to DOM events.)

### Frames and shadow DOM

Frames are part of a tab's tree. Elements inside an `<iframe>` have indices and work
with locators, clicks, typing, `find`, and the read methods:

- Frames of the same site are read through their frame id and hang under their
  `<iframe>` element in the tree.
- Frames of another site run in another process. claude-cua attaches to them through
  the tab's debugger session (`Target.setAutoAttach`), reads their trees, and maps
  their coordinates into the page. Their elements work like any other.
- Locators reach into open shadow roots (role, text, label, placeholder, CSS).
- Not reached: a frame nested inside a frame of another site, a hidden frame, a closed
  shadow root from CSS. A screenshot of the frame and coordinates cover those.

### Network, popups, files

- `tab.requests()` lists the page's last requests and `tab.responseBody(id)` returns a
  body (parsed when it is JSON). `tab.waitForResponse(url, action)` waits for the
  response an action causes and returns it.
- `tab.waitForPopup(action)` binds the tab that a click opens.
- `tab.waitForDownload(action)` returns the path of the saved file.
- `getScreenshot({ path })` saves a screenshot; `cua.readClipboard()` and
  `cua.writeClipboard(text)` use the system clipboard.

### Omarchy windows, in the background

Use `await cua.listApps()` to get the running window classes. Launch a missing app
separately, for example with `omarchy launch files`.

```js
var app = await cua.getApp("folio");
await app.setValue((await app.find("text Search"))[0].index, "invoice");
await app.pressKey("Return");
await app.getAXState();
```

The agent works in the window where it is, and you keep the focus, the pointer and your
workspace. This works for a covered window and for one on a workspace you are not looking
at:

- `app.click(index)`, `app.setValue`, `app.scroll` and `app.performSecondaryAction` act on
  the element through AT-SPI.
- `app.typeText` and `app.pressKey` send keys to that window alone, on the first layout of
  your keyboard. A character that the layout has no key for is refused before anything is
  typed; `app.setValue` takes any text.
- `app.getScreenshot()` captures the window alone, without its open menus.
- A hidden window normally stops drawing. claude-cua asks Hyprland to keep drawing the
  windows it works in (`render_unfocused`), until they close.
- When an action opens a dialog, the dialog goes to the workspace of its window and the
  focus goes back to where you were. That takes about a tenth of a second.

Two things need the focus, because they are yours: the pointer (`app.click([x, y])`, right
and double clicks, `app.drag`, and controls without an accessibility action, such as a
GTK 4 check box) and the clipboard (`app.paste`). Those calls are refused until the agent
calls `app.focusWindow(title)`, which can switch workspaces. Paste restores a single prior
clipboard format and refuses complex selections. Clipboard history may retain the content.

The state follows the most recently focused window of the app and lists the titles of the
others. It leaves out what the model does not need (frames, unnamed containers, actions
that every element has) and stops at 32,000 characters.
`app.getAXState({ interactive: true })` shows only the controls, and `app.find(text)`
searches the whole window. If a window has no matching AT-SPI tree, use screenshots with
keys, or with coordinates after focusing it.

The MCP host does not have to be started from the desktop session: claude-cua finds the
running Hyprland session of the user. It does not guess when several are running.

### Mac apps: menus and windows

The native runtime shows the front window of an app and the titles of its menu bar.
Through System Events, claude-cua adds what is missing: `app.menu("View", "Scientific")`
runs a menu command (also in submenus), `app.menuItems("View")` lists a menu,
`app.windows()` lists the windows, and `app.focusWindow(title)` chooses which window
the state shows. `app.waitForText(text)` waits for a state. macOS asks once to allow
the terminal to control the computer.

### Secrets

Keys, tokens, private keys and passwords in connection strings are masked in what
observations print and return (`‹secret hidden: 40 characters›`), because that text is
stored in the conversation. Code reads a value on purpose with `locator.inputValue()`
or `tab.evaluate()`. `{ secrets: true }` on an observation turns the masking off.

### Several Chrome profiles

Each Chrome profile with the Open Browser Use extension turned on starts its own
native host and socket in `/tmp/open-browser-use/`. claude-cua connects to all of them:

- `cua.listTabs()` lists the tabs of every connected profile, with the profile name.
- `cua.getTab({ url })` finds a tab in any profile, so the agent can use a logged-in
  site (for example WhatsApp Web) without you bringing its window to the front.
- `cua.createBrowserTab("chrome", url, { profile: "Profile 3" })` opens a tab in a
  named profile. Without `profile`, the tab opens in the profile where that site is
  already open, else in the newest connected profile.
- `cua.listBrowsers()` and `claude-cua doctor` show every profile that has the
  extension, and why a profile is not connected.

Two profiles can show the same name (Chrome shows the account's given name for a
profile that still has its default name). Use the directory ("Default", "Profile 3")
or the account email to choose one.

Chrome can keep the extension turned off in a profile until you approve it there
(`claude-cua doctor` shows this as "turned off"). Turn it on once in each profile you
want the agent to use: open `chrome://extensions` in that profile and switch on
Open Browser Use.

### Dialogs

`alert`, `confirm`, and `prompt` never block the page. They are dismissed by default
(like Playwright) and reported in the next state header. Call
`tab.handleNextDialog({ accept: true })` before an action to accept its dialog.

These answers are for the agent only. They hold while it works in the tab, until 30 seconds
after its last call and never longer than the session. After that the browser's own
dialogs are back, so a "Delete" button you click yourself in that tab asks you again.

### Reading, narrowing, and waiting

- `tab.getText()`, `tab.getMarkdown()` and `tab.getTable()` read a page or one element
  without `evaluate`. Long text comes in slices (`{ offset, maxChars }`).
- `tab.find(text | RegExp, { role })` searches the whole page's tree and prints only the
  matching elements with their indices. `app.find(text)` does the same for a desktop app.
- `tab.getAXState({ viewport: true })` shows what is on screen, `{ interactive: true }`
  only the controls (including clickable elements without a role), and
  `locator.getAXState()` one subtree. A full state stops at 32,000 characters and says
  how to narrow it. `tab.getScreenshot({ target })` captures one element.
- After an action, an observation waits for navigation, for the requests the page
  started (data, scripts, styles of the main frame), and for a quiet DOM. An action that
  follows another one waits only as long as the page is loading something: locators look
  for their element until it is there.
- `tab.waitForText`, `tab.waitForFunction`, `tab.waitForNetworkIdle`, `locator.waitFor`
  and `cua.waitFor(fn)` replace sleeping. They end at once when the call is stopped.
- The accessibility tree is read once and reused until the page changes or an action
  runs, so several role locators in a row cost one read.

### Notes per site and app

The first time a session shows a site or an app, claude-cua prints the notes it has for
it: routes that go straight to a page, where a value is, how long a job takes and what
marks its end, and controls that need special handling. The agent starts from what an
earlier session learned.

- Built-in notes are in [`notes/sites`](notes/sites) (Render, Resend, Gmail, Zoho,
  OVHcloud). They were written from past sessions and hold facts about the UI only.
- `cua.addNote(tab | app | "host", "one fact")` saves a fact for later sessions, in
  `~/.config/claude-cua/notes/sites/<host>.md` or `…/apps/<name>.md`. A note is one line
  of at most 400 characters, and text that looks like a key or an id is refused.
- `cua.notes(tab)` prints a site's notes again; `claude-cua notes` lists every file.
- A note file is Markdown with a small header (`name`, and `hosts` or `apps`). A host
  also covers its subdomains. Edit or delete a file to correct it.
- Notes are printed as hints from earlier sessions, with the reminder that they give no
  permission for actions. They are text that every later session reads, so review them
  from time to time.

### The skill

[`skill/cua`](skill/cua) is a router, not a copy of the API (the server prints the API
itself). `SKILL.md` holds the decision ladder (API or CLI, fetch, script, browser, app,
coordinates), the work loop, and the rules. Four references are read on demand:
`alternatives.md` (scripts and APIs that beat the UI), `browser.md` (frames, custom
controls, files, popups, login handoff, waiting), `apps.md` (Omarchy and macOS windows and input),
and `troubleshooting.md` (messages and symptoms with their fixes).

### Timeouts, interrupts, and tab ownership

- A `js` call that reaches its timeout, or that you interrupt, is stopped at its next
  `cua` step and keeps its bindings. Only code that never yields (a busy loop) makes
  claude-cua replace the REPL worker, which drops the bindings.
- A top-level name can be declared again in a later call (`const tab = …` twice works).
- A tab held by a session whose server is gone is taken by the next session that binds
  it.
- A session that holds tabs leaves a small record in `~/.config/claude-cua/sessions`.
  When its server is killed before it can clean up (a crash, a headless run that
  ends), the next session that takes a tab closes the tabs the dead session opened,
  keeps the ones it marked `deliverable` or `handoff`, and gives back the tabs it had
  taken over from you. A tab held by a running session is
  refused; `cua.getTab(id, { takeover: true })` takes it.
- `tab.typeText` never sends a chat message: a newline in a text area or rich-text
  editor is shift+Return. In a single-line field it is Return.
- A wrong method name (for example `tab.screenshot()`) fails with the right name.

## Settings

| Variable | Effect |
|---|---|
| `CLAUDE_CUA_VISUAL_CURSOR=1` | Show the gliding cursor for app clicks (adds about 1.6 s per click) |
| `CLAUDE_CUA_DEBUG=1` | Log every backend call with its duration to stderr |
| `CLAUDE_CUA_OBU_SOCKET` | Use only this Open Browser Use socket (one profile) |
| `CLAUDE_CUA_OBU_SOCKET_DIR` | Look for host sockets in this directory instead of `/tmp/open-browser-use` |
| `CLAUDE_CUA_NATIVE_COMMAND` | Use a different native runtime binary |
| `CLAUDE_CUA_NOTES_DIR` | Keep learned notes in this directory instead of `~/.config/claude-cua/notes` |
| `CLAUDE_CUA_NOTES=0` | Do not print or save notes |
| `CLAUDE_CUA_STATE_DIR` | Keep the session records in this directory instead of `~/.config/claude-cua/sessions` |
| `CLAUDE_CUA_LOG=0` | Do not write the call log |
| `CLAUDE_CUA_LOG_DIR` | Keep the call log in this directory instead of `~/.config/claude-cua/log` |
| `CLAUDE_CUA_LOG_CODE=1` | Also log the code of each call (the evals use this) |

## Known limits

- File upload needs "Allow access to file URLs" for the Open Browser Use extension
  (chrome://extensions → Details). Without it, `setInputFiles` explains this.
- A frame nested inside a frame of another site is not in the tree, and CSS locators do
  not reach into closed shadow roots.
- `selectText` is not available for native apps (use keys instead).
- The macOS runtime has no punctuation keys. `app.pressKey(",")` types the character;
  a chord such as `cmd+,` is refused with that explanation.
- For macOS apps, the state is the app's front window; `app.focusWindow(title)` chooses
  it. Menu and window methods need the user's one-time approval for System Events.
  For Chrome, use the extension in each profile instead of the app path.

## Measuring

Every `js` call leaves one line in `~/.config/claude-cua/log/calls.jsonl`: duration,
characters printed, images, the first line of an error, and counts of sleeps,
`evaluate` calls, coordinate clicks and waits, plus the hosts and apps it showed. It
holds no code and no page content. `claude-cua stats --days 7` prints a summary: time
per call, output per call, error rate, the share of time spent sleeping, and the most
frequent errors.

`node evals/run.mjs` runs a real headless Claude Code (`claude -p`) on small tasks
against the local test pages and, on macOS, Calculator, with this checkout's server. Each task is
graded from the answer and measured from the call log (js calls against a budget,
seconds, characters printed, errors). Results go to `evals/results/`. It spends model
tokens. `evals/routing-check.md` is a plan-only check of the skill's guidance.

## Development

```sh
npm test            # unit tests
npm run e2e         # end-to-end through MCP: a local site in Chrome, plus Calculator on macOS
                    # (-- --only name,name  --no-apps  --show to print each step's output)
npm run e2e:background  # works in a Zenity dialog on a hidden workspace; you keep the focus
npm run e2e:omarchy   # takes focus in a temporary Zenity dialog, no Chrome needed
npm run e2e:takeover  # tab ownership between sessions, against the real extension
npm run e2e:shutdown  # session-end cleanup, against the real extension
npm run evals         # real model on the test pages (spends tokens; -- --only id --show)
```

GitHub Actions runs the unit tests on Linux and macOS. The other tests need a desktop.
To run `e2e:omarchy` without losing the focus, start a second `Hyprland` in a window, give it
a monitor with `hyprctl output create headless`, and pass its `HYPRLAND_INSTANCE_SIGNATURE`
and `WAYLAND_DISPLAY`.

The end-to-end test runs with Chrome in the background, which is the normal
condition for an agent.

## Credits

The Linux and macOS runtimes and parts of the REPL adapter come from
[open-codex-computer-use](https://github.com/iFurySt/open-codex-computer-use) (MIT).
Chrome control goes through [open-browser-use](https://github.com/iFurySt/open-browser-use) (MIT).
See [THIRD_PARTY_NOTICES.md](THIRD_PARTY_NOTICES.md).
