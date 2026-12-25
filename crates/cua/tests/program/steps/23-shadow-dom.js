//! expect: css=1
//! expect: label=shadow: deep value
//! expect: click=shadow: clicked
nodeRepl.write("css=" + await tab.locator("button.shadow-button").count());
await tab.getByLabel("Shadow field").fill("deep");
await tab.locator("input.shadow-input").type(" value");
nodeRepl.write("label=" + await tab.locator("#shadow-log").innerText());
await tab.locator("#host").locator("button").click();
nodeRepl.write("click=" + await tab.locator("#shadow-log").innerText());
