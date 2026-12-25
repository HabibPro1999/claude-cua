//! expect: status=Saved c@d\.co
//! expect: items=60
//! expect: item=Item 42
//! expect: heading=CUA Test Page
//! expect: strict=.*matched \d+ elements
var status = tab.getByRole("status");
await tab.getByLabel("Email").fill("c@d.co");
await tab.getByTestId("save").click();
nodeRepl.write("status=" + await status.innerText());
nodeRepl.write("items=" + await tab.locator("#long li").count());
nodeRepl.write("item=" + await tab.getByText("Item 42", { exact: true }).innerText());
nodeRepl.write("heading=" + await tab.getByRole("heading", { level: 1 }).innerText());
try { await tab.getByRole("button").click({ timeoutMs: 500 }); } catch (e) { nodeRepl.write("strict=" + e.message.split(":")[0]); }
