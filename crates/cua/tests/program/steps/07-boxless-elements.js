// An <option> of a closed select and a display: none element have no box to click.
//! expect: option=team changes=\d+
//! expect: hidden=hidden action ran
//! expect: hover=ok
await tab.click(await tab.getByRole("option", { name: "Team" }).index({ visible: false }));
nodeRepl.write("option=" + await tab.getByLabel("Plan").inputValue() + " changes=" + await tab.evaluate(() => window.planChanges));
await tab.click(await tab.locator("#hidden-action").index({ visible: false }));
nodeRepl.write("hidden=" + await tab.getByRole("status").innerText());
try { await tab.hover(await tab.getByRole("option", { name: "Pro" }).index({ visible: false })); nodeRepl.write("hover=ok"); } catch (e) { nodeRepl.write("hover=" + e.message); }
