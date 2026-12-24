import { execFile } from "node:child_process";
import { existsSync, readdirSync, readFileSync } from "node:fs";
import { createConnection } from "node:net";
import path from "node:path";
import { setTimeout as delay } from "node:timers/promises";

const runtimeDir = env => env.XDG_RUNTIME_DIR || `/run/user/${process.getuid?.() ?? 0}`;

function processRuns(pid) {
  try { process.kill(pid, 0); return true; } catch (error) { return error.code === "EPERM"; }
}

/**
 * The user's running Hyprland session. An MCP host that was not started from the desktop
 * (a systemd service, a server that outlived a login) has no Hyprland variables, or those
 * of a session that is gone. The compositor leaves its process id and Wayland display in
 * its runtime directory, so the session can be found without them.
 * @returns {{ signature: string, display: string } | null}  null: none, or several to choose from
 */
export function findHyprlandSession(env = process.env, runs = processRuns) {
  const root = path.join(runtimeDir(env), "hypr");
  let names = [];
  try { names = readdirSync(root); } catch { return null; }
  const live = [];
  for (const signature of names) {
    try {
      const [pid, display] = readFileSync(path.join(root, signature, "hyprland.lock"), "utf8").split("\n");
      if (existsSync(path.join(root, signature, ".socket.sock")) && Number(pid) > 0 && runs(Number(pid)) && display) live.push({ signature, display: display.trim() });
    } catch { /* not an instance directory */ }
  }
  return live.find(session => session.signature === env.HYPRLAND_INSTANCE_SIGNATURE) ?? (live.length === 1 ? live[0] : null);
}

// Child processes (hyprctl, grim, wtype, wl-copy, the app runtime) and the worker thread
// read these from the environment.
export function adoptHyprlandSession(env = process.env, runs = processRuns) {
  const session = findHyprlandSession(env, runs);
  if (!session) return null;
  const moved = env.HYPRLAND_INSTANCE_SIGNATURE !== session.signature;
  env.HYPRLAND_INSTANCE_SIGNATURE = session.signature;
  if (moved || !env.WAYLAND_DISPLAY) env.WAYLAND_DISPLAY = session.display;
  env.XDG_RUNTIME_DIR ||= runtimeDir(env);
  env.XDG_CURRENT_DESKTOP ||= "Hyprland";
  return session;
}

if (process.platform === "linux") adoptHyprlandSession();

export const isHyprland = process.platform === "linux" &&
  Boolean(process.env.HYPRLAND_INSTANCE_SIGNATURE || /hyprland/i.test(process.env.XDG_CURRENT_DESKTOP));

/** One request to Hyprland's control socket. Unlike hyprctl arguments, nobody else can read it. */
export function hyprlandSocket(request, env = process.env) {
  return new Promise((resolve, reject) => {
    const socket = createConnection(path.join(runtimeDir(env), "hypr", String(env.HYPRLAND_INSTANCE_SIGNATURE), ".socket.sock"));
    let reply = "";
    socket.setEncoding("utf8");
    socket.setTimeout(10_000, () => socket.destroy(new Error("no reply")));
    socket.on("connect", () => socket.write(request));
    socket.on("data", chunk => { reply += chunk; });
    socket.on("end", () => resolve(reply));
    socket.on("error", error => reject(new Error(`Hyprland cannot be reached (${error.message}). Run claude-cua doctor.`)));
  });
}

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
