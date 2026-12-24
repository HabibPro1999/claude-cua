# Browser recipes

Shortcut examples use Ctrl on Omarchy. Use Cmd for the equivalent macOS editing shortcuts.

Patterns for pages that do not yield to "find it, click it". The API itself is printed
by the first browser call and by `cua.help("browser")`.

Contents: 1 Bind the right tab · 2 Find things on a big page · 3 Read content ·
4 Forms and custom controls · 5 Waiting · 6 Frames · 7 Shadow DOM · 8 Files ·
9 A tab that a click opened · 10 Login, 2FA, CAPTCHA · 11 Editors and chat boxes ·
12 Coordinates and real mouse input · 13 Dialogs · 14 A local dev server · 15 Secrets ·
16 Raw CDP

## 1. Bind the right tab

- The user says a page is open, or the site needs their login: `await cua.listTabs()`,
  then `cua.getTab({ url: "render.com" })` (a part of the URL is enough) or `cua.getTab(id)`.
  When several tabs match, the error lists them; pass the id.
  `cua.listTabs({ url: "render" })` prints only the tabs that match, not all of the user's tabs.
- Several Chrome profiles: `cua.listTabs()` shows the profile of each tab. A new tab
  opens in the profile where that site is already open; pass `{ profile: "Profile 3" }`
  to choose. A login page where you expected a dashboard usually means the wrong profile.
- For the tab in front, match the window title from `hyprctl -j activewindow` to `cua.listTabs()` on Omarchy. If several tabs match, confirm which one the user means.
- A tab "in use by another running session" belongs to another Claude session. Use
  another tab, or ask the user before `cua.getTab(id, { takeover: true })`.
- Work in a tab of your own when you can (`cua.createBrowserTab`), so the user's tab
  keeps its place; it opens in the profile where the site is already open, so it has
  the login. Take the user's tab when the task is about its current state (a
  half-filled form, an open conversation).
- A bind prints the whole state. On a heavy page (a mail client, a chat) bind with
  `{ emit: false }` and read what you need: `var tab = await cua.getTab(id, { emit: false }); await tab.find("…")`.

## 2. Find things on a big page

Go from narrow to wide, and stop at the first that answers:

1. `tab.find("Billing")` or `tab.find(/error|failed/i, { role: "row" })`: matching
   elements with their indices and the headings they are under.
2. `tab.getByRole("navigation").getAXState()` or `tab.locator("main").getAXState()`: one region.
3. `tab.getAXState({ interactive: true, viewport: true })`: the controls on screen.
4. `tab.getAXState()`: everything, cut at 32,000 characters.

After the first full state, later full states print only the changed lines. That diff
is the cheapest way to see what a click did.

## 3. Read content

- An article, a settings page, a detail page: `tab.getMarkdown(tab.locator("main"))`.
  Without a target it includes the site's menus. Links keep their URLs, so the next
  page can be opened with `tab.goto` instead of a click.
- A list or grid: `tab.getTable()` (the largest table), or `tab.getTable(locator)`.
- Long text comes in slices; the output says how to continue (`{ offset }`).
- Values of inputs are not page text. Read them with `locator.inputValue()`, or
  `tab.evaluate(() => [...document.querySelectorAll("input")].map(i => [i.name, i.value]))`.
- A cell that shows a cut value (`abc…`): the full value is often in an attribute
  (`title`, `aria-label`, `data-…`) or behind a copy button. Look at the element with
  `locator.evaluate(el => el.outerHTML.slice(0, 500))`.
- A virtual list holds only the rows on screen. Scroll and read again, or use the
  site's search or URL filters instead of scrolling.
- The data behind the page is often easier to read than the page. `tab.requests()`
  lists the requests the page made; `tab.responseBody(id)` returns one body, parsed
  when it is JSON. For data that a click loads:
  `var r = await tab.waitForResponse("/api/deploys", () => tab.getByRole("button", { name: "Refresh" }).click()); r.body`
- Read through the page's own session: `tab.evaluate(() => fetch("/api/…").then(r => r.json()))`.
  For reading only.

## 4. Forms and custom controls

- Plain fields: `tab.getByLabel("Email").fill("a@b.c")`. Native `<select>`:
  `locator.selectOption("Pro")` or `tab.setValue(index, "Pro")`.
- A custom dropdown (a button that opens a list): click it, then click the option in
  the new state: `await tab.getByRole("combobox", { name: "Region" }).click(); await tab.getByRole("option", { name: "Frankfurt" }).click();`
  Setting the hidden native `<select>` behind it usually does not update the page.
- A field that searches while you type (recipients, tags): click it, `tab.typeText(null, "text")`,
  wait for the option, click it or press Return, then check that the chip is there.
