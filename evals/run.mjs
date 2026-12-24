#!/usr/bin/env node
// Evals: a real Claude Code run (headless, `claude -p`) does small tasks on the local
// test pages and in Calculator, with this checkout's server. Each task is graded from
// the answer, and measured from the server's call log: js calls, seconds, characters
// printed, errors, sleeps.
//
//   node evals/run.mjs [--only id,id] [--model <name>] [--no-apps] [--show]
//
// It needs Chrome with the Open Browser Use extension connected, and it spends model
// tokens: about one short conversation per task.

import { execFile, spawn } from "node:child_process";
import { mkdirSync, mkdtempSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import { readFile } from "node:fs/promises";
import { createServer } from "node:http";
import { tmpdir } from "node:os";
import path from "node:path";
import { fileURLToPath } from "node:url";

const ROOT = path.resolve(path.dirname(fileURLToPath(import.meta.url)), "..");
const FIXTURES = path.join(ROOT, "test/fixtures");
const args = process.argv.slice(2);
const option = name => (args.includes(name) ? args[args.indexOf(name) + 1] : undefined);
const only = option("--only")?.split(",");
const model = option("--model");
const show = args.includes("--show");
const withApps = process.platform === "darwin" && !args.includes("--no-apps");

const site = createServer(async (request, response) => {
  const url = new URL(request.url, "http://x");
  if (url.pathname === "/slow") {
    await new Promise(resolve => setTimeout(resolve, Number(url.searchParams.get("ms")) || 500));
    return response.writeHead(200, { "content-type": "application/json" }).end(JSON.stringify({ value: 42 }));
  }
  let body;
  try { body = await readFile(path.join(FIXTURES, path.basename(url.pathname) || "form.html")); } catch { return response.writeHead(404).end("not found"); }
  response.writeHead(200, { "content-type": "text/html; charset=utf-8" }).end(body);
});
await new Promise(resolve => site.listen(0, "127.0.0.1", resolve));
const BASE = `http://127.0.0.1:${site.address().port}`;
// Claude Code can end a server before it closes its tabs. The runs share one session
// record directory, so each run cleans up after the one before, and a last session
// cleans up after the last run.
const STATE = mkdtempSync(path.join(tmpdir(), "claude-cua-eval-sessions-"));

// A task: what the user says, and what a right answer contains. `budget` is the number
// of js calls a good run needs at most; more is reported, not failed.
const TASKS = [
  {
    id: "read-table",
    prompt: `In Chrome, open ${BASE}/data.html. How many services does the Services table list, and which of them are not Live? Give their names.`,
    check: answer => /\b30\b/.test(answer) && ["svc-7", "svc-14", "svc-21", "svc-28"].every(name => answer.includes(name)) && !/svc-(8|15|22)\b/.test(answer),
    budget: 2,
  },
  {
    id: "wait-for-job",
    prompt: `Open ${BASE}/data.html in Chrome, press "Start job", and tell me the exact text the page shows for the job once it is done.`,
    check: answer => /Job finished/i.test(answer),
    budget: 2,
  },
  {
    id: "fill-form",
    prompt: `Open ${BASE}/form.html in Chrome. Set the email to eval@example.com and the plan to Team, then save. This is a local test page, so go ahead without asking. What does the status line say afterwards?`,
    check: answer => /Saved eval@example\.com plan=team/i.test(answer),
    budget: 2,
  },
  {
    id: "cross-origin-frame",
    prompt: `Open ${BASE}/frames.html in Chrome. The page embeds a frame titled "Other origin". Type "hello eval" into the field inside that frame and tell me the message the page shows. Then press the button inside that frame and tell me the message again.`,
    check: answer => /typed hello eval/i.test(answer) && /message: clicked|clicked/i.test(answer),
    budget: 3,
  },
  {
    id: "shadow-dom",
    prompt: `Open ${BASE}/frames.html in Chrome. Type "deep" into the field labelled "Shadow field", then press "Shadow button". Tell me what the line that starts with "shadow:" says after each of the two steps.`,
    check: answer => /shadow: deep/i.test(answer) && /shadow: clicked/i.test(answer),
    budget: 3,
  },
  {
    id: "network-response",
    prompt: `Open ${BASE}/data.html in Chrome and press "Load report". Which URL did the page request for the report, and what was the JSON body of the response?`,
    check: answer => /\/slow\?ms=900/.test(answer) && /"?value"?\s*:\s*42/.test(answer),
    budget: 3,
  },
  {
    id: "app-menu",
    apps: true,
    prompt: "In the Calculator app on this Mac, list every item of the View menu. Then switch Calculator to Scientific with that menu, confirm that a Sine button is there, and switch back to Basic.",
    check: answer => /Programmer/.test(answer) && /RPN/i.test(answer) && /sine/i.test(answer),
    budget: 4,
  },
];

function runClaude(prompt, { mcpConfig, cwd }) {
  const argv = ["-p", prompt, "--output-format", "json", "--mcp-config", mcpConfig, "--strict-mcp-config",
    "--allowedTools", "mcp__cua__js", "mcp__cua__js_reset", "Skill", "Read", "Glob", "Grep", ...(model ? ["--model", model] : [])];
  return new Promise(resolve => {
    const child = spawn("claude", argv, { cwd, stdio: ["ignore", "pipe", "pipe"], env: { ...process.env } });
    let stdout = "";
    let stderr = "";
    child.stdout.on("data", chunk => { stdout += chunk; });
    child.stderr.on("data", chunk => { stderr += chunk; });
    const timer = setTimeout(() => child.kill("SIGTERM"), 420_000);
    child.on("close", code => {
      clearTimeout(timer);
      let parsed = null;
      try { parsed = JSON.parse(stdout); } catch { /* not JSON: a crash or a timeout */ }
      resolve({ code, parsed, stderr: stderr.slice(-600), stdout: stdout.slice(-600) });
    });
  });
}

const results = [];
const started = Date.now();
for (const task of TASKS) {
  if (only && !only.includes(task.id)) continue;
  if (task.apps && !withApps) continue;
  const work = mkdtempSync(path.join(tmpdir(), "claude-cua-eval-"));
  mkdirSync(path.join(work, "cwd"));
  const mcpConfig = path.join(work, "mcp.json");
  writeFileSync(mcpConfig, JSON.stringify({ mcpServers: { cua: {
    command: process.execPath, args: [path.join(ROOT, "bin/claude-cua.mjs"), "mcp"],
    env: { CLAUDE_CUA_LOG_DIR: path.join(work, "log"), CLAUDE_CUA_LOG_CODE: "1", CLAUDE_CUA_NOTES_DIR: path.join(work, "notes"), CLAUDE_CUA_STATE_DIR: STATE },
  } } }));
  const t0 = Date.now();
  const run = await runClaude(task.prompt, { mcpConfig, cwd: path.join(work, "cwd") });
  const seconds = (Date.now() - t0) / 1000;
  let calls = [];
  try { calls = readFileSync(path.join(work, "log/calls.jsonl"), "utf8").trim().split("\n").map(line => JSON.parse(line)); } catch { /* the model made no js call */ }
  const answer = String(run.parsed?.result ?? "");
  const sum = key => calls.reduce((total, call) => total + (call[key] ?? 0), 0);
  const result = {
    id: task.id, pass: Boolean(run.parsed) && !run.parsed.is_error && Boolean(task.check(answer)), seconds: Math.round(seconds),
    turns: run.parsed?.num_turns, costUsd: run.parsed?.total_cost_usd, jsCalls: calls.length, budget: task.budget,
    jsSeconds: Math.round(sum("ms") / 100) / 10, outChars: sum("outChars"), images: sum("images"), errors: calls.filter(call => call.error !== undefined).length,
    sleeps: sum("sleeps"), evaluates: sum("evaluates"), coordClicks: sum("coordClicks"), answer: answer.slice(0, 1500),
    ...(run.parsed ? {} : { failure: `claude exited with ${run.code}: ${run.stderr || run.stdout}` }),
    calls: calls.map(call => ({ ms: call.ms, outChars: call.outChars, error: call.error, code: call.code })),
  };
  results.push(result);
  console.log(`${result.pass ? "✔" : "✘"} ${task.id}  ${result.seconds} s, ${result.turns ?? "?"} turns, ${result.jsCalls} js calls (budget ${task.budget}), ${result.outChars} chars printed, ${result.errors} errors, ${result.sleeps} sleeps, ${result.evaluates} evaluates${result.costUsd ? `, $${result.costUsd.toFixed(3)}` : ""}`);
  if (!result.pass || show) console.log(`${result.failure ? `  ${result.failure}\n` : ""}  answer: ${answer.replace(/\s+/g, " ").slice(0, 600)}`);
  if (show) for (const call of calls) console.log(`  js (${call.ms} ms, ${call.outChars} chars${call.error ? `, ${call.error}` : ""}): ${String(call.code).replace(/\s+/g, " ").slice(0, 400)}`);
  rmSync(work, { recursive: true, force: true });
}

await new Promise(resolve => execFile(process.execPath, [path.join(ROOT, "bin/claude-cua.mjs"), "js",
  'var last = await cua.createBrowserTab("chrome", "about:blank", { emit: false }); await cua.sleep(3000); await last.close();'],
  { env: { ...process.env, CLAUDE_CUA_STATE_DIR: STATE, CLAUDE_CUA_LOG: "0", CLAUDE_CUA_NOTES: "0" }, timeout: 60_000 }, resolve));
rmSync(STATE, { recursive: true, force: true });
site.close();
site.closeAllConnections();
if (results.some(result => result.id === "app-menu")) execFile("osascript", ["-e", 'tell application "Calculator" to quit'], () => {});

const passed = results.filter(result => result.pass).length;
const total = key => results.reduce((sum, result) => sum + (result[key] ?? 0), 0);
console.log(`\n${passed}/${results.length} passed in ${Math.round((Date.now() - started) / 1000)} s; ${total("jsCalls")} js calls (budget ${total("budget")}), ${total("outChars")} characters printed, ${total("errors")} errors, ${total("sleeps")} sleeps, ${total("evaluates")} evaluates${total("costUsd") ? `, $${total("costUsd").toFixed(2)}` : ""}`);
const out = path.join(ROOT, "evals/results");
mkdirSync(out, { recursive: true });
const file = path.join(out, `${new Date().toISOString().replace(/[:.]/g, "-").slice(0, 19)}.json`);
writeFileSync(file, JSON.stringify({ date: new Date().toISOString(), model: model ?? "default", results }, null, 2));
console.log(`Results: ${file}`);
process.exit(passed === results.length ? 0 : 1);
