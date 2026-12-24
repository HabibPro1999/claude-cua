# Troubleshooting

Find the message or the symptom; each entry gives the cause and what to do. Errors from
claude-cua usually say what to do next, so read the whole message first.

## Setup

| Message or symptom | Cause | Do this |
|---|---|---|
| "Chrome is not connected" | Chrome is closed, or the Open Browser Use extension is off | Ask the user to open Chrome. Then `await cua.doctor()` |
| A profile is "not connected" | No window of that Chrome profile is open | Ask the user to open a window of that profile. Do not bring windows forward yourself |
| A profile is "turned off" | The extension is disabled in that profile | The user turns on Open Browser Use in chrome://extensions of that profile, once |
| App calls fail, `appNotFound` | App closed, wrong name or missing session | On Omarchy launch it first, then use the class from `cua.listApps()`. Check `cua.doctor()` |
| "File upload is blocked by Chrome" | The extension may not read local files | The user turns on "Allow access to file URLs" for Open Browser Use in chrome://extensions |

## Session and tabs

| Message or symptom | Cause | Do this |
|---|---|---|
| `tab is not defined`, `app is not defined` | The session was reset (`js_reset`, or code that never yielded) | `cua.listTabs()`, then `cua.getTab(id)`; `cua.getApp(name)`. Tabs and apps are still open |
| "is in use by another running session" | Another Claude session works in that tab | Use another tab, or ask the user, then `cua.getTab(id, { takeover: true })` |
| "No Chrome tab with id …" | The tab was closed, or its id changed after a handoff or a login redirect | `cua.listTabs()` and bind again by URL |
| A login page instead of the dashboard | The tab is in a Chrome profile without that login | Find the profile where the site is open in `cua.listTabs()`; open the tab there with `{ profile }` |
| The call was stopped at the timeout | A wait was longer than `timeout_ms` (default 60 s) | Pass `timeout_ms` above the wait, up to 600000. Bindings are kept; continue in the next call |
| "… is not a function" | A method name from another library | The error names the right method; `cua.help("browser")` prints the API |
| `[object Promise]` in output | A missing `await` (`tab.url()`, `tab.title()`, `locator.count()` are async) | Add `await` |

## Finding elements

| Message or symptom | Cause | Do this |
|---|---|---|
| "matched no elements" | Other name or role than you guessed, or hidden | `tab.find("part of the text")` shows the real role and name. A CSS selector that should match inside a frame: chain it from the frame element (`references/browser.md`, section 6) |
| "matched N elements" | The name is not unique, or hidden copies stay in the page | Scope it (`tab.getByRole("dialog").getByRole(…)`), add `{ exact: true }`, or `.first()` / `.last()` |
| "Unknown element index" | The index is from an older state or another tab | Observe again; use a locator inside a batch |
| "That element no longer exists" | The page re-rendered after your last state | Observe again, or use a locator |
| "The element has no visible box" | Hidden or zero-size element (a styled checkbox, a collapsed row) | Click its visible label or parent; expand the section first |
| The state is cut ("more lines not shown") | A big page | `tab.find`, `{ interactive: true }`, `{ viewport: true }`, or a locator's `getAXState()` |
| The text you see is not in the state | It is drawn in a canvas or an image, or it is in a frame the tree does not reach | `tab.getScreenshot({ target })`, then coordinates (`references/browser.md`, sections 6 and 12) |
| A value shows as "‹secret hidden …›" | Observations mask keys and tokens | Read it on purpose with `locator.inputValue()` into a variable; do not print it |
| A click opened a new tab and the state did not change | The new tab is not bound | `tab.waitForPopup(() => tab.click(…))` (`references/browser.md`, section 9) |

## Actions that do nothing

| Symptom | Cause | Do this |
|---|---|---|
| A click returned, nothing changed | The control reacts to hover or focus first, or the page ignored the event | Check the state diff. Then: `tab.hover(target)` and click; click the inner element; `tab.activate()` and click again |
| `fill` set the value but the form still says "required" | The page listens to key events only | `locator.click()`, `tab.pressKey(null, "ctrl+a")`, `tab.typeText(null, value, { perKey: true })` |
| `setValue` on a dropdown did not show the dependent fields | A custom dropdown over a hidden `<select>` | Click the visible control, then the option |
| A coordinate click missed | Coordinates from an old screenshot, or the page scrolled | Take a new screenshot (of the element, with `{ target }`) and click in it |
| A dialog (`confirm`) cancelled your action | Dialogs are dismissed by default | `tab.handleNextDialog({ accept: true })` before the action |
| No matching AT-SPI tree | App exposes no accessible controls or a different window | Check the title, then use screenshots with keys; coordinates need the focus. See `references/apps.md` |
| "Target window is not focused" | The call uses the pointer or the clipboard, which belong to the user | Use an index, `app.setValue` or keys instead. If nothing else works, `app.focusWindow(title)` and observe again |
| "The keyboard layout has no key for …" | A window without focus gets physical keys only | `app.setValue(index, text)` |
| "Nothing was pasted" | The focused element of the page takes no text | Pass the field as the target, or click into the editor first |
| Desktop commands fail | No Hyprland session was found, several are running, or a tool is missing | Run `cua.doctor()`. With several sessions, set `HYPRLAND_INSTANCE_SIGNATURE` for the MCP host |
| A menu command fails | Linux app menus vary by toolkit | Use `app.find()`, click the menu or use its keyboard shortcut |
| Clipboard has multiple formats | Paste cannot restore every type | Use `app.typeText()` for single-line text |
| macOS input or permissions fail | macOS has separate background input and permission settings | See the macOS section of `references/apps.md` |
| The state shows the wrong window of an app | The state is the front window | `app.windows()`, then `app.focusWindow(title)` |

## When you are stuck

1. Look instead of guessing: `tab.getScreenshot()` shows what the user would see
   (an overlay, a cookie banner, a modal in front of the page).
2. Print the notes again (`cua.notes(tab)`); an earlier session may have met the same wall.
3. Try the next rung of the ladder in `SKILL.md`: an API, the page's own JSON, a script.
4. Two different attempts failed: stop and tell the user what you tried and what you
   saw. A third guess costs more than a question.
5. When you got through, save the fact that would have saved you:
   `cua.addNote(tab, "…")`.
