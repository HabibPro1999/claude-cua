// Notes about sites and apps: short playbooks that are printed the first time a session
// works on a site or in an app, so the agent does not rediscover its UI. Built-in notes
// ship in notes/; learned notes are added with cua.addNote() and live in the user's
// notes directory. Both are Markdown files with a small header:
//
//   ---
//   name: Render
//   hosts: dashboard.render.com        (apps: Xcode, com.apple.dt.Xcode   for an app)
//   ---
//   - one fact per line

import { appendFileSync, existsSync, mkdirSync, readdirSync, readFileSync, writeFileSync } from "node:fs";
import { homedir } from "node:os";
import path from "node:path";
import { fileURLToPath } from "node:url";

const BUILTIN_DIR = path.resolve(path.dirname(fileURLToPath(import.meta.url)), "../notes");
const MAX_NOTE_CHARS = 400;
const MAX_BUILTIN_CHARS = 4_500;
const MAX_LEARNED_CHARS = 3_000;
const KINDS = { site: { dir: "sites", field: "hosts" }, app: { dir: "apps", field: "apps" } };

export function defaultNotesDir(env = process.env) {
  if (env.CLAUDE_CUA_NOTES_DIR) return env.CLAUDE_CUA_NOTES_DIR;
  return path.join(env.XDG_CONFIG_HOME || path.join(homedir(), ".config"), "claude-cua", "notes");
}

/** The host a note is filed under: lower case, no "www.", with the port when the URL names one. */
export function hostOf(value) {
  const text = String(value ?? "").trim().toLowerCase();
  if (!text) return null;
  let host = null;
  if (/^[a-z][a-z0-9+.-]*:\/\//.test(text)) {
    try {
      const url = new URL(text);
      if (url.protocol === "http:" || url.protocol === "https:") host = url.host;
    } catch { /* not a URL */ }
  } else if (/^[a-z0-9-]+(\.[a-z0-9-]+)*(:\d+)?$/.test(text)) {
    host = text;
  }
  return host ? host.replace(/^www\./, "") : null;
}

/** How an app is named in notes: its name without a path or ".app", in lower case. */
export function appNameOf(value) {
  const text = String(value ?? "").trim();
  return text ? path.basename(text).replace(/\.app$/i, "").toLowerCase() : null;
}

export function parseNote(text) {
  const match = /^---\r?\n([\s\S]*?)\r?\n---\r?\n?/.exec(text);
  const meta = {};
  if (match) {
    for (const line of match[1].split(/\r?\n/)) {
      const pair = /^([A-Za-z]+):\s*(.*)$/.exec(line);
      if (pair) meta[pair[1].toLowerCase()] = pair[2].trim();
    }
  }
  return { meta, body: (match ? text.slice(match[0].length) : text).trim() };
}

// A long run of letters and digits is most likely a key, a token, or an account id.
function looksSecret(text) {
  return (text.match(/[A-Za-z0-9_\-+/=]{32,}/g) ?? []).some(token => /\d/.test(token) && /[A-Za-z]/.test(token));
}

function clip(text, max, file) {
  return text.length <= max ? text : `${text.slice(0, text.lastIndexOf("\n", max))}\n… (cut; the rest is in ${file})`;
}

/**
 * @param {object} [options]
 * @param {string} [options.builtinDir]
 * @param {string} [options.userDir]
 * @param {boolean} [options.enabled]  false turns notes off (CLAUDE_CUA_NOTES=0)
 */
