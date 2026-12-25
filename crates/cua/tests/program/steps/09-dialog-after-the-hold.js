// The answers hold only while the agent works in the page: after that the browser asks for itself.
//! expect: native=\{"type":"confirm","message":"Delete everything\?"
//! expect: answered=Deleted
await tab.evaluate(() => { __claudeCuaDialogs.until = 0; });
await tab.getByRole("button", { name: "Delete all" }).click();
nodeRepl.write("native=" + JSON.stringify(await cua.waitFor(() => tab.dialog, { timeoutMs: 5000 })));
await tab.acceptDialog();
nodeRepl.write("answered=" + await tab.getByRole("status").innerText());
await tab.evaluate(() => { __claudeCuaDialogs.hold(Date.now() + 30000); });
