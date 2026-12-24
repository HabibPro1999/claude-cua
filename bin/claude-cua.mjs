#!/usr/bin/env node
// claude-cua: one MCP server for desktop apps and the user's real Chrome.

import { execFile } from "node:child_process";
import { accessSync, constants, cpSync, existsSync, readFileSync, readdirSync, statSync, writeFileSync } from "node:fs";
import { mkdtemp, writeFile } from "node:fs/promises";
import { homedir, tmpdir } from "node:os";
import path from "node:path";
import { fileURLToPath } from "node:url";
import { clients } from "../src/backends/hyprland.mjs";
import { isHyprland, runDesktop } from "../src/apps/wayland.mjs";
import { BrowserBackend } from "../src/backends/browser.mjs";
import { resolveNativeRuntime } from "../src/backends/native.mjs";
import { createCallLog, formatSummary, readCallLog, summarizeCalls } from "../src/calllog.mjs";
import { createNotes } from "../src/notes.mjs";
import { createRuntime, runServer, VERSION } from "../src/server.mjs";

const ROOT = path.resolve(path.dirname(fileURLToPath(import.meta.url)), "..");
// The skill names this checkout by its usual place; install-skill writes the real one.
const SKILL_BIN = "~/projects/claude-cua/bin/claude-cua.mjs";

const HELP = `claude-cua ${VERSION}

Usage:
  claude-cua [mcp]          Run the stdio MCP server (tools: js, js_reset)
  claude-cua doctor         Check desktop support and the Chrome connection
  claude-cua js <code|->    Run JavaScript once with the cua API and print the result
  claude-cua install-skill [dir]   Copy the cua skill to ~/.claude/skills/cua (or dir)
  claude-cua notes          List the site and app notes, and where learned notes are kept
  claude-cua stats [--days N] [--json]   Summary of the logged js calls: time, output, errors, sleeping
  claude-cua version

Add it to Claude Code:
  claude mcp add --scope user cua -- claude-cua`;

async function doctor() {
  let ok = true;
  const report = (good, label, detail = "") => { if (!good) ok = false; console.log(`${good ? "✔" : "✘"} ${label}${detail ? ` — ${detail}` : ""}`); };
  const major = Number(process.versions.node.split(".")[0]);
  report(major >= 22, `Node.js ${process.versions.node}`, major >= 22 ? "" : "needs 22 or newer");

  let runtime;
  try { runtime = resolveNativeRuntime(); report(true, "Native app runtime", runtime); } catch (error) { report(false, "Native app runtime", error.message); }
  if (process.platform === "linux") {
    if (isHyprland && process.env.WAYLAND_DISPLAY) {
      try {
        const windows = await clients();
        report(true, "Hyprland / Wayland", `${windows.length} mapped windows`);
      } catch (error) { report(false, "Hyprland", error.message); }
    } else report(false, "Hyprland / Wayland", "No running Hyprland session of this user was found. Log in to the Omarchy desktop.");
    for (const [name, pkg] of [["grim", "grim"], ["wtype", "wtype"], ["wl-copy", "wl-clipboard"], ["wl-paste", "wl-clipboard"], ["xkbcli", "libxkbcommon"]]) {
      const found = (process.env.PATH || "").split(path.delimiter).some(dir => {
        try { accessSync(path.join(dir, name), constants.X_OK); return true; } catch { return false; }
      });
      report(found, name, found ? "" : `Install with omarchy pkg add ${pkg}`);
    }
    if (runtime) {
      try {
        await runDesktop(runtime, ["list-apps"]);
        report(true, "Linux accessibility runtime", "AT-SPI coverage varies by app");
      } catch (error) { report(false, "Linux accessibility runtime", error.message); }
    }
  }
  if (runtime && process.platform === "darwin") {
    const output = await new Promise(resolve => execFile(runtime, ["doctor"], { timeout: 60_000 }, (error, stdout, stderr) => resolve(`${stdout}${stderr}`.trim() || error?.message || "")));
    const granted = /accessibility=granted/.test(output) && /screenRecording=granted/.test(output);
    report(granted, "macOS permissions", granted ? output : `${output}. Approve "Open Computer Use" in System Settings → Privacy & Security → Accessibility and Screen Recording.`);
  }

  // One line per Chrome profile that has Open Browser Use. A profile that is turned off
  // is a warning, not a failure: the user may not want the agent in that profile.
  const backend = new BrowserBackend({ sessionId: `claude-cua-doctor-${process.pid}`, onEvent: () => {}, stateDir: null });
  try {
    const profiles = await backend.listProfiles();
    if (!profiles.length) report(false, "Chrome extension", "For Chrome tabs run npm i -g open-browser-use && open-browser-use setup, then install or enable the extension in Chrome. Desktop apps work independently.");
    if (profiles.length && !profiles.some(profile => profile.connected)) report(false, "Chrome extension", "installed, but no Chrome profile is connected. Open Chrome.");
    for (const profile of profiles) {
      const name = `Chrome profile ${profile.label}${profile.account ? ` (${profile.account})` : ""}`;
      if (profile.connected) report(true, name, `connected${profile.default ? " (default for new tabs)" : ""}, Open Browser Use ${profile.version ?? ""}`.trim());
      else if (!profile.enabled) console.log(`! ${name} — Open Browser Use is turned off. To use this profile, open chrome://extensions in it and turn on Open Browser Use (once).`);
      else console.log(`- ${name} — not connected: no window of this profile is open.`);
    }
  } finally {
    backend.close();
  }
  process.exitCode = ok ? 0 : 1;
}

