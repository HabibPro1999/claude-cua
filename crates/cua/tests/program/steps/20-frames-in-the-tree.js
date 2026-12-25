// Frames are part of the tree: a same-origin frame, and a frame of another site
// (another process, reached through a child session of the tab's debugger).
//! expect: \[\d+\] Iframe "Same origin"\n\s+\[\d+\] button "Same button"\n\s+\[\d+\] paragraph: Inside the same-origin frame
//! expect: \[\d+\] Iframe "Other origin"\n\s+\[\d+\] button "Cross button"\n\s+\[\d+\] textbox "Cross field"
//! expect: same=1
//! expect: cross=message: clicked
//! expect: label=message: typed by label
//! expect: keys=message: typed by label and keys
//! expect: counts=1,1,1,1
//! expect: scoped=by label and keys
//! expect: ---text(?s:.*)Same clicked\n+Inside the same-origin frame(?s:.*)\[frame: Other origin\]\nCross button\n\[end of frame\](?s:.*)---frame\nCross button\n---controls
//! expect: ---controls(?s:.*)button "Same clicked"(?s:.*)button "Cross button"(?s:.*)textbox "Cross field"
//! expect: box=400,60,true,true
//! expect: shot=6\.67
//! reject: frame content not shown
//! reject: RootWebArea "Inner"
await tab.goto(base + "/frames.html");
await tab.getAXState({ disableDiffing: true });
await tab.getByRole("button", { name: "Same button" }).click();
nodeRepl.write("same=" + await tab.getByRole("button", { name: "Same clicked" }).count());
await tab.getByRole("button", { name: "Cross button" }).click();
nodeRepl.write("cross=" + await tab.waitForText("message: clicked"));
await tab.getByLabel("Cross field").fill("by label");
nodeRepl.write("label=" + await tab.waitForText("message: typed by label"));
await tab.typeText(tab.getByRole("textbox", { name: "Cross field" }), " and keys");
nodeRepl.write("keys=" + await tab.waitForText("message: typed by label and keys"));
nodeRepl.write("counts=" + [await tab.getByText("Inside the same-origin frame").count(), await tab.getByText("Cross button").count(), await tab.locator("input[aria-label]").count(), await tab.locator("#same").locator("button").count()].join(","));
nodeRepl.write("scoped=" + await tab.locator("#cross").getByRole("textbox", { name: "Cross field" }).inputValue());
nodeRepl.write("---text\n" + await tab.getText({ emit: false }));
nodeRepl.write("---frame\n" + await tab.getText(tab.locator("#cross"), { emit: false }));
nodeRepl.write("---controls\n" + await tab.getAXState({ interactive: true, viewport: true, emit: false }));
const box = await tab.getByRole("button", { name: "Cross button" }).boundingBox();
nodeRepl.write("box=" + [box.width, box.height, box.x > 400, box.y > 0].join(","));
const png = await tab.getScreenshot({ target: tab.getByRole("button", { name: "Cross button" }), padding: 0, format: "png", emit: false });
const view = new DataView(png.buffer, png.byteOffset);
nodeRepl.write("shot=" + (view.getUint32(16) / view.getUint32(20)).toFixed(2));
await tab.waitForText("Cross button");
