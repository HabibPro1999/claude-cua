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
  const editor = { class: "plain", mapped: true, title: "Report", pid: 13, address: "0xabc", at: [-600, 50], size: [500, 400], focusHistoryID: 0, stableId: "a1", workspace: { name: "2" } };
  const other = { ...editor, title: "Report copy", address: "0xdef", focusHistoryID: 1, stableId: "a2" };
  const state = { active: editor, windows: [other, editor], title: editor.title, tree: "  1 button Save", refuses: {}, shown: "2", actions: [], commands: [], sent: [] };
  const native = {
    async request(method, params) {
      state.actions.push(params);
      const refusal = state.refuses[params.name]?.(params.arguments);
      if (refusal) return { isError: true, content: [{ type: "text", text: refusal }] };
      return { content: [{ type: "text", text: `App=plain (pid 13)\nWindow: "${state.title}", App: plain.\n${state.tree}` }] };
    },
  };
  const backend = new HyprlandBackend(native, async (program, args, input) => {
    state.commands.push([program, args, input]);
    if (program === "hyprctl" && args[0] === "-j") {
      return Buffer.from(JSON.stringify({ clients: state.windows, activewindow: state.active, monitors: [{ activeWorkspace: { name: state.shown } }], devices: { keyboards: [{ main: true, layout: "fr,us", variant: "" }] } }[args[1]]));
    }
    // A French keyboard: "a" is a key, "1" needs shift, "@" AltGr, and there is no "中".
    if (program === "xkbcli") {
      const row = { "U+0061": "24 AD01 1 French 1 [ ]", "U+0031": "10 AE01 1 French 2 [ Shift ]", "U+0040": "19 AE10 1 French 3 [ Mod5 LevelThree ]" }[args.at(-1)];
      return Buffer.from(`KEYCODE  KEY NAME  LAYOUT\n${row ?? "24 AD01 1 French 2 [ Lock ]"}\n\n=== Access via Compose sequences ===\n`);
    }
    return Buffer.from(program === "grim" ? "png" : "ok");
  }, async request => {
    const keys = [...request.matchAll(/mods = "([^"]*)", key = "([^"]*)", window = "address:(0x\w+)"/g)].map(([, mods, key, window]) => [mods, key, window]);
    state.sent.push(...keys);
    return keys.map(() => "ok").join("\n\n\n");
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
  assert.deepEqual(f.actions[1].arguments, { element_index: "1", click_method: "accessibility", app: "13" });
  f.title = "Other document";
  assert.match(toolText(await f.call("get_app_state")), /No matching AT-SPI/);
  await assert.rejects(f.call("set_value", { element_index: "1" }), /No matching AT-SPI/);
  await f.call("type_text", { text: "--literal" });
  assert.deepEqual(f.commands.at(-1), ["wtype", ["-"], "--literal"]);
});

test("a Chromium window is recognized by the longer name it gives AT-SPI, another one is not", async () => {
  const f = fixture();
  const reads = async (title, name, other = "Mail - Google Chrome") => {
    f.windows[1].title = title; f.windows[0].title = other; f.title = name;
    return /button Save/.test(toolText(await f.call("get_app_state")));
  };
  assert.ok(await reads("Inbox - Google Chrome", "Inbox - Google Chrome"));
  assert.ok(await reads("Inbox - Google Chrome", "Inbox - Google Chrome - Sam Doe"));
  assert.ok(await reads("Inbox - Google Chrome", "Inbox - Audio playing - Google Chrome - Sam - Doe"));
  assert.ok(await reads("Inbox - Drafts - Google Chrome", "Inbox - Drafts - Google Chrome - Sam", "Inbox - Google Chrome"));
  assert.ok(!await reads("Inbox - Google Chrome", "Mail - Google Chrome - Sam"));
  assert.ok(!await reads("Inbox - Google Chrome", "Inbox 2 - Google Chrome - Sam"));
  assert.ok(!await reads("Inbox - Google Chrome", "Inbox - Drafts - Google Chrome - Sam", "Inbox - Drafts - Google Chrome"));
  assert.ok(!await reads("Inbox - Google Chrome", "Inbox - Google Chrome - Sam", "Inbox - Google Chrome"));
  assert.ok(!await reads("Report", "Report - copy"));
});

test("a window that lost the focus gets keys and captures itself; pointer and clipboard are refused", async () => {
  const f = fixture();
  await f.call("get_app_state");
  f.active = f.windows[0]; // the same app's other window
  await f.call("type_text", { text: "a1@\n" });
  await f.call("press_key", { key: "ctrl+a" });
  await f.call("press_key", { key: "ctrl+1" });
  await f.call("press_key", { key: "shift+F5" });
  assert.deepEqual(f.sent, [["", "code:24", "0xabc"], ["SHIFT", "code:10", "0xabc"], ["MOD5", "code:19", "0xabc"], ["", "Return", "0xabc"], ["CTRL", "code:24", "0xabc"], ["CTRL", "code:10", "0xabc"], ["SHIFT", "F5", "0xabc"]]);
  await f.call("screenshot");
  assert.deepEqual(f.commands.at(-1), ["grim", ["-s", "1", "-T", "a1", "-"], undefined]);
  // Nothing is typed when a part of it cannot be.
  await assert.rejects(f.call("type_text", { text: "a中" }), /no key for "中"/);
  await assert.rejects(f.call("press_key", { key: "nosuchkey" }), /Unknown key/);
  assert.equal(f.sent.length, 7);
  await assert.rejects(f.call("click", { x: 1, y: 1 }), /not focused/);
  await assert.rejects(f.call("drag", { from_x: 1, from_y: 1, to_x: 2, to_y: 2 }), /not focused/);
  await assert.rejects(f.call("paste", { text: "x", format: "text" }), /not focused.*clipboard/);
  assert.ok(f.commands.every(([program, args]) => program !== "wtype" && program !== "wl-copy" && args[0] !== "dispatch"));
  // The characters typed are not on any command line.
  assert.ok(f.commands.filter(([program]) => program === "xkbcli").length >= 95);
  f.windows.pop();
  await assert.rejects(f.call("type_text", { text: "a" }), /window is gone/);
});