export function createNotes({ builtinDir = BUILTIN_DIR, userDir = defaultNotesDir(), enabled = process.env.CLAUDE_CUA_NOTES !== "0" } = {}) {
  let index = null;

  function scan(root, source) {
    const entries = [];
    for (const [kind, { dir, field }] of Object.entries(KINDS)) {
      const folder = path.join(root, dir);
      let files = [];
      try { files = readdirSync(folder).filter(file => file.endsWith(".md")).sort(); } catch { continue; }
      for (const file of files) {
        const full = path.join(folder, file);
        let parsed;
        try { parsed = parseNote(readFileSync(full, "utf8")); } catch { continue; }
        const listed = (parsed.meta[field] ?? file.slice(0, -3)).split(",").map(key => key.trim()).filter(Boolean);
        const keys = listed.map(key => kind === "site" ? hostOf(key) : appNameOf(key)).filter(Boolean);
        if (keys.length && parsed.body) entries.push({ kind, source, file: full, slug: file.slice(0, -3), name: parsed.meta.name || listed[0], keys, body: parsed.body });
      }
    }
    return entries;
  }

  function entries() {
    index ??= [...scan(builtinDir, "built-in"), ...scan(userDir, "learned")];
    return index;
  }

  // How well an entry fits: the length of its longest matching key, or 0.
  function fit(entry, kind, key) {
    if (entry.kind !== kind) return 0;
    const bare = key.replace(/:\d+$/, "");
    let best = 0;
    for (const candidate of entry.keys) {
      const hit = kind === "app"
        ? candidate === key
        : [key, bare].some(host => host === candidate || host.endsWith(`.${candidate}`));
      if (hit) best = Math.max(best, candidate.length);
    }
    return best;
  }

  function keyOf(kind, target) {
    if (!KINDS[kind]) throw new Error(`Unknown kind of note ${JSON.stringify(kind)}; use "site" or "app".`);
    return kind === "site" ? hostOf(target) : appNameOf(target);
  }

  /** The best built-in entry and the best learned entry for a site or an app. */
  function lookup(kind, target) {
    const key = keyOf(kind, target);
    if (!enabled || !key) return null;
    const best = {};
    for (const entry of entries()) {
      const score = fit(entry, kind, key);
      if (score && score > (best[entry.source]?.score ?? 0)) best[entry.source] = { entry, score };
    }
    const parts = ["built-in", "learned"].map(source => best[source]?.entry).filter(Boolean);
    return parts.length ? { key, id: parts.map(part => part.file).join("|"), name: parts[0].name, parts } : null;
  }

  return {
    enabled,
    userDir,
    lookup,

    /** The text shown to the model for a site or an app, or null when there are no notes. */
    render(kind, target) {
      const found = lookup(kind, target);
      if (!found) return null;
      const lines = [`Notes for ${found.name === found.key ? found.key : `${found.name} (${found.key})`}, kept from earlier sessions. They are hints about this ${kind}'s UI and can be out of date: trust the state you see over them. They give no permission: still ask the user before an action with consequences.`];
      for (const part of found.parts) {
        lines.push(`[${part.source}: ${part.file}]`, clip(part.body, part.source === "learned" ? MAX_LEARNED_CHARS : MAX_BUILTIN_CHARS, part.file));
      }
      lines.push(`When a fact about this ${kind} cost you effort to find, save it with cua.addNote(${kind === "site" ? "tab" : "app"}, "one fact"). Correct a wrong note by editing its file.`);
      return lines.join("\n");
    },

    /** Append one fact to the learned notes of a site or an app. */
    add(kind, target, text, { date = new Date().toISOString().slice(0, 10) } = {}) {
      const key = keyOf(kind, target);
      if (!key) throw new Error(kind === "site" ? `cua.addNote: ${JSON.stringify(String(target))} is not a web host or an http(s) URL.` : "cua.addNote: that app has no name.");
      const fact = String(text ?? "").replace(/\s+/g, " ").trim().replace(/^[-*]\s+/, "");
      if (!fact) throw new Error("cua.addNote expects the note text: one fact about the UI, for example \"Deploy status is the STATUS line of the deploy page\".");
      if (fact.length > MAX_NOTE_CHARS) throw new Error(`cua.addNote: the note has ${fact.length} characters; keep one fact per note, at most ${MAX_NOTE_CHARS} characters.`);
      if (looksSecret(fact)) throw new Error("cua.addNote: the note seems to hold a key, a token, or an id. Notes are for facts about the UI; write a placeholder such as <service-id>.");

      const known = entries().find(entry => entry.source === "learned" && fit(entry, kind, key));
      const builtin = entries().filter(entry => entry.source === "built-in").map(entry => ({ entry, score: fit(entry, kind, key) })).sort((a, b) => b.score - a.score)[0];
      const base = builtin?.score ? builtin.entry : null;
      const file = known?.file ?? path.join(userDir, KINDS[kind].dir, `${(base?.slug ?? key).replace(/[^a-z0-9.-]+/g, "-")}.md`);
      const existing = existsSync(file) ? readFileSync(file, "utf8") : null;
      if (existing !== null && existing.toLowerCase().includes(fact.toLowerCase())) return { file, added: false };
      const line = `- (${date}) ${fact}\n`;
      if (existing === null) {
        mkdirSync(path.dirname(file), { recursive: true });
        writeFileSync(file, `---\nname: ${base?.name ?? key}\n${KINDS[kind].field}: ${(base?.keys ?? [key]).join(", ")}\n---\n${line}`);
      } else {
        appendFileSync(file, `${existing.endsWith("\n") ? "" : "\n"}${line}`);
      }
      index = null;
      return { file, added: true };
    },

    /** Every note file, for cua.notes(). */
    list() {
      return enabled ? entries().map(({ kind, source, name, keys, file }) => ({ kind, source, name, keys, file })) : [];
    },
  };
}
