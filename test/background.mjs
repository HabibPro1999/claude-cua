// Desktop test that leaves the user alone: a temporary GTK dialog on a workspace that is
// not shown is read, filled, captured and confirmed while the user's window keeps the focus.
// Usage: node test/background.mjs   (Hyprland; needs zenity)
import assert from "node:assert/strict";
import { existsSync, mkdtempSync, readFileSync, rmSync } from "node:fs";
import { tmpdir } from "node:os";
import path from "node:path";
import { setTimeout as delay } from "node:timers/promises";
import { isHyprland, runDesktop } from "../src/apps/wayland.mjs";
import { clients } from "../src/backends/hyprland.mjs";
import { createRuntime } from "../src/server.mjs";

assert.ok(isHyprland, "Run on an Omarchy desktop.");
assert.ok(!(await clients()).some(w => w.class === "zenity"), "Close other Zenity dialogs first.");
const focus = async () => JSON.parse(await runDesktop("hyprctl", ["-j", "activewindow"])).address;
const title = `claude-cua background test ${process.pid}`;
const dir = mkdtempSync(path.join(tmpdir(), "claude-cua-background-"));
const output = path.join(dir, "output");
const before = await focus();
// The file is complete when the dialog has closed.
const command = `sh -c 'LC_ALL=C.UTF-8 zenity --entry --title "${title}" --text "Test value" --timeout 30 > ${output}.part; mv ${output}.part ${output}'`;
await runDesktop("hyprctl", ["dispatch", `hl.dsp.exec_cmd(${JSON.stringify(command)}, { workspace = "special:claude-cua-test silent" })`]);
const runtime = createRuntime();
try {
  let window;
  for (let i = 0; i < 50 && !window; i++) { await delay(100); window = (await clients()).find(w => w.title === title); }
  assert.ok(window, "The dialog did not open.");
  assert.equal(window.workspace.name, "special:claude-cua-test");
  assert.equal(await focus(), before, "Opening the dialog moved the focus; the test stops here.");
  const result = await runtime.session.run(`
    var app = await cua.getApp("zenity", { emit: false });
    var at = async query => (await app.find(query, { emit: false }))[0].index;
    var controls = await app.getAXState({ interactive: true, emit: false });
    if (!/button OK/.test(controls) || /label Test/.test(controls)) throw new Error("Unexpected controls view:\\n" + controls);
    await app.typeText("typed 1+1=2");
    await app.waitForText("typed 1+1=2", { timeoutMs: 3000 });
    await app.pressKey(["ctrl+a", "BackSpace"]);
    await app.waitForText("typed 1+1=2", { gone: true, timeoutMs: 3000 });
    await app.setValue(await at(/^\\d+ (text|entry)/), "Omarchy é");
    var shot = await app.getScreenshot({ emit: false });
    if (shot.toString("ascii", 1, 4) !== "PNG" || shot.readUInt32BE(16) !== ${window.size[0]}) throw new Error("Unexpected screenshot");
    for (const refused of [() => app.click([5, 5]), () => app.paste("x")]) {
      var error = await refused().then(() => null, reason => reason);
      if (!/not focused/.test(error?.message)) throw new Error("Pointer and clipboard must be refused");
    }
    await app.click(await at("button OK"));
  `, 25_000);
  assert.equal(result.isError, false, result.content.at(-1)?.text);
  for (let i = 0; i < 30 && !existsSync(output); i++) await delay(100);
  assert.equal(readFileSync(output, "utf8").trim(), "Omarchy é");
  assert.equal(await focus(), before, "The focus moved.");
  console.log("Background state, typing, keys, value, screenshot and click passed; the focus did not move.");
} finally {
  await runtime.close();
  const left = (await clients()).find(w => w.title === title);
  if (left) process.kill(left.pid);
  rmSync(dir, { recursive: true, force: true });
}
process.exit(0);
