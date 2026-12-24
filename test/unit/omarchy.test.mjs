import assert from "node:assert/strict";
import { mkdirSync, mkdtempSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import path from "node:path";
import { test } from "node:test";
import { HyprlandBackend, waylandKey } from "../../src/backends/hyprland.mjs";
import { browserRoots } from "../../src/backends/profiles.mjs";
import { parseListApps, toolText } from "../../src/apps/app.mjs";
import { adoptHyprlandSession, readWaylandText, withWaylandClipboard } from "../../src/apps/wayland.mjs";

function fixture() {
  const editor = { class: "plain", mapped: true, title: "Report", pid: 13, address: "0xabc", at: [-600, 50], size: [500, 400], focusHistoryID: 0 };
  const other = { ...editor, title: "Report copy", address: "0xdef", focusHistoryID: 1 };
  const state = { active: editor, windows: [other, editor], title: editor.title, actions: [], commands: [] };
  const native = {
    async request(method, params) {
      state.actions.push(params);
      return { content: [{ type: "text", text: `App=plain (pid 13)\nWindow: "${state.title}", App: plain.\n  1 button Save` }] };
    },
  };
  const backend = new HyprlandBackend(native, async (program, args, input) => {
    state.commands.push([program, args, input]);
    if (program === "hyprctl" && args[0] === "-j") return Buffer.from(JSON.stringify(args[1] === "clients" ? state.windows : state.active));
    return Buffer.from(program === "grim" ? "png" : "ok");
  });
  state.call = (name, args = {}) => backend.request("tools/call", { name, arguments: { app: "plain", ...args } });
  return state;
}

test("Hyprland lists mapped classes, sorts by focus and refuses ambiguous titles", async () => {
  const f = fixture();
  f.windows.push({ ...f.active, mapped: false, class: "hidden" });
  assert.deepEqual(parseListApps(toolText(await f.call("list_apps"))), [{ id: "plain", displayName: "plain", isRunning: true }]);
  assert.deepEqual(await f.call("windows"), ["Report", "Report copy"]);
  await assert.rejects(f.call("focus_window", { title: "rep" }), /2 windows match/);
  await assert.rejects(f.call("get_app_state", { app: "closed" }), /cua.listApps/);
  assert.equal(await f.call("focus_window", { title: "report" }), "Report");
  assert.match(f.commands.find(([, args]) => args[0] === "dispatch")[1][1], /address:0xabc/);
});

test("AT-SPI actions use the window PID and never reuse another window's tree", async () => {
  const f = fixture();
  assert.match(toolText(await f.call("get_app_state")), /button Save/);
  await f.call("click", { element_index: "1" });
  assert.deepEqual(f.actions[1].arguments, { app: "13", element_index: "1", click_method: "accessibility" });
  f.title = "Other document";
  assert.match(toolText(await f.call("get_app_state")), /No matching AT-SPI/);
  await assert.rejects(f.call("set_value", { element_index: "1" }), /No matching AT-SPI/);
  await f.call("type_text", { text: "--literal" });
  assert.deepEqual(f.commands.at(-1), ["wtype", ["-"], "--literal"]);
});

test("no input or capture when focus changes, even within the same app", async () => {
  const f = fixture();
  await f.call("get_app_state");
  f.active = f.windows[0];
  for (const name of ["press_key", "type_text", "screenshot", "click", "paste"]) {
    await assert.rejects(f.call(name), /not focused/);
  }
  f.windows.pop();
  await assert.rejects(f.call("type_text"), /window is gone/);
  assert.ok(f.commands.every(([program, args]) => program === "hyprctl" && args[0] === "-j"));
});

test("grim and Hyprland use the same logical coordinates, including negative monitor origins", async () => {
  const f = fixture();
  await f.call("get_app_state");
  assert.equal((await f.call("screenshot")).content[0].data, Buffer.from("png").toString("base64"));
  assert.deepEqual(f.commands.at(-1)[1], ["-s", "1", "-g", "-600,50 500x400", "-"]);
  await assert.rejects(f.call("click", { x: 500, y: 30 }), /outside/);
  await assert.rejects(f.call("drag", { from_x: 1, from_y: 1, to_x: -1, to_y: 0 }), /outside/);
  await f.call("click", { x: 30, y: 20, mouse_button: "right" });
  const dispatch = f.commands.filter(([, args]) => args[0] === "dispatch").map(([, args]) => args[1]);
  assert.match(dispatch[0], /x = -570, y = 70/);
  assert.match(dispatch[1], /mouse:273.*down.*address:0xabc/);
  assert.match(dispatch[2], /mouse:273.*up.*address:0xabc/);
});

test("wtype accepts Linux chords and maps Cmd to Ctrl while keeping Super separate", () => {
  assert.deepEqual(waylandKey("cmd+,"), ["-M", "ctrl", "-k", "comma"]);
  assert.deepEqual(waylandKey("Super+ArrowUp"), ["-M", "logo", "-k", "Up"]);
  assert.deepEqual(waylandKey("ctrl+shift+V"), ["-M", "ctrl", "-M", "shift", "-k", "v"]);
  assert.deepEqual(waylandKey("ctrl++"), ["-M", "ctrl", "-k", "plus"]);
  assert.throws(() => waylandKey("oops+v"), /Unknown modifier/);
});

test("Wayland paste restores binary data on failure and leaves complex selections alone", async () => {
  const saved = Buffer.from([255, 0, 1]);
  let selection = saved;
  let types = "image/png\n";
  const run = async (program, args, input) => {
    if (args[0] === "--list-types") return Buffer.from(types);
    if (program === "wl-copy") selection = Buffer.from(input);
    return selection;
  };
  await assert.rejects(withWaylandClipboard("x\n", "text", async () => {
    assert.equal(await readWaylandText(run), "x\n");
    throw new Error("lost focus");
  }, run), /lost focus/);
  assert.deepEqual(selection, saved);
  types = "text/html\ntext/plain\n";
  await assert.rejects(withWaylandClipboard("x", "text", assert.fail, run), /multiple formats/);
  assert.deepEqual(selection, saved);
  types = "text/plain\n";
  await withWaylandClipboard("x", "text", async () => { selection = Buffer.from("new copy"); }, run);
  assert.equal(String(selection), "new copy");
});

test("Linux profile discovery honors XDG and Chrome directories", { skip: process.platform !== "linux" }, () => {
  const roots = browserRoots("/home/test", { XDG_CONFIG_HOME: "/custom" });
  assert.ok(roots.some(p => p.root === "/custom/chromium"));
  assert.ok(roots.some(p => p.root === "/custom/google-chrome-beta"));
  assert.equal(browserRoots("/home/test", { CHROME_USER_DATA_DIR: "/data" })[0].root, "/data");
});

test("a host outside the desktop session finds the running Hyprland, and never guesses between two", t => {
  const runtime = mkdtempSync(path.join(tmpdir(), "cua-hypr-"));
  t.after(() => rmSync(runtime, { recursive: true, force: true }));
  const instance = (name, pid, socket = true) => {
    mkdirSync(path.join(runtime, "hypr", name), { recursive: true });
    writeFileSync(path.join(runtime, "hypr", name, "hyprland.lock"), `${pid}\nwayland-${pid}\n`);
    if (socket) writeFileSync(path.join(runtime, "hypr", name, ".socket.sock"), "");
  };
  const running = new Set([7, 8]);
  const adopt = env => { const full = { XDG_RUNTIME_DIR: runtime, ...env }; adoptHyprlandSession(full, pid => running.has(pid)); return [full.HYPRLAND_INSTANCE_SIGNATURE, full.WAYLAND_DISPLAY]; };
  assert.deepEqual(adopt({}), [undefined, undefined]);
  instance("crashed", 5);
  instance("starting", 8, false);
  instance("live", 7);
  assert.deepEqual(adopt({}), ["live", "wayland-7"]);
  // Variables of a login that is over are replaced; those of the running one are kept.
  assert.deepEqual(adopt({ HYPRLAND_INSTANCE_SIGNATURE: "crashed", WAYLAND_DISPLAY: "wayland-5" }), ["live", "wayland-7"]);
  assert.deepEqual(adopt({ HYPRLAND_INSTANCE_SIGNATURE: "live", WAYLAND_DISPLAY: "wayland-9" }), ["live", "wayland-9"]);
  instance("nested", 8);
  assert.deepEqual(adopt({}), [undefined, undefined]);
  assert.deepEqual(adopt({ HYPRLAND_INSTANCE_SIGNATURE: "nested" }), ["nested", "wayland-8"]);
});
