## App (macOS)

- app.getAXState({ emit?, disableDiffing?, secrets?, maxChars = 32000, textLimit?: number | "max", maxTreeNodes?, maxTreeDepth?, windowPlacement?: "agent_display" | "restore" }) → string
- app.find(text | RegExp, { limit = 25 }) → [{ index, line, path }]   prints the element lines that match, each with the elements it is inside; use it in a large window instead of reading the whole state
- app.getScreenshot({ emit?, path? }) → PNG bytes (path also saves it as a file)     app.getAXStateAndScreenshot(options?) → { state, screenshot }
- app.menu("View", "Scientific") runs a menu command (further names go into submenus; "Settings" finds "Settings…")   app.menuItems() → the menus, app.menuItems("View") → the items of one
- app.windows() → titles of the app's windows   app.focusWindow(title) puts another window in front, so that the state shows it (the state is always the front window)
- app.waitForText(text | RegExp, { gone?, timeoutMs = 15000 }) → the matching line
- app.click(index | [x, y], { mouseButton?: "left" | "right" | "middle", clickCount?, clickMethod?: "auto" | "accessibility" | "app_post" | "sky_click" })
- app.typeText(text, { keyMethod?: "auto" | "sky_key" })     app.pressKey("cmd+s" | "Return" | "Tab" | "Up" | ["cmd+a", "BackSpace"], { keyMethod? })
- Both also take the tab form with a target first: app.typeText(index | null, text), app.pressKey(index | null, key). An index is clicked first to focus it.
- app.setValue(index, value)     app.scroll(index, "up" | "down" | "left" | "right", pages = 1)     app.drag([x1, y1], [x2, y2])
- app.performSecondaryAction(index, actionName)   only actions listed for that element in the tree
- app.paste(text, { format?: "text" | "md" | "html" })   uses the pasteboard and restores the user's pasteboard after

Notes
- Element lines look like "12 button Save ID: save, Secondary Actions: …"; the leading number is the index.
- textLimit defaults to 500 characters per element. Use textLimit: 1000 or "max" to read long text (mail bodies, documents).
- Coordinates are in the pixel space of app.getScreenshot().
- Background input: if a Chromium/Electron window ignores clicks or keys, try clickMethod: "sky_click" and keyMethod: "sky_key". For a covered window, getAXState({ windowPlacement: "agent_display" }) parks it on an invisible display; "restore" brings it back (also automatic when the session ends). That needs OPEN_COMPUTER_USE_VIRTUAL_DISPLAY_ENABLED=true in the environment of the MCP server: ask the user.
- Keys use xdotool-style names: "cmd+c" (or "super+c"), "Return", "BackSpace", "Page_Down", "KP_0", "F5". The runtime has no punctuation keys: pressKey(",") types the character, and a chord such as "cmd+," is not possible.
- The tree shows the menu bar's titles but not the items inside a menu: use app.menu() and app.menuItems(). They and the window methods go through System Events; macOS asks the user once to allow it.