- A checkbox that cannot be clicked ("no visible box"): the real input is hidden. Click
  its label text: `tab.getByText("Mark as read", { exact: true }).click()`.
- A field that ignores `fill` or loses the value (masked inputs, some React forms):
  click it, select all, type with real keys:
  `await locator.click(); await tab.pressKey(null, "ctrl+a"); await tab.typeText(null, value, { perKey: true });`
- Date pickers: type the date into the field when it accepts typing; it is more
  reliable than clicking through the calendar.
- After filling, read the values back (`locator.inputValue()`) before you submit. A
  form that was filled wrong and then submitted is the costliest mistake.
- Two buttons with the same name: scope the locator (`tab.getByRole("dialog").getByRole("button", { name: "Add" })`), or use `.last()` when old hidden copies stay in the page.

## 5. Waiting

- Something appears: `tab.waitForText("Deploy succeeded")`, `locator.waitFor()`.
- One of several outcomes: `tab.waitForText(/succeeded|failed|error/i, { timeoutMs })`.
  It returns the line that matched, so you know which.
- `waitForText` looks at the whole page and returns at once when the text is already
  there (an older row that says "Live"). Look first, and scope the wait to the element
  that will change: `await tab.locator("#status").getByText(/Live|Failed/).waitFor({ timeoutMs })`.
- A wait that runs out throws. To continue in the next call, catch it:
  `await tab.waitForText(/done/i, { timeoutMs: 570000 }).catch(() => "not yet")`.
- Something disappears: `tab.waitForText("Loading", { gone: true })`.
- A condition in the page: `tab.waitForFunction(() => document.querySelectorAll("tr").length > 5)`.
- A page that updates only on reload:
  `await cua.waitFor(async () => { await tab.reload(); return (await tab.getText({ emit: false })).includes("Verified"); }, { timeoutMs: 540000, intervalMs: 30000 })`
- Pass `timeout_ms` on the js call above the wait. The maximum is 10 minutes; for a
  longer job, end the call and wait again in the next one. A stopped call keeps its
  bindings.
- An agent tab keeps running in the background (the page sees itself as visible), so
  a page that updates live keeps updating while you wait.
- Do not wait before an observation: `getAXState`, `getText` and the others already
  wait for navigation, for requests the page started, and for a quiet DOM.

## 6. Frames

Frames are part of the tree. An element inside an `<iframe>` has an index like any
other, and locators, clicks, typing and the read methods work on it. This holds for
frames of the same site and for frames of another site (card forms, embedded widgets,
mail editors).

- Find and act as usual: `tab.getByRole("button", { name: "Pay" }).click()`,
  `tab.getByLabel("Card holder").fill("Test User")`, `tab.find("Subtotal")`.
- A CSS selector does not cross into a frame. Chain it:
  `tab.locator('iframe[title="Editor"]').locator("button.save")`.
- Read one frame: `tab.getText(tab.locator("iframe#report"))`. A whole-page
  `getText()` includes the frames; a frame of another site sits between
  `[frame: title]` and `[end of frame]`.
- `tab.evaluate()` runs in the page itself. To run code in a frame, go through an
  element of that frame: `tab.locator("iframe").locator("body").evaluate(body => body.ownerDocument.title)`.
- Not reached: a frame nested inside a frame of another site, and a frame whose
  element is hidden. There, and for canvases, take a screenshot of the frame and use
  coordinates (section 12): `tab.getScreenshot({ target: tab.locator("iframe#pay") })`,
  then `tab.click([x, y])` in that image and `tab.typeText(null, "text")`.
- A click sent in the first moments after a page loaded can be lost before a frame of
  another site takes input. Check the result; when nothing changed, click again.

## 7. Shadow DOM

Locators reach into open shadow roots: role, text, label, placeholder and CSS
(`tab.locator("sl-input input")` does not match across the boundary, but
`tab.locator("input.inner")` finds the input inside the component). A closed shadow
root is not reachable from scripts: use the tree (it still shows the elements) and
indices, or coordinates.

## 8. Files

- Upload: `await tab.getByLabel("Attachment").setInputFiles(["/absolute/path.pdf"])` or
  `tab.uploadFiles(target, [paths])` on the file input (it can be hidden; target it
  with `tab.locator('input[type=file]')`). "File upload is blocked by Chrome" means the
  user must turn on "Allow access to file URLs" for Open Browser Use in chrome://extensions.
- Download: `var file = await tab.waitForDownload(() => tab.getByRole("link", { name: "Export CSV" }).click())`
  returns `{ downloadId, path }` when the file is complete; it is in the user's
  Downloads folder. Read it with the file tools, not through the browser.
