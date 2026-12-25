//! expect: answered=1
//! expect: title=native=true log=0
var kept = await cua.createBrowserTab("chrome", base + "/form.html?kept", { emit: false });
await kept.getByRole("button", { name: "Delete all" }).click();
nodeRepl.write("answered=" + (await kept.dialogs()).length);
// The page says in its title who answers its dialogs, so that nobody has to take the tab to see it.
await kept.evaluate(() => { setInterval(() => { document.title = `native=${/native code/.test(String(confirm))} log=${__claudeCuaDialogs.log.length}`; }, 100); });
await kept.markDeliverable();
await cua.finalizeTabs();
var title = async () => (await cua.listTabs({ url: "/form.html?kept", emit: false }))[0].title;
await cua.waitFor(async () => (await title()).startsWith("native=true"), { timeoutMs: 5000 }).catch(() => {});
nodeRepl.write("title=" + await title());
