## Tab (Chrome, the user's real profiles)

Observe
- tab.getAXState({ emit?, disableDiffing?, viewport?, interactive?, root?, maxChars = 32000, maxNodes = 1200, textLimit = 300 }) → string   lines look like "[12] button \"Save\" focused"
  Narrow views for big pages (never diffs; they can be combined): viewport: true = only what is on screen. interactive: true = only controls, under their headings and landmarks, including clickable elements that have no role. root: locator | index = one subtree (same as locator.getAXState()).
- tab.find(text | RegExp, { role?, limit = 25 }) → [{ index, role, name, line, path }]   searches the tree of the whole page and prints the matching lines with their indices and landmarks
- tab.getText(target?, { maxChars = 20000, offset? }) → the visible text of the page or of one element   tab.getMarkdown(target?, { maxChars?, offset?, links = true }) → the same as Markdown (headings, links with URLs, lists, tables, code)
- tab.getTable(target?, { maxRows = 100 }) → { headers, rows, totalRows }   the table at, inside, or around the target; without a target, the largest table of the page
- tab.getScreenshot({ emit?, fullPage?, target?, padding = 8, format?: "jpeg" | "png", quality?, maxEdge = 1440, path? }) → bytes   target (locator | index) captures only that element; path also saves it as a file   tab.getAXStateAndScreenshot()
- tab.requests({ url?, type?, failed?, limit = 30 }) → [{ id, method, url, type, status, ms }]   the page's last data requests (type: "all" for every kind)   tab.responseBody(id) → the body, parsed when it is JSON
- await tab.url()  await tab.title()  tab.evaluate(fn | "expression", arg?)  tab.consoleLogs({ clear?, level? })  tab.dialog

Wait (not cua.sleep)
- tab.waitForText(text | RegExp, { gone?, timeoutMs = 15000 }) → the line that matched   tab.waitForFunction(fn | "expression", arg?, { timeoutMs = 15000, intervalMs? }) → its truthy value
- tab.waitForNetworkIdle({ idleMs = 500, timeoutMs? })   tab.waitForURL(string | RegExp | fn, { timeoutMs? })   tab.waitForLoadState("load")   locator.waitFor({ state?, timeoutMs? })
- Waits that take the action that causes the event, so the wait starts first:
  tab.waitForResponse(urlPart | RegExp | fn, () => tab.click(5), { timeoutMs? }) → { url, status, method, body }   the data a click loads, without reading the page
  tab.waitForPopup(() => tab.click(5), { timeoutMs? }) → Tab   a tab that the action opens, bound
  tab.waitForDownload(() => tab.click(5), { timeoutMs? }) → { downloadId, path }   the saved file
- A wait can be as long as the js call: pass timeout_ms on the call above the wait's timeoutMs (the default call timeout is 60 s).

Act (target = element index, a locator, or [x, y] in the latest screenshot's pixels; null = the focused element)
- tab.click(target, { mouseButton?, clickCount?, key?: "shift" | "ctrl" | …, durationMs? })   tab.hover(target)
- tab.typeText(target | null, text, { perKey?, delayMs?, newline?: "enter" | "shift+enter" })   inserts text; perKey sends real key events. "\n" is shift+Return in a textarea or rich-text editor (a new line, never a send) and Return in a single-line field (submit). To send a chat message, call pressKey(null, "Return") after typing.
- tab.pressKey(target | null, "Return" | "ctrl+a" | ["ctrl+a", "BackSpace"], { durationMs? })
- tab.paste(target | null, text, { format?: "text" | "md" | "html" })
- tab.setValue(target, value)   inputs, textareas, selects (value or option text), checkboxes ("true"/"false"), contenteditable
- tab.selectText(target, text, { prefix?, suffix?, selectionType?: "text" | "cursor_before" | "cursor_after" })
- tab.scroll(target | null, "up" | "down" | "left" | "right", pages = 1 | { pixels })   tab.drag(from, to)
- tab.performSecondaryAction(target, "focus" | "blur" | "hover" | "scrollIntoView" | "rightClick" | "doubleClick" | "check" | "uncheck" | "expand" | "collapse")
- tab.uploadFiles(target, ["/absolute/path"])

Navigate and manage
- tab.goto(url, { waitUntil?: "domcontentloaded" | "load", timeoutMs? })  tab.back()  tab.forward()  tab.reload()  tab.activate()  tab.close()
- Dialogs (alert, confirm, prompt) never block the page: they are dismissed by default and listed in the next state header. To accept one, call tab.handleNextDialog({ accept: true, promptText? }) before the action that opens it. tab.dialogs() lists past dialogs. If the header reports a real dialog as open, use tab.acceptDialog(promptText?) or tab.dismissDialog().
- tab.markDeliverable() keeps the tab open as a result for the user; tab.markHandoff() keeps it for the user to continue (login, payment, CAPTCHA). Other agent tabs close when the session ends. Tabs you took over with cua.getTab() stay open and leave the agent tab group when the session ends; only tab.close() closes them.
- tab.cdp(method, params) sends a raw Chrome DevTools Protocol command.

Locators (Playwright style; actions wait up to 5 s for exactly one visible match)
- tab.getByRole(role, { name?, exact?, checked?, level?, expanded?, disabled? })  tab.getByText(text | RegExp, { exact? })
- tab.getByLabel(text | RegExp, { exact? })  tab.getByPlaceholder(text | RegExp, { exact? })  tab.getByTestId(id)  tab.locator(css)   chain them: tab.getByRole("dialog").getByRole("button", { name: "OK" })
- .filter({ hasText, hasNotText })  .nth(i)  .first()  .last()  .all()  .count()  .describe()  .index() → element index for tab methods
- .click()  .dblclick()  .hover()  .fill(value)  .type(text)  .pressSequentially(text)  .press(key)  .check()  .uncheck()  .selectOption(value)  .setInputFiles(paths)  .focus()  .scrollIntoView()
- .getAXState()  .getText()  .getMarkdown()  .getTable()  .getScreenshot()  .find(text)   the tab's read methods, for this element
- .innerText()  .textContent()  .inputValue()  .getAttribute(name)  .isVisible()  .isEnabled()  .isChecked()  .boundingBox()  .evaluate((el, arg) => …, arg)  .waitFor({ state?: "visible" | "hidden" | "attached" | "detached", timeoutMs? })

Notes
- Chrome profiles: every profile with the Open Browser Use extension turned on is connected, even when its windows are minimized, hidden, or behind other windows. Do not bring windows to the front or drive Chrome as a desktop app to reach another profile. If cua.listTabs() or an error says a profile is not connected, tell the user what the message says (usually: turn on Open Browser Use in chrome://extensions of that profile, once).
- Agent tabs work in the background, with real mouse and keyboard input, so the user can keep working. tab.activate() brings a tab to the front and takes the user's focus: do it only when a page ignores input in the background.
- Frames are part of the tree: elements inside an <iframe>, also one from another site, have indices and work with locators, clicks, typing and the read methods. A CSS selector does not cross into a frame: chain it, tab.locator("iframe#editor").locator("button"). tab.evaluate() runs in the page itself; locator.evaluate(el => …) runs in the frame of that element. Frames nested inside a frame of another site, and closed shadow roots, are not reached: use a screenshot and coordinates there.
- Locators reach into open shadow roots (role, text, label, placeholder, CSS).
- A tab that a click opened is not bound by itself: use tab.waitForPopup(action), or cua.listTabs() and cua.getTab(id).
- Screenshots are JPEG by default and at most 1440 px on the long edge. Click coordinates are pixels of the latest screenshot, whether it shows the viewport, the full page, or one element.
