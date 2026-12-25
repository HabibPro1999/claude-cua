// Paste and newlines follow the focus into frames; nothing is pasted in silence.
//! expect: cross=message: typed pasted
//! expect: focused=message: typed pasted twice
//! expect: same=same
//! expect: composer="one\\ntwo" message: typed pasted twice
//! expect: nowhere=Nothing was pasted
await tab.getByLabel("Cross field").fill("");
await tab.paste(tab.getByRole("textbox", { name: "Cross field" }), "pasted");
nodeRepl.write("cross=" + await tab.waitForText("message: typed pasted"));
await tab.paste(null, " twice");
nodeRepl.write("focused=" + await tab.waitForText("message: typed pasted twice"));
await tab.paste(tab.locator("#same-field"), "same");
nodeRepl.write("same=" + await tab.locator("#same-field").inputValue());
const composer = tab.getByRole("textbox", { name: "Cross message" });
await tab.typeText(composer, "one\ntwo");
nodeRepl.write("composer=" + JSON.stringify(await composer.inputValue()) + " " + await tab.locator("#log").innerText());
await tab.evaluate(() => { document.activeElement?.blur(); });
try { await tab.paste(null, "lost"); } catch (e) { nodeRepl.write("nowhere=" + e.message); }
await tab.getByLabel("Cross field").fill("by label and keys");
