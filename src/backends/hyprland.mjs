// AT-SPI supplies element actions. Hyprland knows which actual window they
// belong to, including apps which expose no accessibility tree at all.
import { setTimeout as delay } from "node:timers/promises";
import { NativeBackend } from "./native.mjs";
import { toolText } from "../apps/app.mjs";
import { runDesktop, withWaylandClipboard } from "../apps/wayland.mjs";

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

export function waylandKey(chord) {
  const parts = String(chord).trim().replace(/(^|\+)\+$/, "$1plus").split("+");
  const key = parts.pop().toLowerCase();
  if (!key) throw new Error("Expected a key name, for example ctrl+a or Return.");
  const args = parts.flatMap(part => {
    const name = modifiers[part.toLowerCase()];
    if (typeof name !== "string") throw new Error(`Unknown modifier ${part}. Use ctrl, shift, alt or super.`);
    return ["-M", name];
  });
  const symbol = Object.hasOwn(keyNames, key) ? keyNames[key] : key;
  return [...args, "-k", symbol];
}

function point(window, x, y) {
  if (![x, y].every(Number.isFinite) || x < 0 || y < 0 || x >= window.size[0] || y >= window.size[1]) {
    throw new Error("Point outside the window. Use [x, y] from a fresh app.getScreenshot().");
  }
  return [window.at[0] + Math.floor(x), window.at[1] + Math.floor(y)];
}

export class HyprlandBackend {
  #observed = new Map();

  constructor(native = new NativeBackend(), run = runDesktop) {
    this.native = native;
    this.run = run;
  }

  async #dispatch(expression) {
    const result = String(await this.run("hyprctl", ["dispatch", expression])).trim();
    if (result !== "ok") throw new Error(`Hyprland dispatch failed: ${result}`);
  }

  async #requireFocus(window) {
    const active = JSON.parse(await this.run("hyprctl", ["-j", "activewindow"]));
    if (active.address !== window.address || active.pid !== window.pid || active.visible === false) {
      throw new Error("Target window is not focused. Check app.windows(), call app.focusWindow(title), then observe again.");
    }
    return active;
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
      } finally { await press("up"); }
    }
  }

  async #snapshot(window, args, timeoutMs) {
    const binding = { address: window.address, pid: window.pid, accessible: false };
    this.#observed.set(args.app, binding);
    if (args.window_placement && args.window_placement !== "keep") {
      throw new Error("Hyprland uses visible windows. Use app.focusWindow(title) instead of windowPlacement.");
    }
    const result = await this.native.request("tools/call", {
      name: "get_app_state", arguments: { ...args, app: String(window.pid) },
    }, timeoutMs);
    const state = toolText(result);
    // A process can own multiple windows. Never use indices from another one.
    const title = /^Window: "(.*)", App: .*\.$/m.exec(state)?.[1];
    binding.accessible = !result.isError && state.includes(`(pid ${window.pid})`) && title === window.title;
    const header = `Hyprland ${window.class} [${window.focusHistoryID === 0 ? "focused" : "background"}] ${window.size.join("x")}`;
    if (result.isError && !/appNotFound/.test(state)) {
      return textResult(`${header}\nWindow: ${JSON.stringify(window.title)}\nAT-SPI failed. Run cua.doctor() or use app.getScreenshot() and coordinates.`);
    }
    if (binding.accessible) return textResult(`${header}\n${state}`);
    return textResult(`${header}\nWindow: ${JSON.stringify(window.title)}, App: ${window.class}.\nNo matching AT-SPI tree. Focus this window and use app.getScreenshot(), coordinates or keys.`);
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
      await this.#dispatch(`hl.dsp.focus({ window = "address:${target.address}" })`);
      await delay(300);
      await this.#requireFocus(target);
      this.#observed.set(args.app, { address: target.address, pid: target.pid, accessible: false });
      return target.title;
    }
    if (name === "get_app_state") return this.#snapshot(windows[0], args, timeoutMs);

    const observed = this.#observed.get(args.app);
    const target = windows.find(w => w.address === observed?.address && w.pid === observed.pid);
    if (!target) throw new Error("The observed window is gone. Call app.getAXState() again.");
    const active = await this.#requireFocus(target);
    if (name === "screenshot") {
      const geometry = `${active.at.join(",")} ${active.size.join("x")}`;
      const bytes = await this.run("grim", ["-s", "1", "-g", geometry, "-"]);
      return { content: [{ type: "image", mimeType: "image/png", data: bytes.toString("base64") }] };
    }
    if (name === "press_key") return this.run("wtype", [...waylandKey(args.key), "-s", "25"]);
    if (name === "type_text") return this.run("wtype", ["-"], args.text);
    if (name === "paste") {
      return withWaylandClipboard(args.text, args.format, async () => {
        await this.#requireFocus(target);
        const terminal = active.tags?.some(tag => /^terminal\*?$/.test(tag));
        await this.run("wtype", waylandKey(terminal ? "ctrl+shift+v" : "ctrl+v"));
      }, this.run);
    }
    if (name === "drag" || (name === "click" && args.element_index === undefined)) {
      return this.#pointer(active, name, args);
    }
    if (!observed.accessible) throw new Error("No matching AT-SPI indices. Read app.getAXState() or use a screenshot and coordinates.");
    if (name === "click" && (args.click_count > 1 || (args.mouse_button && args.mouse_button !== "left"))) {
      throw new Error("For multiple clicks or other buttons, use [x, y] from app.getScreenshot().");
    }
    const action = { ...args, app: String(active.pid) };
    if (name === "click") action.click_method = "accessibility";
    return this.native.request(method, { name, arguments: action }, timeoutMs);
  }

  turnEnded() { this.native.turnEnded(); }
  close() { this.native.close(); }
}
