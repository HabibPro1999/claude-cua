// What the native runtime does not give: the items inside an app's menus, and a choice
// between an app's windows. Both go through System Events with AppleScript, which works
// while the app is in the background. macOS asks once to let the calling app (the
// terminal, or the app that runs Claude Code) control the computer.

import { execFile } from "node:child_process";

const quote = text => `"${String(text).replace(/\\/g, "\\\\").replace(/"/g, "\\\"")}"`;

function explain(message) {
  if (/-1719|-25211|assistive access|not allowed to send keystrokes|-1743|Not authorized/i.test(message)) {
    return "macOS did not allow the script to control the app. The user must allow the app that runs Claude Code (the terminal) in System Settings → Privacy & Security → Accessibility, and Automation → System Events.";
  }
  if (/-1728|Can.t get/i.test(message)) return `Not found: ${message.replace(/^.*?execution error: /s, "").trim()}`;
  return message.replace(/^.*?execution error: /s, "").trim();
}

export function runAppleScript(lines, { timeoutMs = 15_000 } = {}) {
  return new Promise((resolve, reject) => {
    execFile("/usr/bin/osascript", lines.flatMap(line => ["-e", line]), { timeout: timeoutMs, maxBuffer: 4 * 1024 * 1024 }, (error, stdout, stderr) => {
      if (error) reject(new Error(explain(String(stderr || error.message))));
      else resolve(stdout.replace(/\n$/, ""));
    });
  });
}

/** How System Events finds the app: by the name its menu bar shows, or by bundle id. */
export function processRef({ name, bundleId }) {
  return bundleId ? `(first application process whose bundle identifier is ${quote(bundleId)})` : `(first application process whose name is ${quote(name)})`;
}

// "View" → the View menu; "View", "Zoom" → the Zoom item in it; further names go into submenus.
function menuRef(path) {
  return path.slice(1).reduce((ref, item) => `menu item ${quote(item)} of menu 1 of ${ref}`, `menu bar item ${quote(path[0])} of menu bar 1`);
}

// A list of names as lines; a separator has no name and becomes "-".
const namesOf = (process, list) => runAppleScript([
  `tell application "System Events" to tell ${process}`,
  `set found to ${list}`,
  "end tell",
  "set out to {}",
  "repeat with entry in found",
  "set value to contents of entry",
  "if value is missing value then",
  "set end of out to \"-\"",
  "else",
  "set end of out to (value as text)",
  "end if",
  "end repeat",
  "set AppleScript's text item delimiters to linefeed",
  "return out as text",
]).then(text => (text ? text.split("\n") : []));

/** Names in the menu bar (no path), in a menu, or in a submenu. */
export function menuItems(process, path = []) {
  return namesOf(process, path.length ? `name of every menu item of menu 1 of ${menuRef(path)}` : "name of every menu bar item of menu bar 1");
}

const plain = name => String(name).replace(/(…|\.\.\.)\s*$/, "").trim().toLowerCase();

/** The name in `names` that `wanted` means: exact, then without "…" and case, then the only one that starts with it. */
export function pickName(names, wanted) {
  const real = names.filter(name => name !== "-");
  if (real.includes(wanted)) return wanted;
  const same = real.filter(name => plain(name) === plain(wanted));
  if (same.length === 1) return same[0];
  const starts = real.filter(name => plain(name).startsWith(plain(wanted)));
  return starts.length === 1 ? starts[0] : null;
}

/** Click a menu item by its path, for example ["View", "Scientific"]. Returns the names as the app spells them. */
export async function clickMenu(process, path) {
  const resolved = [];
  for (const wanted of path) {
    const names = await menuItems(process, resolved);
    const name = pickName(names, wanted);
    if (name === null) throw new Error(`No ${resolved.length ? `item ${JSON.stringify(wanted)} in the menu ${resolved.join(" > ")}` : `menu ${JSON.stringify(wanted)}`}. It has: ${names.filter(entry => entry !== "-").join(", ") || "(nothing)"}`);
    resolved.push(name);
  }
  const ref = menuRef(resolved);
  const enabled = await runAppleScript([`tell application "System Events" to tell ${process} to return enabled of ${ref}`]);
  if (enabled === "false") throw new Error(`The menu item ${resolved.join(" > ")} is disabled right now.`);
  await runAppleScript([`tell application "System Events" to tell ${process} to click ${ref}`]);
  return resolved;
}

export function windowNames(process) {
  return namesOf(process, "name of every window");
}

/** Bring one window of the app in front of its other windows, by a part of its title. */
export async function raiseWindow(process, title) {
  const names = await windowNames(process);
  const name = pickName(names, title) ?? names.find(entry => entry.toLowerCase().includes(String(title).toLowerCase()));
  if (!name) throw new Error(`No window ${JSON.stringify(title)}. Windows: ${names.map(entry => JSON.stringify(entry)).join(", ") || "(none)"}`);
  await runAppleScript([`tell application "System Events" to tell ${process} to perform action "AXRaise" of (first window whose name is ${quote(name)})`]);
  return name;
}
