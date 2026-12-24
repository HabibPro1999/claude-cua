// Key chords ("ctrl+shift+a", "Return", "cmd+v", "KP_0") to CDP Input.dispatchKeyEvent params.
// Names follow xdotool where it matters, with common aliases accepted.

const MODIFIER_BITS = { alt: 1, ctrl: 2, meta: 4, shift: 8 };
const MODIFIER_ALIASES = {
  alt: "alt", option: "alt", opt: "alt",
  ctrl: "ctrl", control: "ctrl",
  meta: "meta", cmd: "meta", command: "meta", super: "meta", win: "meta",
  shift: "shift",
};

const NAMED = {
  return: ["Enter", "Enter", 13, "\r"], enter: ["Enter", "Enter", 13, "\r"], kp_enter: ["Enter", "NumpadEnter", 13, "\r"],
  tab: ["Tab", "Tab", 9], escape: ["Escape", "Escape", 27], esc: ["Escape", "Escape", 27],
  backspace: ["Backspace", "Backspace", 8], delete: ["Delete", "Delete", 46], del: ["Delete", "Delete", 46],
  insert: ["Insert", "Insert", 45], space: [" ", "Space", 32, " "],
  up: ["ArrowUp", "ArrowUp", 38], down: ["ArrowDown", "ArrowDown", 40], left: ["ArrowLeft", "ArrowLeft", 37], right: ["ArrowRight", "ArrowRight", 39],
  arrowup: ["ArrowUp", "ArrowUp", 38], arrowdown: ["ArrowDown", "ArrowDown", 40], arrowleft: ["ArrowLeft", "ArrowLeft", 37], arrowright: ["ArrowRight", "ArrowRight", 39],
  home: ["Home", "Home", 36], end: ["End", "End", 35],
  page_up: ["PageUp", "PageUp", 33], pageup: ["PageUp", "PageUp", 33], prior: ["PageUp", "PageUp", 33],
  page_down: ["PageDown", "PageDown", 34], pagedown: ["PageDown", "PageDown", 34], next: ["PageDown", "PageDown", 34],
};

const PUNCTUATION = {
  "-": ["Minus", 189, "_"], "=": ["Equal", 187, "+"], "[": ["BracketLeft", 219, "{"], "]": ["BracketRight", 221, "}"],
  "\\": ["Backslash", 220, "|"], ";": ["Semicolon", 186, ":"], "'": ["Quote", 222, "\""], ",": ["Comma", 188, "<"],
  ".": ["Period", 190, ">"], "/": ["Slash", 191, "?"], "`": ["Backquote", 192, "~"],
};

// macOS Chrome ignores synthetic Cmd shortcuts unless the editing command is named.
const MAC_COMMANDS = { a: "selectAll", c: "copy", x: "cut", v: "paste", z: "undo" };

function keyFor(name, shift) {
  const lower = name.toLowerCase();
  if (NAMED[lower]) {
    const [key, code, keyCode, text] = NAMED[lower];
    return { key, code, keyCode, text };
  }
  const fn = /^f([1-9]|1[0-2])$/i.exec(name);
  if (fn) return { key: `F${fn[1]}`, code: `F${fn[1]}`, keyCode: 111 + Number(fn[1]) };
  const keypad = /^kp_(\d)$/i.exec(name);
  if (keypad) return { key: keypad[1], code: `Numpad${keypad[1]}`, keyCode: 96 + Number(keypad[1]), text: keypad[1] };
  if (name.length === 1) {
    if (/[a-z]/i.test(name)) {
      const upper = name.toUpperCase();
      const key = shift || name !== name.toLowerCase() ? upper : name.toLowerCase();
      return { key, code: `Key${upper}`, keyCode: upper.charCodeAt(0), text: key };
    }
    if (/\d/.test(name)) return { key: name, code: `Digit${name}`, keyCode: 48 + Number(name), text: name };
    if (PUNCTUATION[name]) {
      const [code, keyCode, shifted] = PUNCTUATION[name];
      const key = shift ? shifted : name;
      return { key, code, keyCode, text: key };
    }
    return { key: name, code: "", keyCode: 0, text: name };
  }
  throw new Error(`Unknown key "${name}". Use names like Return, Tab, Escape, BackSpace, Delete, Up, Down, Left, Right, Home, End, Page_Up, Page_Down, space, F1-F12, KP_0-KP_9, or a single character.`);
}

/**
 * Parse one chord such as "ctrl+shift+Tab" into keyDown/keyUp params.
 * @param {string} chord
 * @param {{ mac?: boolean }} [options]
 */
export function parseChord(chord, { mac = process.platform === "darwin" } = {}) {
  if (typeof chord !== "string" || !chord.trim()) throw new Error("pressKey expects a key such as \"Return\" or \"ctrl+a\"");
  // "ctrl++" means ctrl and the plus key.
  const parts = chord.trim().replace(/\+\+$/, "+plus").split("+").map(part => (part === "plus" ? "+" : part));
  const keyName = parts.pop();
  let modifiers = 0;
  for (const part of parts) {
    const modifier = MODIFIER_ALIASES[part.toLowerCase()];
    if (!modifier) throw new Error(`Unknown modifier "${part}" in "${chord}". Use ctrl, shift, alt/option, or cmd/super/meta.`);
    modifiers |= MODIFIER_BITS[modifier];
  }
  const shift = (modifiers & MODIFIER_BITS.shift) !== 0;
  const key = keyFor(keyName, shift);
  // Text is only produced when no command modifier is held.
  const text = modifiers & (MODIFIER_BITS.ctrl | MODIFIER_BITS.meta | MODIFIER_BITS.alt) ? undefined : key.text;
  const commands = [];
  if (mac && modifiers & MODIFIER_BITS.meta && keyName.length === 1) {
    const lower = keyName.toLowerCase();
    if (lower === "z" && shift) commands.push("redo");
    else if (MAC_COMMANDS[lower]) commands.push(MAC_COMMANDS[lower]);
  }
  const base = { modifiers, key: key.key, code: key.code, windowsVirtualKeyCode: key.keyCode, nativeVirtualKeyCode: key.keyCode };
  return {
    down: { ...base, type: text ? "keyDown" : "rawKeyDown", ...(text ? { text, unmodifiedText: text } : {}), ...(commands.length ? { commands } : {}) },
    up: { ...base, type: "keyUp" },
  };
}

export const MODIFIERS = MODIFIER_BITS;

/** Modifier bitmask for click options such as { key: "shift" } or { key: "cmd+shift" }. */
export function modifierMask(chord) {
  if (!chord) return 0;
  let mask = 0;
  for (const part of String(chord).split("+")) {
    const modifier = MODIFIER_ALIASES[part.trim().toLowerCase()];
    if (!modifier) throw new Error(`click key option accepts modifiers only (ctrl, shift, alt, cmd), got "${part}"`);
    mask |= MODIFIER_BITS[modifier];
  }
  return mask;
}
