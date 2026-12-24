// AT-SPI supplies element actions. Hyprland knows which actual window they
// belong to, including apps which expose no accessibility tree at all.
//
// The user keeps working: a window that does not have the focus gets element actions
// (AT-SPI), keys (Hyprland's send_shortcut) and captures (grim -T) where it is, also on a
// workspace that is not shown. Only the pointer and the clipboard need the focus.
import { setTimeout as delay } from "node:timers/promises";
import { NativeBackend } from "./native.mjs";
import { toolText } from "../apps/app.mjs";
import { createKeymap } from "../apps/keymap.mjs";
import { elementPoint, fieldAccess, scrollWith } from "../apps/tree.mjs";
import { hyprlandSocket, runDesktop, withWaylandClipboard } from "../apps/wayland.mjs";

export async function clients(run = runDesktop) {
  const list = JSON.parse(await run("hyprctl", ["-j", "clients"]));
  return list.filter(w => w.mapped && w.class && /^0x[\da-f]+$/i.test(w.address))
    .sort((a, b) => a.focusHistoryID - b.focusHistoryID);
}

const textResult = text => ({ content: [{ type: "text", text }] });
const modifiers = { control: "ctrl", ctrl: "ctrl", cmd: "ctrl", command: "ctrl", shift: "shift", alt: "alt", option: "alt", super: "logo", meta: "logo" };
const keyNames = {
  enter: "Return", esc: "Escape", arrowleft: "Left", arrowright: "Right", arrowup: "Up", arrowdown: "Down",
  pageup: "Page_Up", pagedown: "Page_Down", del: "Delete", ",": "comma", ".": "period", "/": "slash",
  "-": "minus", "=": "equal", "[": "bracketleft", "]": "bracketright", ";": "semicolon", "'": "apostrophe",
  "\\": "backslash", "`": "grave",
};

// Key names that a window without focus can be sent. Hyprland answers "ok" to a name it does
// not know and sends nothing, so other names are refused here.
const namedKeys = new Map([
  "Return", "Escape", "Tab", "BackSpace", "Delete", "Insert", "Home", "End", "Page_Up", "Page_Down", "Left", "Right", "Up", "Down", "space", "Menu", "Print", "Pause", "KP_Enter",
  ...Array.from({ length: 12 }, (_, i) => `F${i + 1}`),
].map(name => [name.toLowerCase(), name]));
const characters = { plus: "+", comma: ",", period: ".", slash: "/", minus: "-", equal: "=", bracketleft: "[", bracketright: "]", semicolon: ";", apostrophe: "'", backslash: "\\", grave: "`" };
const hyprModifiers = { ctrl: "CTRL", shift: "SHIFT", alt: "ALT", logo: "SUPER" };
const BATCH = 50;

function parseKey(chord) {
  const parts = String(chord).trim().replace(/(^|\+)\+$/, "$1plus").split("+");
  const key = parts.pop().toLowerCase();
  if (!key) throw new Error("Expected a key name, for example ctrl+a or Return.");
  const mods = parts.map(part => {
    const name = Object.hasOwn(modifiers, part.toLowerCase()) ? modifiers[part.toLowerCase()] : undefined;
    if (!name) throw new Error(`Unknown modifier ${part}. Use ctrl, shift, alt or super.`);
    return name;
  });
  return { mods, symbol: Object.hasOwn(keyNames, key) ? keyNames[key] : key };
}

// The modifiers are released by hand: wtype leaves that to the end of its virtual keyboard,
// which Chromium does not notice. Text typed after "ctrl+a" then ran as ctrl shortcuts, and
// a "w" in it closed the window.
export function waylandKey(chord) {
  const { mods, symbol } = parseKey(chord);
  return [...mods.flatMap(name => ["-M", name]), "-k", symbol, ...mods.flatMap(name => ["-m", name])];
}

