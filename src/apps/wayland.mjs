import { execFile } from "node:child_process";
import { setTimeout as delay } from "node:timers/promises";

export const isHyprland = process.platform === "linux" &&
  Boolean(process.env.HYPRLAND_INSTANCE_SIGNATURE || /hyprland/i.test(process.env.XDG_CURRENT_DESKTOP));

export function runDesktop(command, args, input) {
  return new Promise((resolve, reject) => {
    const child = execFile(command, args, { encoding: "buffer", timeout: 10000, maxBuffer: 32 * 1024 * 1024 }, (error, stdout, stderr) => {
      if (!error) return resolve(stdout);
      reject(new Error(`${command} failed: ${stderr.toString().trim() || error.message}. Run claude-cua doctor.`));
    });
    // wl-copy forks the clipboard owner. Its inherited pipes otherwise keep
    // execFile waiting until another application takes over the clipboard.
    if (command === "wl-copy") child.once("exit", code => {
      if (code === 0) { child.stdout.destroy(); child.stderr.destroy(); }
    });
    child.stdin.on("error", reject);
    child.stdin.end(input);
  });
}

const TEXT = "text/plain;charset=utf-8";
const emptyClipboard = error => /nothing is copied|no selection/i.test(error.message);

export async function readWaylandText(run = runDesktop) {
  try {
    return String(await run("wl-paste", ["--no-newline", "--type", "text"]));
  } catch (error) {
    if (emptyClipboard(error)) return "";
    throw error;
  }
}

export const writeWaylandText = (text, run = runDesktop) => run("wl-copy", ["--type", TEXT], text);

// wl-copy can restore one representation, including binary data. Leave rich
// selections untouched if restoring only one type would lose information.
export async function withWaylandClipboard(text, format, sendPaste, run = runDesktop) {
  let types = [];
  try {
    types = String(await run("wl-paste", ["--list-types"])).trim().split("\n").filter(Boolean);
  } catch (error) {
    if (!emptyClipboard(error)) throw error;
  }
  const plain = types.every(type => /^(text\/plain(;.*)?|UTF8_STRING|TEXT|STRING)$/i.test(type));
  if (!plain && types.length > 1) throw new Error("Clipboard has multiple formats. Use app.typeText() to leave it intact.");
  const previous = plain && types.includes(TEXT) ? TEXT : types[0];
  const read = type => run("wl-paste", ["--no-newline", "--type", type]);
  const saved = previous && await read(previous);
  const type = format === "html" ? "text/html" : TEXT;
  await run("wl-copy", ["--type", type], text);
  try {
    await sendPaste();
    await delay(350);
  } finally {
    // If the user copied something else, leave the new selection alone.
    const current = await read(type).catch(() => null);
    if (current?.equals(Buffer.from(text))) {
      if (previous) await run("wl-copy", ["--type", previous], saved);
      else await run("wl-copy", ["--clear"]);
    }
  }
}
