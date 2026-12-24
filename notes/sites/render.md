---
name: Render
hosts: dashboard.render.com
---

Routes
- `/web/<service-id>` + `/deploys`, `/deploys/<deploy-id>`, `/events`, `/logs`, `/metrics`, `/env`, `/settings`
- `…/logs?t=app&r=<range>&q=<text>`; `r` = `live`, `30m`, or `YYYY-MM-DD@HH:MM:SS~YYYY-MM-DD@HH:MM:SS` (URL-encoded; UTC, the page shows local time)
- `/project/<project-id>` (services table), `/w/<workspace-id>/billing` (usage, invoices)

Read
- Deploy page (`tab.locator("main").getText()`): `STATUS`, `DURATION`, `TRIGGER`, `SOURCE`, `NOTICES` (failure reason), then the log (error at its end).
- Events: `Deploy started|live|failed for <sha>: <commit message>`; each has a link "Deploy" to its deploy page.
- Deploys list: `a[href*="/deploys/dep-"]`; per item `TRIGGER`, `DURATION`, sha.
- Log rows: `[role="listbox"] [role="option"]` = `<time> [<instance>] <message>`; 50 in the DOM at a time, scrolling to the list top loads more (seen once).
- Env names are input values, not text: `[...document.querySelectorAll('input[name$=".envVarKey"]')].map(i => i.value)` in `tab.evaluate`.
- One env value: click the row's "Show secret", read `textbox "Value"`, click "Hide secret".

Act
- Deploy: button "Manual Deploy" (service header) → "Deploy latest commit" | "Deploy a specific commit" | "Clear build cache & deploy" | "Restart service"; the tab goes to the new deploy page.
- Env edit: on `/env`, `tab.getByRole("button", { name: "Edit", exact: true }).first().click()`. Row n = `input[name="envVars.<n>.envVarKey"]` + `textarea[name="envVars.<n>.envVarValue"]`; "Add variable" appends an empty row.
- Set a value: focus the row's `textarea` (`keyInput.closest('tr').querySelector('textarea').focus()`), then `.fill(v)` on the named textarea; check `.inputValue()`.
- Save: "Choose an option" → "Save, rebuild, and deploy" | "Save and deploy" | "Save only". Done = alert "Updated environment variables…"
- Log search: `tab.getByRole("searchbox", { name: "Search" }).fill(q)`, then `tab.pressKey(null, "Return")`; the URL gains `q=`.

Wait
- Deploys took 1m 44s to 2m 47s. The deploy page updates without reload; STATUS: "Building..." → "Deploy succeeded" | "Deploy failed". `tab.waitForText(/Deploy succeeded|Deploy failed/, { timeoutMs: 300000 })`, call `timeout_ms` above that.
- Content comes late after `goto` (`main` missing): wait for a label, e.g. `tab.waitForText("Environment Variables")`.

Traps
- `/login-next` ("Continue with Google") = this Chrome profile is not signed in; use the profile with a Render tab in `cua.listTabs()`.
- Page text ends with "Build not found / This build may have been deleted…": not an error.
- The deploys list reads "Deployed <n> ago" for a failed deploy too; read STATUS or Events (seen once).
- On `/env`, `getByRole("row").filter({ hasText: KEY })` and `input[aria-label="Key"]` match nothing.
- `tab.setValue(<Value index>, v)` kept the old value; a masked value is an unnamed, empty `textarea` until focused (seen once).
- "Show secret" becomes "Hide secret" with a new index; the old index throws.
- A revealed value is printed by `getAXState()`: click "Hide secret" before the next observation, and read values with `emit: false`.
- A "Choose an option" item saves at once; the main button then keeps that label (seen once).
- `t=request` in the logs URL came back as `t=app` (seen once).

Ask first
- "Manual Deploy" items, "Rollback", "Cancel deploy".
- Saving env vars ("Save only" does not deploy; the other two do), "Delete" on a row.
- `/settings`: "Suspend Web Service", "Delete Web Service", "Regenerate hook".
