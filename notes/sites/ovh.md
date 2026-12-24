---
name: OVHcloud Manager
hosts: manager.eu.ovhcloud.com, manager.ca.ovhcloud.com, auth.eu.ovhcloud.com, order.ca.ovhcloud.com
---
Note: frames are part of the tree now, so try indices and locators first (`tab.find`, `tab.locator("input[name=subDomain]")`); the `contentDocument` recipes below were written before that and are the fallback. Not yet checked on this site.

Routes
- EU DNS zone: `https://manager.eu.ovhcloud.com/#/web-domains/domain/<domain>/zone`
- CA DNS zone: `https://manager.ca.ovhcloud.com/#/web/zone/<domain>` (CA sidebar: MX Plan, Exchange)
- EU Zimbra: `#/zimbra/<platform-id>/redirections`, `…/redirections/add`, `…/email_accounts/<account-id>/settings`
- EU emails: `#/web/email_domain/<domain>/email` (seen once, content not captured)
- `auth.eu.ovhcloud.com/…?onsuccess=<manager url>` = this Chrome profile is signed out; try the profile that has a manager tab.

Read
- Page content is in a same-origin iframe. The AX tree and main `document` hold only the shell (menus, an empty `document "app"`): `tab.getByText` and `tr` queries find nothing there.
- Reach it with `tab.evaluate(() => { const d = document.querySelector('iframe').contentDocument; … })`. Two iframes exist; take the one whose document has your element.
- No shadow-root traversal was needed: plain `button`, `select`, `input`, `textarea`, `tr` selectors work there.
- EU zone rows: `[...d.querySelectorAll('tr')].map(r => r.innerText)`. Columns: Subdomain, Type, Target, TTL (`By default` or seconds). The first rows are the DNS servers table.
- SPF, DKIM, DMARC are their own types; TXT targets show in quotes; the apex shows as `@`.
- CA zone: the text-mode dialog has one `textarea` (in the iframe) with the whole zone in BIND format; read `.value`.
- Shell menu items (Domain names, Zimbra Mail, Emails) are in the AX tree; click them by index.

Act
- EU add record: `.click()` the `Add an entry` button in the iframe. An inline `form` opens, not a dialog.
- Type: open `[id="select:recordType:trigger"]`, then pick `[id="select:recordType:content"] [role=option]`, with real clicks or by dispatching pointerdown, mousedown, pointerup, mouseup, click on each. TXT is last; scroll the list.
- Fields: `input[name=subDomain]` (relative to the domain), `textarea[name=target]`, `select[name=ttlSelect]` (default `global`). Click the field, then `tab.typeText(null, value)`.
- Type a TXT target without quotes.
- Submit: the form's `button[type=submit]` named `Add`. The form closes; click `Add an entry` again for each record.
- Edit a record: the unnamed button at the right end of its row opens a menu (seen once).
- CA zone edit: set the `textarea` with the value setter of the iframe window's `HTMLTextAreaElement.prototype`, dispatch `input` and `change`, then click the button under it and a confirm step (labels not captured).
- Zimbra forms: only screenshot coordinates were used.

Wait
- After load: `tab.waitForFunction(() => document.querySelector('iframe')?.contentDocument?.querySelector('tr'))` (the logs slept 6-8 s).
- After `Add`, the new row is in the table within about 3 s; read the rows again.
- Zimbra changes showed only after 20-90 s and `tab.reload()` (inferred).

Traps
- Setting the hidden native `select[name=recordType]` value does not show the record fields.
- Rects read inside the iframe are relative to it; add the iframe's own left/top (320, 46 seen) before a coordinate click.
- CA save re-orders the zone and changes the SOA serial; read the textarea again before a second edit (seen once).

Ask first
- Any DNS change: `Add`, a row edit, a zone text save.
- Email redirections, mailbox settings and passwords.
- `Login` on the auth page; anything on `order.ca.ovhcloud.com` (title "Payment").
