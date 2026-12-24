## App (Omarchy / Hyprland)

- Bind a running app by its id from cua.listApps(). Launch it separately if needed.
- Work in the background: every method without (focus) acts on the bound window where it is, also on a workspace that is not shown, and the user keeps the focus. A (focus) method needs app.focusWindow(title) first, which interrupts the user: use it only when nothing else works.
- app.windows() → titles. app.focusWindow(title) accepts a unique substring and takes focus. Re-read state after switching.
- app.getAXState({ emit?, disableDiffing?, interactive?, secrets?, maxChars = 32000 }) → the elements of the most recently focused window, or window details if the app does not describe them. interactive: true = only the controls, for a big window.
- app.find(text | RegExp, { limit = 25 }) → [{ index, line, path }]. app.waitForText(text | RegExp, { gone?, timeoutMs = 15000 }) → matching line.
- app.click(index), app.setValue(index, value), app.scroll(index, "up" | "down" | "left" | "right", pages = 1), app.performSecondaryAction(index, name) need an index. "showContextMenu" is a right click in Chromium and Electron apps. Use app.find(), clicks or shortcuts for menus.
- app.typeText(text), app.pressKey("ctrl+s" | "Return" | ["ctrl+a", "BackSpace"]). Both accept an optional target first and go to the control the app has focused. Newlines can submit forms. For a field with an index, prefer app.setValue(index, text).
- app.getScreenshot({ emit?, path? }) → PNG bytes (path also saves it as a file). app.getAXStateAndScreenshot() → { state, screenshot }. Of a window without focus, the window alone: its open menus are not in the picture.
- (focus) app.click([x, y], { mouseButton?: "left" | "right" | "middle", clickCount? }), app.click(index, { mouseButton?, clickCount? }), app.drag([x1, y1], [x2, y2]) use screenshot pixels and move the real pointer.
- (focus) app.paste(text, { format?: "text" | "md" | "html" }) temporarily uses the clipboard and refuses complex selections it cannot restore.
