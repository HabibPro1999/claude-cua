// One line per js call in a local file, so that "performant" can be measured: how long
// calls take, how much they print, how often they fail, and how much of the time is
// sleeping. A line holds numbers and names only: no code and no page content, unless
// CLAUDE_CUA_LOG_CODE=1 asks for the code (the evals use that).

import { appendFileSync, mkdirSync, readFileSync, renameSync, statSync } from "node:fs";
import { homedir } from "node:os";
import path from "node:path";

const MAX_LOG_BYTES = 5 * 1024 * 1024;
const count = (text, pattern) => (text.match(pattern) ?? []).length;

export function defaultLogDir(env = process.env) {
  return env.CLAUDE_CUA_LOG_DIR || path.join(env.XDG_CONFIG_HOME || path.join(homedir(), ".config"), "claude-cua", "log");
}

/** What one call looked like, from its code and its result. */
export function describeCall({ code = "", result, ms, timeoutMs, session, withCode = false, now = new Date() }) {
  const content = result?.content ?? [];
  const text = content.filter(item => item.type === "text").map(item => item.text).join("\n");
  const error = result?.isError ? (text.split("\n").find(line => /^\w*Error/.test(line)) ?? text.split("\n").at(-1) ?? "").slice(0, 160) : undefined;
  const hosts = [...new Set([...text.matchAll(/^Tab \d+ ".*?" (https?:\/\/[^\s/]+)/gm)].map(match => match[1].replace(/^https?:\/\//, "")))];
  const apps = [...new Set([...text.matchAll(/^Window: .*, App: (.+)\.$/gm)].map(match => match[1]))];
  return {
    ts: now.toISOString(), session, ms: Math.round(ms), timeoutMs,
    codeChars: code.length, outChars: text.length, images: content.filter(item => item.type === "image").length,
    ...(error !== undefined ? { error } : {}),
    ...(/This js call was stopped|timed out after/.test(text) ? { stopped: true } : {}),
    sleeps: count(code, /cua\.sleep\(/g),
    sleepMs: [...code.matchAll(/cua\.sleep\(\s*(\d[\d_]*)\s*\)/g)].reduce((sum, match) => sum + Number(match[1].replaceAll("_", "")), 0),
    evaluates: count(code, /\.evaluate\(/g), coordClicks: count(code, /\.(click|hover|drag)\(\s*\[/g),
    waits: count(code, /\.waitFor\w*\(/g), states: count(code, /\.getAXState\(/g), screenshots: count(code, /\.getScreenshot\(/g),
    ...(hosts.length ? { hosts } : {}), ...(apps.length ? { apps } : {}),
    ...(withCode ? { code } : {}),
  };
}

export function createCallLog({ dir = defaultLogDir(), enabled = process.env.CLAUDE_CUA_LOG !== "0", withCode = process.env.CLAUDE_CUA_LOG_CODE === "1" } = {}) {
  const file = path.join(dir, "calls.jsonl");
  let ready = false;
  return {
    file, enabled, withCode,
    /** Never throws: a log that cannot be written must not fail a call. */
    record(entry) {
      if (!enabled) return;
      try {
        if (!ready) { mkdirSync(dir, { recursive: true }); ready = true; }
        try { if (statSync(file).size > MAX_LOG_BYTES) renameSync(file, `${file}.1`); } catch { /* no file yet */ }
        appendFileSync(file, `${JSON.stringify(entry)}\n`);
      } catch { /* ignore */ }
    },
  };
}

export function readCallLog(file, { days } = {}) {
  let text = "";
  for (const name of [`${file}.1`, file]) { try { text += readFileSync(name, "utf8"); } catch { /* missing */ } }
  const since = days ? Date.now() - days * 86_400_000 : 0;
  return text.split("\n").filter(Boolean).map(line => { try { return JSON.parse(line); } catch { return null; } }).filter(entry => entry && Date.parse(entry.ts) >= since);
}

const percentile = (sorted, p) => (sorted.length ? sorted[Math.min(sorted.length - 1, Math.floor(sorted.length * p))] : 0);

export function summarizeCalls(entries) {
  const ms = entries.map(entry => entry.ms).sort((a, b) => a - b);
  const out = entries.map(entry => entry.outChars).sort((a, b) => a - b);
  const sum = key => entries.reduce((total, entry) => total + (entry[key] ?? 0), 0);
  const top = (lists, limit = 8) => {
    const counts = new Map();
    for (const value of lists.flat()) counts.set(value, (counts.get(value) ?? 0) + 1);
    return [...counts].sort((a, b) => b[1] - a[1]).slice(0, limit);
  };
  const totalMs = sum("ms");
  return {
    calls: entries.length, sessions: new Set(entries.map(entry => entry.session)).size,
    seconds: Math.round(totalMs / 1000), medianMs: percentile(ms, 0.5), p90Ms: percentile(ms, 0.9),
    medianOutChars: percentile(out, 0.5), p90OutChars: percentile(out, 0.9), outChars: sum("outChars"), images: sum("images"),
    errors: entries.filter(entry => entry.error !== undefined).length, stopped: entries.filter(entry => entry.stopped).length,
    callsWithSleep: entries.filter(entry => entry.sleeps > 0).length, sleepSeconds: Math.round(sum("sleepMs") / 1000),
    sleepShare: totalMs ? Math.min(1, sum("sleepMs") / totalMs) : 0,
    callsWithEvaluate: entries.filter(entry => entry.evaluates > 0).length, coordClicks: sum("coordClicks"), waits: sum("waits"),
    topErrors: top(entries.filter(entry => entry.error).map(entry => [entry.error.replace(/\d+/g, "N").slice(0, 90)]), 6),
    topHosts: top(entries.map(entry => entry.hosts ?? [])), topApps: top(entries.map(entry => entry.apps ?? []), 5),
  };
}

export function formatSummary(summary, { days, file }) {
  if (!summary.calls) return `No calls logged${days ? ` in the last ${days} days` : ""} (${file}).`;
  const pct = (part, whole) => `${whole ? Math.round((100 * part) / whole) : 0}%`;
  const lines = [
    `${summary.calls} js calls in ${summary.sessions} sessions${days ? `, last ${days} days` : ""} (${file})`,
    `Time: ${summary.seconds} s in all; per call median ${summary.medianMs} ms, 90% under ${summary.p90Ms} ms`,
    `Output: ${summary.outChars} characters in all (about ${Math.round(summary.outChars / 4)} tokens); per call median ${summary.medianOutChars}, 90% under ${summary.p90OutChars}; ${summary.images} images`,
    `Errors: ${summary.errors} calls (${pct(summary.errors, summary.calls)}); stopped at the timeout or by the user: ${summary.stopped}`,
    `Sleeping: ${summary.callsWithSleep} calls (${pct(summary.callsWithSleep, summary.calls)}) use cua.sleep, ${summary.sleepSeconds} s in all (${Math.round(summary.sleepShare * 100)}% of the time)`,
    `Reading around the API: ${summary.callsWithEvaluate} calls (${pct(summary.callsWithEvaluate, summary.calls)}) use evaluate; ${summary.coordClicks} coordinate clicks; ${summary.waits} waits`,
  ];
  if (summary.topHosts.length) lines.push(`Sites: ${summary.topHosts.map(([name, n]) => `${name} (${n})`).join(", ")}`);
  if (summary.topApps.length) lines.push(`Apps: ${summary.topApps.map(([name, n]) => `${name} (${n})`).join(", ")}`);
  if (summary.topErrors.length) lines.push("Most frequent errors:", ...summary.topErrors.map(([message, n]) => `  ${n}×  ${message}`));
  return lines.join("\n");
}
