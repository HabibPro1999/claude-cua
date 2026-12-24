---
name: Gmail
hosts: mail.google.com
---
Routes
- Base `https://mail.google.com/mail/u/<n>/`; `<n>` (0, 1, …) is one of the accounts signed in to the same Chrome profile.
- Views: `#inbox`, `#all`, `#sent`, `#drafts`, `#category/<promotions|social|updates>`.
- Search: `#search/<query>`, URL-encoded with `+` for spaces, e.g. `#search/from%3A<address>+in%3Ainbox`.
- Thread: `#inbox/<thread-id>` (seen in tab URLs only, never opened).
- Prefilled full-page compose: `?view=cm&fs=1&to=…&cc=…&su=…&body=…`, values through `encodeURIComponent` (seen once).

Read
- Tab title is `<view or subject> (<unread>) - <account address> - Gmail`; check `tab.title()` to know which account `/u/<n>` is.
- Mail rows: `div[role=main] tr.zA`; unread rows also have class `zE`. Row text: sender, thread count, label chip, subject - snippet, date.
- Rows of views opened before stay in the DOM, hidden. Keep rows with `offsetParent`, or use `tab.getText(tab.locator("div[role=main]"))` (inferred).
- Counter: the visible `.Dj`, e.g. "1–50 of many", "1–41 of 41". An empty search shows "No messages matched your search."
- Unread count: `a[aria-label^="Inbox"]` has aria-label "Inbox <n> unread".

Act
- Search: combobox "Search mail"; buttons "Advanced search options", "Clear search".
- Filter: "Advanced search options" → button "Create filter" → actions panel → button "Create filter" again. Toast: "Your filter was created."
- Label in that panel: text "Choose label..." → "New label..." → `tab.typeText(null, "<name>")` → "Create".
- Category tabs exist on `#inbox` only: click `tab "Promotions"` / `"Social"` / `"Updates"` by its AX index; the URL stays `#inbox`.
- Send from the compose page: `tab.activate()`, click in the body, `tab.pressKey(null, "cmd+Return")`, then check the first row of `#sent` (seen once).

Wait
- `tab.goto()` to another `#…` swaps the view with no page load. Then `tab.waitForText(/–\d+ of |No messages matched/)`; the logs needed 2–6 s.
- 4 s after `tab.reload()` the list was still empty; 7 s was enough.
- "Also apply filter to matching conversations" on about 100 threads took 1–2 min: reload the search until "No messages matched your search" (seen once).

Traps
- A full `tab.getAXState()` is about 90 KB and gets cut. Use `tab.find()`, `{ interactive: true }`, or a locator.
- Filter action checkboxes: `tab.click(index)` fails with "no visible box", `getByRole("checkbox", { name })` finds nothing, a coordinate click on the box does nothing. Click the label text: `tab.getByText("Mark as read", { exact: true }).click()`.
- The filter panel closed between js calls and reopened on the actions step; "Create filter" with no action checked gives "Error creating filter" + "OK". Do the flow in one call (inferred).
- On `#category/<name>` the category tabs are hidden: `getByRole("tab")` and `getByText("Promotions")` find nothing. Go to `#inbox` first.
- A coordinate click on "Send" in a background tab did not send (seen once).
- Leaving the compose page unsent keeps a draft; check `#drafts` after a retry (inferred).
- `#search/from%3A<bare domain>` matched nothing where a keyword search found the mails (seen once).

Ask first
- Send (button "Send" or cmd+Return).
- "Create filter", above all with "Delete it", "Skip the Inbox (Archive it)" or "Also apply filter to matching conversations.": it changes existing mail at once.
- "New label..." → "Create".
