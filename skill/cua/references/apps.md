# Desktop apps

Use `cua.help("apps")` for the current platform's API. Use the Chrome tab API for
web content, including installed web apps when their tabs appear in `cua.listTabs()`.

## Omarchy (Hyprland on Wayland)

1. Run `await cua.listApps()` and bind the exact window class, for example
   `var app = await cua.getApp("plain")`. This reads a running window without taking
   focus. If needed, launch the app first with its CLI or an Omarchy launcher such
   as `omarchy launch files`, then list apps again.
2. Check the window title and focus in the state. For multiple windows use
   `await app.windows()`. When the task needs input or a screenshot, bring the
   intended window forward with `await app.focusWindow("unique title fragment")`
   and read `await app.getAXState()` again. This may switch workspaces.
3. Prefer AT-SPI element indices when available. For example, use
   `await app.find("Save")` to find a button, then `await app.click(12)` with
   its actual index. Use `app.setValue(index, value)` on editable fields.
   `app.scroll(index, "down", 2)` and `app.performSecondaryAction(index, name)`
   depend on the control's accessibility support.
4. Use `await app.pressKey("ctrl+s")` or click a visible menu and observe again.
   Many Linux apps have an in-window menu. Avoid `app.menu()` and `app.menuItems()`
   on Linux. Super shortcuts can trigger desktop actions.
5. If the state has only window details, or an element ignores an action, use
   `await app.getScreenshot()` and `await app.click([x, y])`. This captures the
   visible window rectangle, including overlapping panels. Coordinates use the
   returned PNG's pixels, relative to the window. Take a fresh shot after it
   moves or resizes. Use coordinates for right clicks, double clicks and
   `app.drag([x1, y1], [x2, y2])`. These move the user's pointer.
6. If focus changes, check the window again before continuing. Keep system
   prompts and login steps for the user.

### Text and keys

- Type into the focused field with `await app.typeText("text")`. To replace
  text, use `await app.pressKey(["ctrl+a", "BackSpace"])` first. Both methods
  accept a target as the first argument to click before typing.
- In native apps newlines and Tab can send or move focus. Use
  `await app.paste(text)` for multiline content when safe. Paste uses Ctrl+V,
  or Ctrl+Shift+V for windows tagged as terminals. Pasting commands in a
  terminal can run them.
- Paste temporarily uses the Wayland clipboard. Plain text and Markdown paste
  as text. HTML requires a target accepting HTML. Complex clipboard selections
  can prevent a paste. Use `app.typeText` for single-line text in that case.
  Clipboard managers may retain pasted content. Avoid using them for secrets.
- `cua.writeClipboard(text)` explicitly **replaces** the clipboard. Use it only
  when the user wants that.

### Verification

`await app.getAXState()` prints changes since the previous observation.
`await app.waitForText(/Saved/, { timeoutMs: 15000 })` waits for a matching
element. Use `{ gone: true }` to wait for it to disappear. For windows without
an accessibility tree, verify visually instead. Run `await cua.doctor()` to
diagnose missing desktop tools or session connectivity.

## macOS only

`cua.getApp("Notes")` accepts a name, bundle ID or path and can launch the app.
Use Cmd shortcuts. System Events provides `app.windows()`, `app.focusWindow(title)`,
`app.menuItems("File")` and `app.menu("File", "Save")`. Use menus for punctuation
chords. For background Chromium input use `clickMethod: "sky_click"` or
`keyMethod: "sky_key"`. A covered window can use
`app.getAXState({ windowPlacement: "agent_display" })` and then `"restore"`.
Run `cua.doctor()` to check Accessibility and Screen Recording permissions.