test("a window on a workspace that is not shown is kept drawing, and drawn again before it is read", async () => {
  const f = fixture();
  f.shown = "1";
  f.active = { address: "0x1", pid: 99 };
  f.windows[1].focusHistoryID = 1;
  f.windows[0].focusHistoryID = 2;
  await f.call("get_app_state");
  await f.call("get_app_state");
  const count = pattern => f.commands.filter(([, args]) => pattern.test(args.join(" "))).length;
  assert.equal(count(/render_unfocused.*0xabc/), 1);
  assert.equal(count(/-T a1 \/dev\/null/), 2);
});

test("text fields: Chromium's get the focus and are typed into, GTK's are set where they are", async () => {
  const f = fixture();
  f.tree = "\t0 frame Report Secondary Actions: doDefault, showContextMenu\n\t\t4 entry Message Secondary Actions: activate, showContextMenu";
  await f.call("get_app_state");
  f.active = { address: "0x1", pid: 99 };
  await f.call("set_value", { element_index: "4", value: "a\na" });
  assert.deepEqual(f.actions.at(-1), { name: "perform_secondary_action", arguments: { element_index: "4", action: "activate", app: "13" } });
  // A new line in a composer must not send the message.
  assert.deepEqual(f.sent.map(([mods, key]) => `${mods}+${key}`), ["CTRL+code:24", "+BackSpace", "+code:24", "SHIFT+Return", "+code:24"]);
  await assert.rejects(f.call("set_value", { element_index: "4", value: "中" }), /Nothing was typed/);
  assert.equal(f.sent.length, 5);
  f.tree = "\t0 frame Report\n\t\t4 text Name Secondary Actions: activate";
  await f.call("get_app_state");
  await f.call("set_value", { element_index: "4", value: "中" });
  assert.equal(f.actions.at(-1).name, "set_value");
  await assert.rejects(f.call("click", { element_index: "4" }), /app\.setValue/);
});

test("scroll uses the element's own action, or the scroll bar of its pane and stops at its end", async () => {
  const f = fixture();
  f.tree = "\t0 frame Report\n\t\t1 scroll pane  Frame: {x: 0, y: 0, width: 300, height: 100}\n\t\t\t2 label Row\n\t\t\t3 scroll bar  Value: 0 Frame: {x: 290, y: 0, width: 10, height: 100}\n\t\t4 section  Secondary Actions: click, scrollDown, scrollUp\n\t\t\t5 static Log";
  f.refuses.set_value = ({ value }) => (Number(value) > 120 ? "set_value could not verify 170: the control reads 120 (its range is 0 to 120; it clamps)" : null);
  await f.call("get_app_state");
  await f.call("scroll", { element_index: "2", direction: "down", pages: 1 });
  await f.call("scroll", { element_index: "2", direction: "down", pages: 1 });
  await f.call("scroll", { element_index: "2", direction: "up", pages: 1 });
  assert.deepEqual(f.actions.slice(1).map(action => action.arguments.value), ["85", "170", "35"]);
  await f.call("scroll", { element_index: "5", direction: "down", pages: 2 });
  assert.deepEqual(f.actions.slice(-2).map(action => [action.arguments.element_index, action.arguments.action]), [["4", "scrollDown"], ["4", "scrollDown"]]);
});

test("a control without a press action is clicked with the pointer, where it shows, and only with the focus", async () => {
  const f = fixture();
  f.tree = "\t0 frame Report Frame: {x: 0, y: 0, width: 500, height: 400}\n\t\t1 check box Accept Frame: {x: 10, y: 20, width: 40, height: 20}\n\t\t2 scroll pane  Frame: {x: 0, y: 50, width: 500, height: 100}\n\t\t\t3 check box Hidden Frame: {x: 0, y: 300, width: 40, height: 20}";
  f.refuses.click = () => "click_method 'accessibility' could not click the requested element: it offers no AT-SPI press (nothing was sent)";
  await f.call("get_app_state");
  await f.call("click", { element_index: "1" });
  assert.match(f.commands.filter(([, args]) => args[0] === "dispatch")[0][1][1], /x = -570, y = 80/);
  await assert.rejects(f.call("click", { element_index: "3" }), /scrolled out of view/);
  f.active = { address: "0x1", pid: 99 };
  await assert.rejects(f.call("click", { element_index: "1" }), /not focused.*cannot be pressed through accessibility/);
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
  // Without a pointer event after it, the app does not see the release.
  assert.deepEqual(dispatch.slice(3), ["hl.dsp.cursor.move({ x = -571, y = 70 })", "hl.dsp.cursor.move({ x = -570, y = 70 })"]);
});

test("wtype accepts Linux chords and maps Cmd to Ctrl while keeping Super separate", () => {
  assert.deepEqual(waylandKey("cmd+,"), ["-M", "ctrl", "-k", "comma", "-m", "ctrl"]);
  assert.deepEqual(waylandKey("Super+ArrowUp"), ["-M", "logo", "-k", "Up", "-m", "logo"]);
  assert.deepEqual(waylandKey("ctrl+shift+V"), ["-M", "ctrl", "-M", "shift", "-k", "v", "-m", "ctrl", "-m", "shift"]);
  assert.deepEqual(waylandKey("ctrl++"), ["-M", "ctrl", "-k", "plus", "-m", "ctrl"]);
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