- A screenshot as a file: `await tab.getScreenshot({ path: "/tmp/page.jpg", emit: false })`.
- The clipboard: `await cua.readClipboard()` after a "Copy" button, `cua.writeClipboard(text)`
  (it replaces what the user had there, so prefer `tab.paste`).

## 9. A tab that a click opened

A link with a new-tab target, or "Open in new window", opens a tab that is not bound.
Pass the click to `waitForPopup`; it returns the new tab, bound:

`var popup = await tab.waitForPopup(() => tab.getByRole("link", { name: "Invoice" }).click());`

Close it with `popup.close()` when you are done; a tab bound this way does not close by
itself. When you only need the page, read the link's URL (`tab.getMarkdown` keeps
them) and `tab.goto` it instead.

## 10. Login, 2FA, CAPTCHA, payment

The user's passwords, codes and real card data are theirs to enter, and you do not
solve CAPTCHAs. (Test data on a staging or local site that the user asked for is fine.)

1. `await tab.markHandoff()` so the tab stays open.
2. Tell the user which tab it is and what to do there.
3. Continue when they say so, or wait in the same call if they are at the keyboard:
   `await tab.waitForURL(url => !url.includes("/login"), { timeoutMs: 300000 })`.

A login page where a dashboard should be often means the wrong Chrome profile (section 1),
not a missing login.

## 11. Editors and chat boxes

- `tab.typeText(target, text)` inserts text. In a textarea or a rich-text editor, `\n`
  is a new line and never sends. `tab.paste(target, html, { format: "html" })` keeps
  formatting (also `"md"`).
- Type the draft, show the user the chat's name and the exact text, and press Return
  (`tab.pressKey(null, "Return")`) after they agree. Then check that the message is in
  the conversation.
- Check the conversation before you type: the title of the tab or the header of the
  chat. The user may have switched it since you bound the tab.
- An editor inside a frame (mail composers) works like any other field: click it or
  pass it as the target, then type.
- To replace text: `tab.selectText(target, "old words")`, then type; or click, `ctrl+a`, type.

## 12. Coordinates and real mouse input

Use coordinates when no element fits: canvases, maps, charts, custom-drawn controls,
and the few frames the tree does not reach (section 6).

- Take a screenshot first. Coordinates are pixels of the latest screenshot, whether it
  showed the viewport, the full page, or one element (`{ target }`). A small target
  screenshot is easier to aim in than a full page.
- `tab.click([x, y])`, `tab.hover([x, y])`, `tab.drag([x1, y1], [x2, y2])`, `tab.scroll([x, y], "down")`.
- Menus that open on hover: `tab.hover(target)`, then observe, then click the item.
- If a page ignores pointer actions or a drag does nothing, `tab.activate()` brings the
  tab to the front and try again. It takes the user's focus, so do it only then.
- After a coordinate click, verify with the state or a new screenshot. A missed click
  gives no error.

## 13. Dialogs

`alert`, `confirm` and `prompt` are dismissed by default and listed in the next state.
To accept one: `await tab.handleNextDialog({ accept: true }); await tab.getByRole("button", { name: "Delete" }).click();`
The answers stop 30 s after your last call in the tab; a dialog that opens later is a real
one, and the next state header says so: `tab.acceptDialog()` or `tab.dismissDialog()`.
Dialogs that are part of the page (a `dialog` role in the tree) are normal elements.

## 14. A local dev server

`var tab = await cua.createBrowserTab("chrome", "http://localhost:3000")`. After a
code change: `await tab.reload(); await tab.getAXState();`. Errors:
`tab.consoleLogs({ level: "error" })`. How it looks: `tab.getScreenshot()` or
`tab.getScreenshot({ fullPage: true })`. Keep the tab for the user with `tab.markDeliverable()`.

## 15. Secrets

Observations mask keys, tokens and passwords in connection strings:
`value="‹secret hidden: 40 characters; read it with locator.inputValue()›"`. That keeps
them out of the conversation. When the task needs the value (write it to the `.env`
the user named), read it into a variable and use it there:

`var key = await tab.getByRole("textbox", { name: "Value" }).inputValue(); require("node:fs").appendFileSync(envFile, "API_KEY=" + key + "\n");`

Do not print it, repeat it in your answer, or put it in a note. Hide it again in the
page ("Hide secret") when the page has such a control.

## 16. Raw CDP

`tab.cdp(method, params)` sends a Chrome DevTools Protocol command, for what the API
does not cover (emulating a device, reading cookies of the page, network conditions).
It is a last resort; say in your report that you used it.