function point(window, x, y) {
  if (![x, y].every(Number.isFinite) || x < 0 || y < 0 || x >= window.size[0] || y >= window.size[1]) {
    throw new Error("Point outside the window. Use [x, y] from a fresh app.getScreenshot().");
  }
  return [window.at[0] + Math.floor(x), window.at[1] + Math.floor(y)];
}

// Chromium names a window differently for AT-SPI: "Page - Google Chrome" becomes
// "Page - Audio playing - Google Chrome - Profile name". Such a name counts only when no
// other window of the process fits it as well.
function isTitleOf(name, window, others) {
  if (name === undefined || name === window.title) return name === window.title;
  const fits = ({ title }) => {
    const cut = title.lastIndexOf(" - ");
    if (cut < 1 || !name.startsWith(title.slice(0, cut))) return false;
    const rest = name.slice(cut), app = title.slice(cut), at = rest.lastIndexOf(app);
    return at >= 0 && (at === 0 || rest.startsWith(" - ")) && /^( - |$)/.test(rest.slice(at + app.length));
  };
  return fits(window) && !others.some(other => other.pid === window.pid && other.title.length >= window.title.length && fits(other));
}

export class HyprlandBackend {
  #observed = new Map();

  #guard = null;
  #drawn = new Set(); // addresses of hidden windows that Hyprland was asked to keep drawing

  constructor(native = new NativeBackend(), run = runDesktop, send = hyprlandSocket) {
    this.native = native;
    this.run = run;
    this.send = send;
    this.keysFor = createKeymap(run);
  }

