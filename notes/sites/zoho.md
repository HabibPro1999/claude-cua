---
name: Zoho Mail and Admin Console
hosts: mail.zoho.com, mailadmin.zoho.com, workplace.zoho.com, accounts.zoho.com
---
Note: frames are part of the tree now, so the mail editor and the wizard steps in frames may show in `getAXState()` and work with locators; the frame workarounds below were written before that and are the fallback. Not yet checked on this site.

Routes
- Admin console (hash SPA): `https://mailadmin.zoho.com/cpanel/home.do#users` (becomes `#users/list`), `#users/add`.
- One user: `#users/<user-id>/personalInfo`, `#users/<user-id>/mailSettings/alias`, `#users/<user-id>/security/changeLoginEmail`.
- Setup wizard: `mailadmin.zoho.com/hosting?domain=<domain>`. Free signup: `workplace.zoho.com/signup?type=org&plan=free`.
- Mail folders: `tab.getByRole('treeitem', { name: 'Sent' })` (or Inbox, Drafts, Outbox).

Read
- Mail list: `option` rows in `listbox "Email listing"`: "From …, Subject …, Received time …, N attachments".
- Open message: addresses are in `[data-email]` and `[title*="@"]`; thread parts are `listitem` "… Click to expand this email."
- Wizard DNS values are in a `treegrid`: TXT `zoho-verification=…`, then "DNS Mapping" (Record Type, Host, Value, Priority, Status).
- DKIM: `(await tab.getText()).match(/v=DKIM1;[^\n]*/)`; its host is `zmail._domainkey` (inferred).
- Alias page: `row` "<name> <address> …" with "Set as mailbox address", "Edit", "Delete", "Reassign alias".

Act
- Compose: button "New Mail" opens `tab` "No Subject". Click combobox "To Recipients", `typeText(null, addr)`, `pressKey(null, 'Return')`; textbox "Subject"; button "Send".
- Body: same-origin `iframe[title="Text editor area"]`, not in the tree; set `contentDocument.body.innerHTML` in `tab.evaluate`, dispatch `input`.
- Attachments: open the message; "Download selected files as ZIP file" with `tab.waitForDownload()`.
- Mail search: click the search textbox by index, `cmd+a`, type, `Return`.
- Add user: `getByLabel` "First Name", "Last Name", "Username", "New password" (or button "Auto-generate"), then "Add".
- Alias: "Add" opens dialog "Add Alias address": "Display Name", "Email alias", checkbox "Set as Mailbox Address".
- Add domain: "Add now", fill "Provide your existing domain name", "Provide your organization name", pick "Industry Type" (`menuitemradio`, required), "Add now".

Wait
- Signup and wizard pages first show only image "Loading..."; wait for the heading.
- Add user: button reads "Adding"; `tab.waitForText('User created successfully', { timeoutMs: 30000 })` (about 10 s).
- "Verify TXT Record": `tab.waitForText(/verified your domain ownership/, { timeoutMs: 30000 })`.
- Send: the composer closes in about 3 s; the mail is then the top `option` in Sent.

Traps
- The search box is `textbox "Search ( / )"` only before first use; then it has no name.
- Old composers stay hidden in the DOM: use `.last()` and `isVisible()` for "Send", "Subject", the iframe.
- Recipient chips have no `[data-email]`; verify by an attribute equal to the address in the visible `tabpanel`.
- Attachment rows are in the tree only while their message is open.
- "Make as primary address": hover its row (inferred), confirm with "Change"; a relogin tab on accounts.zoho.com opens: `markHandoff()` (seen once).
- `getByRole('button', { name: 'Add' })` matches 2 on user pages. "Edit" on personalInfo needed a coordinate click (seen once).
- Wizard steps "Setup Users" and "Setup Groups" are iframes outside the tree; "Proceed to …" skips them.
- Search and the Sent list missed mails sent minutes before (seen once).

Ask first
- Send, Send Later, Discard Draft. Add user, add or delete alias, Make as primary address, Save changes.
- Add domain, Verify TXT Record, sign-up, anything on accounts.zoho.com.
