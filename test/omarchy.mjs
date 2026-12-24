// Opt-in desktop smoke test. The only target is our own temporary GTK dialog.
import assert from "node:assert/strict";
import { spawn } from "node:child_process";
import { once } from "node:events";
import { setTimeout as delay } from "node:timers/promises";
import { isHyprland } from "../src/apps/wayland.mjs";
import { clients } from "../src/backends/hyprland.mjs";
import { createRuntime } from "../src/server.mjs";

assert.ok(isHyprland, "Run in an Omarchy desktop session.");
assert.ok(!(await clients()).some(w => w.class === "zenity"), "Close other Zenity dialogs first.");
const title = `claude-cua test ${process.pid}`;
const dialog = spawn("zenity", ["--entry", "--title", title, "--text", "Test value", "--timeout", "15"], {
  env: { ...process.env, LC_ALL: "C.UTF-8" },
});
const closed = once(dialog, "close");
let output = "";
dialog.stdout.on("data", chunk => { output += chunk; });
const runtime = createRuntime();
try {
  for (let i = 0; i < 40; i++) {
    if ((await clients()).some(w => w.pid === dialog.pid && w.title === title)) break;
    await delay(100);
  }
  const result = await runtime.session.run(`
    var app = await cua.getApp("zenity", { emit: false });
    await app.focusWindow(${JSON.stringify(title)});
    var shot = await app.getAXStateAndScreenshot({emit:false});
    if (shot.screenshot.toString("ascii", 1, 4) !== "PNG") throw new Error("Missing PNG");
    if (!shot.state.includes("(pid ${dialog.pid})")) throw new Error("Missing AT-SPI tree");
    await app.typeText("initial");
    await app.pressKey("ctrl+a");
    await app.typeText("Omarchy");
    await app.waitForText("Value: Omarchy", {timeoutMs: 3000});
    var ok = await app.find("button OK", {emit:false});
    await app.click(ok[0].index);
  `, 12000);
  assert.equal(result.isError, false, result.content.at(-1)?.text);
  assert.equal((await closed)[0], 0);
  assert.equal(output.trim(), "Omarchy");
  console.log("Hyprland focus, screenshot, typing, shortcut, AT-SPI state and click passed.");
} finally {
  if (dialog.exitCode === null) dialog.kill();
  await runtime.close();
}
