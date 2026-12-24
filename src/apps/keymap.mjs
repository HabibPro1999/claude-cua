// Which key types which character on the user's keyboard layout. Hyprland sends a window
// it does not focus only physical keys, so text for such a window is typed key by key.
// xkbcli (libxkbcommon, which Hyprland itself needs) knows every layout.

const ASCII = Array.from({ length: 95 }, (_, i) => String.fromCharCode(32 + i));
const MODIFIERS = { Shift: "SHIFT", Mod5: "MOD5", LevelThree: null };

/** The first way to type a character without a lock key, from the table that `xkbcli how-to-type` prints. */
export function parseHowToType(output) {
  for (const line of output.split("=== Access via Compose")[0].split("\n")) {
    const match = /^(\d+) +\S+ +1 .*\[(.*)\]\s*$/.exec(line);
    if (!match) continue;
    const names = match[2].trim().split(/\s+/).filter(Boolean);
    if (names.every(name => Object.hasOwn(MODIFIERS, name))) return { code: Number(match[1]), mods: names.map(name => MODIFIERS[name]).filter(Boolean) };
  }
  return null;
}

/** @param {(command: string, args: string[]) => Promise<Buffer>} run */
export function createKeymap(run) {
  const layouts = new Map(); // layout arguments → character → Promise<{ code, mods } | null>

  // Hyprland sends such keys on the first layout, whichever one is active.
  async function layoutArgs() {
    const { keyboards = [] } = JSON.parse(await run("hyprctl", ["-j", "devices"]));
    const keyboard = keyboards.find(entry => entry.main) ?? keyboards[0];
    if (!keyboard) throw new Error("Hyprland reports no keyboard.");
    const first = value => String(value ?? "").split(",")[0].trim();
    return ["--disable-compose", ...[["--rules", keyboard.rules], ["--model", keyboard.model], ["--layout", first(keyboard.layout)], ["--variant", first(keyboard.variant)], ["--options", keyboard.options]].filter(([, value]) => value).flat()];
  }

  /** @returns {Promise<Map<string, { code: number, mods: string[] }>>}  throws when the layout lacks a character */
  return async function keysFor(text) {
    const args = await layoutArgs();
    const id = args.join(" ");
    if (!layouts.has(id)) layouts.set(id, new Map());
    const known = layouts.get(id);
    const wanted = [...new Set(text)];
    // All of ASCII is looked up at once, so that the command lines do not tell what is typed.
    const missing = [...new Set([...ASCII, ...wanted])].filter(char => !known.has(char));
    for (let i = 0; i < missing.length; i += 24) {
      await Promise.all(missing.slice(i, i + 24).map(async char => {
        const code = `U+${char.codePointAt(0).toString(16).toUpperCase().padStart(4, "0")}`;
        known.set(char, parseHowToType(String(await run("xkbcli", ["how-to-type", ...args, code]))));
      }));
    }
    const lacking = wanted.filter(char => !known.get(char));
    if (lacking.length) throw new Error(`The keyboard layout has no key for ${lacking.slice(0, 5).map(char => JSON.stringify(char)).join(", ")}, so it cannot be typed into a window without focus. Use app.setValue(index, text), or app.focusWindow(title) first. Nothing was typed.`);
    return new Map(wanted.map(char => [char, known.get(char)]));
  };
}
