# Desktop apps

Use `cua.help("apps")` for the current platform's API. Use the Chrome tab API for
web content, including installed web apps when their tabs appear in `cua.listTabs()`.

## Omarchy (Hyprland on Wayland)

1. Run `await cua.listApps()` and bind the exact window class, for example
   `var app = await cua.getApp("plain")`. If needed, launch the app first with its CLI
   or an Omarchy launcher such as `omarchy launch files`, then list apps again.
2. **Work in the background.** Reading, `app.click(index)`, `app.setValue(index, value)`,
   `app.scroll(index, "down", 2)`, `app.typeText`, `app.pressKey` and
   `app.getScreenshot()` act on the bound window where it is, also on a workspace that is
   not shown. The user keeps working in another window, so do not call
   `app.focusWindow()` for these.
3. In a big window use `await app.getAXState({ interactive: true })` (only the controls)
   or `await app.find("Save")`, then act on the index.
4. Use `await app.pressKey("ctrl+s")` or click a visible menu and observe again.
   Many Linux apps have an in-window menu. Avoid `app.menu()` and `app.menuItems()`
   on Linux. Super shortcuts can trigger desktop actions. In Chromium and Electron apps
   `app.performSecondaryAction(index, "showContextMenu")` is a right click.
5. Only the pointer and the clipboard need the focus: `app.click([x, y])`, right and double
   clicks, `app.drag`, `app.paste`, and a control that has no accessibility action (the
   error says so). Try the keyboard first (`Tab`, arrows, `space`, `Return`). Otherwise
   `await app.focusWindow("unique title fragment")`, which takes the user's focus and may
   switch workspaces, and read the state again. Coordinates are pixels of a fresh
   `app.getScreenshot()`.
6. The state is that of the app's most recently focused window; the others are listed under
   it. A dialog that an action opens is such a window: `app.focusWindow(title)` binds it.
   Keep system prompts and login steps for the user.

### Text and keys

- `app.setValue(index, text)` replaces the content of a field and takes any character. It
  is the first choice for a field that has an index.
- `await app.typeText("text")` goes to the control the app itself has focused. To replace
  text, use `await app.pressKey(["ctrl+a", "BackSpace"])` first. Both methods accept a
  target as the first argument to click before typing. In the background, a character that
  the user's keyboard layout has no key for is refused; use `app.setValue`.
- In native apps newlines and Tab can send or move focus. For multiline content use
  `app.setValue`, or `await app.paste(text)` when the window has the focus. Paste uses
  Ctrl+V, or Ctrl+Shift+V for windows tagged as terminals. Pasting commands in a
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
`app.getAXState({ windowPlacement: "agent_display" })` and then `"restore"`, when the
user has set `OPEN_COMPUTER_USE_VIRTUAL_DISPLAY_ENABLED=true` for the MCP server.
Run `cua.doctor()` to check Accessibility and Screen Recording permissions.