  async #dispatch(expression) {
    const result = String(await this.run("hyprctl", ["dispatch", expression])).trim();
    if (result !== "ok") throw new Error(`Hyprland dispatch failed: ${result}`);
  }

  async #active() {
    return JSON.parse(await this.run("hyprctl", ["-j", "activewindow"]));
  }

  #hasFocus(window, active) {
    return active.address === window.address && active.pid === window.pid && active.visible !== false;
  }

  async #requireFocus(window, why = "The pointer is the user's own") {
    const active = await this.#active();
    if (!this.#hasFocus(window, active)) {
      throw new Error(`Target window is not focused. ${why}, so this needs the focus: call app.focusWindow(title), then observe again. Without the focus, app.click(index), app.setValue(index, value), app.scroll(index, direction), app.typeText(text), app.pressKey(key) and app.getScreenshot() work.`);
    }
    return active;
  }

  // ---- a window without focus ----

  // Send keys to one window. Hyprland gives it the keyboard for each key and takes it back.
  async #sendKeys(window, active, keys) {
    if (window.xwayland && active.xwayland) throw new Error("Hyprland cannot send keys to an X11 window while another X11 window has the focus. Call app.focusWindow(title) first.");
    for (let i = 0; i < keys.length; i += BATCH) {
      const batch = keys.slice(i, i + BATCH);
      const reply = await this.send(`[[BATCH]]${batch.map(({ mods, key }) => `dispatch hl.dsp.send_shortcut({ mods = "${mods.join(" ")}", key = "${key}", window = "address:${window.address}" })`).join(";")}`);
      const answers = reply.split("\n").map(line => line.trim()).filter(Boolean);
      if (answers.length !== batch.length || answers.some(answer => answer !== "ok")) {
        throw new Error(`Hyprland did not take the keys: ${answers.find(answer => answer !== "ok") ?? "no complete answer"}. ${i + answers.findIndex(answer => answer !== "ok") > 0 ? "A part may have been typed: read the state." : ""}`.trim());
      }
    }
  }

  async #textKeys(text) {
    const lines = text.replace(/\r\n?/g, "\n");
    const known = await this.keysFor(lines.replace(/[\n\t]/g, ""));
    return [...lines].map(char => (char === "\n" ? { mods: [], key: "Return" } : char === "\t" ? { mods: [], key: "Tab" } : { mods: known.get(char).mods, key: `code:${known.get(char).code}` }));
  }

  async #chordKey(chord) {
    const { mods: names, symbol } = parseKey(chord);
    const mods = names.map(name => hyprModifiers[name]);
    const named = namedKeys.get(symbol.toLowerCase());
    if (named) return { mods, key: named };
    const char = characters[symbol] ?? symbol;
    if ([...char].length !== 1) throw new Error(`Unknown key ${JSON.stringify(symbol)}. Use a character or one of: ${[...namedKeys.values()].join(", ")}.`);
    const { code, mods: own } = (await this.keysFor(char)).get(char);
    // On a layout with digits on shift (French), a shortcut such as ctrl+1 is still the bare key.
    return { mods: [...new Set([...mods, ...(mods.length && /\d/.test(char) ? [] : own)])], key: `code:${code}` };
  }

  // A dialog that an action opens takes the focus. When the user was in another window,
  // give it back, so that what they are typing does not land in the dialog, and put the
  // dialog on the workspace of the window it belongs to.
  #keepFocus(target, active) {
    this.#guard?.abort();
    if (!active.address || active.pid === target.pid) return;
    const guard = new AbortController();
    this.#guard = guard;
    void (async () => {
      for (let i = 0; i < 8; i++) {
        await delay(120, undefined, { ref: false });
        if (guard.signal.aborted) return;
        const now = await this.#active();
        if (now.address === active.address || !now.address) continue;
        if (now.pid !== target.pid || guard.signal.aborted) return;
        if (now.address !== target.address && now.workspace?.name !== target.workspace?.name) {
          await this.#dispatch(`hl.dsp.window.move({ workspace = ${JSON.stringify(target.workspace.name)}, follow = false, window = "address:${now.address}" })`).catch(() => {});
        }
        await this.#dispatch(`hl.dsp.focus({ window = "address:${active.address}" })`);
        return;
      }
    })().catch(() => {});
  }

  async #isShown(window) {
    const monitors = JSON.parse(await this.run("hyprctl", ["-j", "monitors"]));
    return monitors.some(monitor => [monitor.activeWorkspace?.name, monitor.specialWorkspace?.name].includes(window.workspace?.name));
  }

  // A window on a workspace that is not shown gets no frames: a web page in it stands still,
  // and its tree and picture are those of an earlier moment. Ask Hyprland to keep drawing it
  // (until it closes), and have it draw once more before it is read: a capture does that.
  async #refresh(window) {
    if (await this.#isShown(window)) return;
    if (!this.#drawn.has(window.address)) {
      await this.#dispatch(`hl.dsp.window.set_prop({ prop = "render_unfocused", value = "1", window = "address:${window.address}" })`);
      this.#drawn.add(window.address);
    }
    if (window.stableId) await this.run("grim", ["-s", "0.1", "-t", "ppm", "-T", String(window.stableId), "/dev/null"]);
    await delay(80);
  }

  async #capture(window) {
    if (!window.stableId) await this.#requireFocus(window, "This Hyprland cannot capture a covered window");
    return this.run("grim", ["-s", "1", "-T", String(window.stableId), "-"]);
  }

  // ---- elements ----

  async #native(window, name, args, timeoutMs) {
    const result = await this.native.request("tools/call", { name, arguments: { ...args, app: String(window.pid) } }, timeoutMs);
    return { result, failed: result?.isError ? toolText(result) || `${name} failed` : null };
  }

  async #scroll(observed, target, focused, active, args, timeoutMs) {
    const pages = Math.max(0.1, Number(args.pages) || 1);
    const how = scrollWith(observed.state, args.element_index, args.direction);
    if (how?.action) {
      for (let i = 0; i < Math.max(1, Math.round(pages)); i++) {
        const { failed } = await this.#native(target, "perform_secondary_action", { element_index: String(how.index), action: how.action }, timeoutMs);
        if (failed) throw new Error(failed);
      }
      return textResult("ok");
    }
    if (how) {
      const back = args.direction === "up" || args.direction === "left";
      const at = observed.scrolled.get(how.index) ?? how.value;
      const wanted = Math.max(0, at + (back ? -1 : 1) * pages * how.page * 0.85);
      const { failed } = await this.#native(target, "set_value", { element_index: String(how.index), value: String(Math.round(wanted)) }, timeoutMs);
      // The bar stops at its end: "the control reads 232 (its range is 0 to 232; …)".
      const reads = /the control reads (-?[\d.]+) \(its range/.exec(failed ?? "")?.[1];
      if (failed && reads === undefined) throw new Error(failed);
      observed.scrolled.set(how.index, reads === undefined ? wanted : Number(reads));
      return textResult("ok");
    }
    if (args.direction === "left" || args.direction === "right") throw new Error("Nothing there scrolls sideways through accessibility. Use app.pressKey() with the arrow keys.");
    // No tree element scrolls: the page keys do, in whatever the app has focused.
    const key = args.direction === "up" ? "Page_Up" : "Page_Down";
    for (let i = 0; i < Math.max(1, Math.round(pages)); i++) {
      if (focused) await this.run("wtype", [...waylandKey(key), "-s", "25"]);
      else await this.#sendKeys(target, active, [{ mods: [], key }]);
    }
    return textResult("ok");
  }

  // Put the focus of a Chromium or Electron app in a text field.
  async #focusField(target, index, timeoutMs) {
    const { failed } = await this.#native(target, "perform_secondary_action", { element_index: String(index), action: "activate" }, timeoutMs);
    if (failed) throw new Error(failed);
    await delay(60);
  }

  // Replace the text of such a field, which takes no value through accessibility. A new line
  // is shift+Return: a plain Return sends the message in a chat composer.
  async #retype(target, focused, active, { element_index: index, value }, timeoutMs) {
    const lines = String(value).replace(/\r\n?/g, "\n").split("\n");
    const texts = focused ? [] : await Promise.all(lines.map(line => this.#textKeys(line))); // refuses before the old text is gone
    await this.#focusField(target, index, timeoutMs);
    const press = async chord => (focused ? this.run("wtype", [...waylandKey(chord), "-s", "25"]) : this.#sendKeys(target, active, [await this.#chordKey(chord)]));
    await press("ctrl+a");
    await press("BackSpace");
    for (let i = 0; i < lines.length; i++) {
      if (i > 0) await press("shift+Return");
      if (!lines[i]) continue;
      if (focused) await this.run("wtype", ["-"], lines[i]);
      else await this.#sendKeys(target, active, texts[i]);
    }
    return textResult("ok");
  }

  async #clickElement(observed, target, focused, args, timeoutMs) {
    const plain = (args.click_count ?? 1) === 1 && (args.mouse_button ?? "left") === "left";
    const field = fieldAccess(observed.state, args.element_index);
    if (plain && field === "focus") { await this.#focusField(target, args.element_index, timeoutMs); return textResult("ok"); }
    if (plain && field === "value" && !focused) throw new Error("This field cannot be clicked in a window without focus. app.setValue(index, text) fills it where it is; app.focusWindow(title) allows a click.");
    if (plain) {
      const { result, failed } = await this.#native(target, "click", { element_index: args.element_index, click_method: "accessibility" }, timeoutMs);
      if (!failed) return result;
      // Some controls have no press action (a GTK 4 check box): use the pointer on them.
      if (!/could not click|no AT-SPI press/i.test(failed)) throw new Error(failed);
    }
    const why = plain ? "This control cannot be pressed through accessibility" : "Other buttons and multiple clicks use the pointer";
    const active = focused ? await this.#requireFocus(target) : await this.#requireFocus(target, `${why} (the keyboard may reach it: app.pressKey("Tab"), then "space")`);
    const monitors = JSON.parse(await this.run("hyprctl", ["-j", "monitors"]));
    const at = elementPoint(observed.state, args.element_index, active.size, monitors.find(monitor => monitor.id === active.monitor)?.scale);
    if (!at) throw new Error(`${why}, and the app does not tell where it is on screen, or it is scrolled out of view. Scroll to it, or use [x, y] from app.getScreenshot().`);
    return this.#pointer(active, "click", { ...args, ...at });
  }

  async #pointer(window, name, args) {
    const drag = name === "drag";
    const start = drag ? point(window, args.from_x, args.from_y) : point(window, args.x, args.y);
    const end = drag && point(window, args.to_x, args.to_y);
    const button = { left: 272, right: 273, middle: 274 }[args.mouse_button ?? "left"];
    const count = args.click_count ?? 1;
    if (!Number.isInteger(button) || !Number.isInteger(count) || count < 1 || count > 3) throw new Error("Use left, middle or right and 1–3 clicks.");
    const move = ([x, y]) => this.#dispatch(`hl.dsp.cursor.move({ x = ${x}, y = ${y} })`);
    const press = state => this.#dispatch(`hl.dsp.send_key_state({ mods = "", key = "mouse:${button}", state = "${state}", window = "address:${window.address}" })`);
    await move(start);
    await delay(40);
    for (let i = 0; i < count; i++) {
      await this.#requireFocus(window);
      await press("down");
      try {
        if (drag) {
          for (let step = 1; step <= 12; step++) {
            await move(start.map((v, j) => Math.round(v + (end[j] - v) * step / 12)));
            await delay(12);
          }
        } else await delay(35);
      } finally {
        await press("up");
        // Hyprland sends the button without the end-of-event mark that apps wait for, so the
        // release would arrive with the next pointer event, whenever that is: send one.
        const [x, y] = end || start;
        await move([x + (x > window.at[0] ? -1 : 1), y]);
        await move([x, y]);
      }
    }
  }

  async #snapshot([window, ...others], args, timeoutMs) {
    if (window.focusHistoryID !== 0) await this.#refresh(window).catch(() => {});
    const binding = { address: window.address, pid: window.pid, accessible: false, state: "", scrolled: new Map() };
    this.#observed.set(args.app, binding);
    if (args.window_placement && args.window_placement !== "keep") {
      throw new Error("Hyprland uses visible windows. Use app.focusWindow(title) instead of windowPlacement.");
    }
    const result = await this.native.request("tools/call", {
      name: "get_app_state", arguments: { ...args, app: String(window.pid), include_screenshot: false },
    }, timeoutMs);
    const state = toolText(result).replace(/\n+Screenshot omitted by include_screenshot=false/, "");
    // A process can own multiple windows. Never use indices from another one.
    const title = /^Window: "(.*)", App: .*\.$/m.exec(state)?.[1];
    binding.accessible = !result.isError && state.includes(`(pid ${window.pid})`) && isTitleOf(title, window, others);
    const header = `Hyprland ${window.class} [${window.focusHistoryID === 0 ? "focused" : "background"}] ${window.size.join("x")}${others.length ? `\nOther windows of this app: ${others.slice(0, 5).map(other => JSON.stringify(other.title)).join(", ")}${others.length > 5 ? ", …" : ""}` : ""}`;
    if (result.isError && !/appNotFound/.test(state)) {
      return textResult(`${header}\nWindow: ${JSON.stringify(window.title)}\nAT-SPI failed. Run cua.doctor() or use app.getScreenshot() and coordinates.`);
    }
    if (binding.accessible) { binding.state = state; return textResult(`${header}\n${state}`); }
    return textResult(`${header}\nWindow: ${JSON.stringify(window.title)}, App: ${window.class}.\nNo matching AT-SPI tree. Use app.getScreenshot() and keys; coordinates need app.focusWindow(title).`);
  }

  async request(method, params, timeoutMs) {
    if (method !== "tools/call") return this.native.request(method, params, timeoutMs);
    const { name, arguments: args } = params;
    const all = await clients(this.run);
    if (name === "list_apps") {
      const classes = [...new Set(all.map(w => w.class))];
      return textResult(classes.map(id => `${id} — ${id} [running]`).join("\n"));
    }
    const windows = all.filter(w => w.class.toLowerCase() === args.app.toLowerCase());
    if (!windows.length) throw new Error(`No running Hyprland window for ${JSON.stringify(args.app)}. Launch the app first and use its class from cua.listApps().`);
    if (name === "windows") return windows.map(w => w.title);
    if (name === "focus_window") {
      const title = args.title.toLowerCase();
      const exact = windows.filter(w => w.title.toLowerCase() === title);
      const matches = exact.length ? exact : windows.filter(w => w.title.toLowerCase().includes(title));
      if (matches.length !== 1) throw new Error(`${matches.length} windows match ${JSON.stringify(args.title)}. Use a unique title from app.windows().`);
      const [target] = matches;
      this.#guard?.abort();
      await this.#dispatch(`hl.dsp.focus({ window = "address:${target.address}" })`);
      await delay(300);
      await this.#requireFocus(target);
      this.#observed.set(args.app, { address: target.address, pid: target.pid, accessible: false, state: "", scrolled: new Map() });
      return target.title;
    }
    if (name === "get_app_state") return this.#snapshot(windows, args, timeoutMs);

    const observed = this.#observed.get(args.app);
    const target = windows.find(w => w.address === observed?.address && w.pid === observed.pid);
    if (!target) throw new Error("The observed window is gone. Call app.getAXState() again.");
    const active = await this.#active();
    const focused = this.#hasFocus(target, active);
    if (name === "screenshot") {
      // With the focus, the region of the window, so that its menus are in the picture.
      if (!focused) await this.#refresh(target).catch(() => {});
      const bytes = focused ? await this.run("grim", ["-s", "1", "-g", `${active.at.join(",")} ${active.size.join("x")}`, "-"]) : await this.#capture(target);
      return { content: [{ type: "image", mimeType: "image/png", data: bytes.toString("base64") }] };
    }
    if (name === "drag" || (name === "click" && args.element_index === undefined)) return this.#pointer(await this.#requireFocus(target), name, args);
    if (name === "paste") {
      await this.#requireFocus(target, "A window reads the clipboard only while it has the focus");
      return withWaylandClipboard(args.text, args.format, async () => {
        await this.#requireFocus(target);
        const terminal = active.tags?.some(tag => /^terminal\*?$/.test(tag));
        await this.run("wtype", waylandKey(terminal ? "ctrl+shift+v" : "ctrl+v"));
      }, this.run);
    }
    if (!focused) this.#keepFocus(target, active);
    if (name === "press_key") return focused ? this.run("wtype", [...waylandKey(args.key), "-s", "25"]) : this.#sendKeys(target, active, [await this.#chordKey(args.key)]);
    if (name === "type_text") return focused ? this.run("wtype", ["-"], args.text) : this.#sendKeys(target, active, await this.#textKeys(args.text));
    if (!observed.accessible) throw new Error("No matching AT-SPI indices. Read app.getAXState() or use a screenshot and coordinates.");
    if (name === "scroll") return this.#scroll(observed, target, focused, active, args, timeoutMs);
    if (name === "click") return this.#clickElement(observed, target, focused, args, timeoutMs);
    if (name === "set_value" && fieldAccess(observed.state, args.element_index) === "focus") return this.#retype(target, focused, active, args, timeoutMs);
    return this.native.request(method, { name, arguments: { ...args, app: String(target.pid) } }, timeoutMs);
  }

  turnEnded() { this.native.turnEnded(); }
  close() { this.native.close(); }
}