async function runOnce(code) {
  if (code === "-") code = readFileSync(0, "utf8");
  if (code && existsSync(code) && code.endsWith(".js")) code = readFileSync(code, "utf8");
  if (!code?.trim()) throw new Error("claude-cua js expects JavaScript source, a .js file, or - for stdin");
  const runtime = createRuntime();
  try {
    const result = await runtime.session.run(code, 300_000);
    let dir;
    for (const item of result.content) {
      if (item.type === "text") console.log(item.text);
      else if (item.type === "image") {
        dir ??= await mkdtemp(path.join(tmpdir(), "claude-cua-"));
        const file = path.join(dir, `image-${Date.now()}.${item.mimeType.split("/")[1]}`);
        await writeFile(file, Buffer.from(item.data, "base64"));
        console.log(`[image saved: ${file}]`);
      }
    }
    process.exitCode = result.isError ? 1 : 0;
  } finally {
    await runtime.close();
  }
}

// Copy the skill next to Claude Code's other skills, with the path of this checkout in
// its commands. Files of the same name are replaced; nothing else is removed.
function installSkill(target = path.join(homedir(), ".claude/skills/cua")) {
  const source = path.join(ROOT, "skill/cua");
  cpSync(source, target, { recursive: true });
  const bin = path.join(ROOT, "bin/claude-cua.mjs").replace(homedir(), "~");
  let files = 0;
  const visit = dir => {
    for (const name of readdirSync(dir)) {
      const full = path.join(dir, name);
      if (statSync(full).isDirectory()) { visit(full); continue; }
      files++;
      if (!name.endsWith(".md") || bin === SKILL_BIN) continue;
      const text = readFileSync(full, "utf8");
      if (text.includes(SKILL_BIN)) writeFileSync(full, text.replaceAll(SKILL_BIN, bin));
    }
  };
  visit(target);
  console.log(`Installed the cua skill (${files} files) in ${target}. Start a new Claude Code session to load it.`);
}

function listNotes() {
  const notes = createNotes();
  const list = notes.list();
  for (const entry of list) console.log(`${entry.kind} ${entry.name} (${entry.keys.join(", ")}) [${entry.source}] ${entry.file}`);
  console.log(`${list.length ? "" : "No notes yet. "}Learned notes are kept in ${notes.userDir}${notes.enabled ? "" : " (notes are turned off: CLAUDE_CUA_NOTES=0)"}`);
}

const [command = "mcp", ...rest] = process.argv.slice(2);
try {
  if (command === "mcp") await runServer();
  else if (command === "doctor") await doctor();
  else if (command === "js") { await runOnce(rest.join(" ")); process.exit(); }
  else if (command === "install-skill") installSkill(rest[0] ? path.resolve(rest[0]) : undefined);
  else if (command === "notes") listNotes();
  else if (command === "stats") {
    const days = rest.includes("--days") ? Number(rest[rest.indexOf("--days") + 1]) || undefined : undefined;
    const { file } = createCallLog();
    const summary = summarizeCalls(readCallLog(file, { days }));
    console.log(rest.includes("--json") ? JSON.stringify(summary, null, 2) : formatSummary(summary, { days, file }));
  }
  else if (command === "version" || command === "--version" || command === "-v") console.log(VERSION);
  else console.log(HELP);
} catch (error) {
  console.error(`claude-cua: ${error.message}`);
  process.exit(1);
}
