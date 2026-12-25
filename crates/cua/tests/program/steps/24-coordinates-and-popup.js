// What still needs coordinates (a canvas, a frame that cannot be attached) and a tab that a click opens.
//! expect: cross=message: clicked
//! expect: popup=Second Page listed=1
//! expect: none=No new tab opened within 600 ms
const png = await tab.getScreenshot({ target: tab.locator("#cross"), padding: 0, format: "png", emit: false });
const size = new DataView(png.buffer, png.byteOffset, png.byteLength);
const w = size.getUint32(16), h = size.getUint32(20);
await tab.evaluate(() => { document.getElementById("log").textContent = "reset"; });
// A click sent right after the load can come before the frame takes input: check, and click again.
let clicks = 0;
const clicked = await cua.waitFor(async () => { clicks++; await tab.click([w / 2, h / 4]); return tab.waitForText("message: clicked", { timeoutMs: 1500 }); }, { timeoutMs: 12000, intervalMs: 100 });
nodeRepl.write("cross=" + clicked);
const popup = await tab.waitForPopup(() => tab.getByRole("link", { name: /new tab/ }).click(), { emit: false });
nodeRepl.write("popup=" + await popup.title() + " listed=" + (await cua.listTabs({ url: base + "/second.html", emit: false })).length);
await popup.close();
try { await tab.waitForPopup(() => tab.getByRole("heading").click(), { timeoutMs: 600 }); } catch (e) { nodeRepl.write("none=" + e.message); }
