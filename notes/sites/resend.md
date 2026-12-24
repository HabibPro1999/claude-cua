---
name: Resend
hosts: resend.com
---
Routes
- Lists: `/emails`, `/domains`, `/api-keys`, `/webhooks`, `/logs`, `/broadcasts`, `/settings/usage` (last three never read).
- Details: `/emails/<email-id>`, `/domains/<domain-id>`, `/api-keys/<key-id>`, `/webhooks/<webhook-id>`, `/logs/<log-id>`.
- `/domains/add` is the form; `/domains/add/<domain-id>` is the DNS step before verification starts.

Read
- Team name: first button in `complementary`. A domain belongs to one team.
- Domain detail: CREATED, STATUS (`Pending` | `Verified`), PROVIDER, REGION, DOMAIN EVENTS; tabs "Records", "Configuration" (a verified domain opens on Configuration).
- DNS tables (DKIM, SPF, MX): Type, Name, Content, TTL, Status (`Pending`, `Not Started`); MX adds Priority.
- Names are relative to the root domain: `resend._domainkey`, `rsend`, `send`, MX `@`; a subdomain appends `.<sub>` (MX `<sub>`).
- Lists are tables (`tab.getTable()`). Domains: Domain, Status, Forge, Created. Emails: To, Status, Subject, Sent. API keys: Name, Token (prefix only), Permission, Last used (→ `/logs/<log-id>`), Created. Webhooks: Endpoint, Status, Created.
- Email detail: FROM, SUBJECT, TO, ID, EMAIL EVENTS; tabs Preview, Plain Text, HTML, Raw, Insights. `tab.getByText("Raw", { exact: true }).click()`, then `pre` holds the full JSON.

Act
- Add domain: textbox "Name", optional button "Advanced options" (Region, Return-Path, tracking), button "Add domain" → `/domains/add/<domain-id>`; then "I've added the records" → `/domains/<domain-id>`.
- API key: "Create API key" → dialog "Add API Key": textbox "Name", Permission combobox ("Full access" | "Sending access"), Domain combobox (last one; enabled only with "Sending access"), button `/^Add/`.
- Row menu: `tab.getByRole("row").filter({ hasText: "<name>" }).getByRole("button").last()` → "Edit API key", "Delete API key". Domain detail: "More actions" → "Restart", "Delete domain".
- Delete dialogs: type the name in the dialog's textbox to enable the button.
- Webhook: "Add webhook" → "Endpoint URL", "Select events...", "Add" → `/webhooks/<webhook-id>` (seen once).

Wait
- Detail pages show "Loading..." first: `tab.waitForText("STATUS")`.
- Verification took 2 min after the DNS was saved (seen once); the page says it can take hours. Poll with reload: `cua.waitFor(async () => { await tab.reload(); return (await tab.getText()).includes("Domain verified") }, { timeoutMs: 540000, intervalMs: 30000 })`.

Traps
- DNS Name and Content are cut with `[…]` in text. Full values: `tab.evaluate(() => [...document.querySelectorAll("tr td [aria-label^='Copy ']")].map(e => e.getAttribute("aria-label").slice(5)))`.
- `/emails`: `getByPlaceholder(/Search/i)` matched nothing; `?search=` did not filter (seen once). Open `/emails/<email-id>`.
- A new key shows once in dialog "View API Key", masked in text and AX tree. Worked: `tab.evaluate` matching `/re_[A-Za-z0-9_]{20,}/` over `input.value` and `aria-label`; never print it. Webhook SIGNING SECRET (`whsec_`): same (seen once).
- A "Sending access" key gets 401 `restricted_api_key` on `GET https://api.resend.com/domains` (seen once).
- A domain of another team shows "Claim domain" with one TXT `@` record; its Content read empty (seen once).

Ask first
- "Add domain" (created at once), "I've added the records", "Restart", "Delete domain", "Delete API key", new keys and webhooks.
- "Claim domain": verifying moves the domain and revokes the other team's access.
- "Activate Resend Forge" (adds a DNS record).
