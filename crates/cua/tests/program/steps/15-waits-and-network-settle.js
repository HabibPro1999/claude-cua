//! images: 1
//! expect: after-click=Report ready: 42 ms=\d+
//! expect: waited=Job finished
//! expect: fn=\{"code":0\}
//! expect: gone=The text "Job finished" did not go away within 50 ms
//! expect: idle=Report ready: 42
//! expect: poll=third
//! expect: poll-timeout=cua\.waitFor: the condition was not met within 100 ms
//! expect: five-role-reads-ms=\d+
var t0 = Date.now();
await tab.getByRole("button", { name: "Load report" }).click();
nodeRepl.write("after-click=" + await tab.locator("#report").getText({ emit: false }) + " ms=" + (Date.now() - t0));
await tab.getByRole("button", { name: "Start job" }).click();
nodeRepl.write("waited=" + await tab.waitForText(/Job (finished|failed)/));
await tab.getByRole("button", { name: "Start job" }).click();
nodeRepl.write("fn=" + JSON.stringify(await tab.waitForFunction(() => window.jobDone, { timeoutMs: 5000 })));
await tab.waitForText("Job finished", { gone: true, timeout: 50 }).catch(e => nodeRepl.write("gone=" + e.message));
await tab.reload();
await tab.getByRole("button", { name: "Load report" }).click();
await tab.waitForNetworkIdle();
nodeRepl.write("idle=" + await tab.evaluate(() => document.getElementById("report").textContent));
var n = 0;
nodeRepl.write("poll=" + await cua.waitFor(() => ++n >= 3 && "third", { intervalMs: 20 }));
await cua.waitFor(() => false, { timeoutMs: 100, intervalMs: 20 }).catch(e => nodeRepl.write("poll-timeout=" + e.message));
await tab.getScreenshot({ target: tab.locator("#services") });
await tab.click([20, 20]);
var before = Date.now();
for (let i = 0; i < 5; i++) await tab.getByRole("button", { name: "Pay invoice" }).isVisible();
nodeRepl.write("five-role-reads-ms=" + (Date.now() - before));
await tab.goto(base + "/form.html");
