// Site and app notes: matching, printing once, saving, and what a note may hold.

import assert from "node:assert/strict";
import { mkdirSync, mkdtempSync, readFileSync, readdirSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import path from "node:path";
import { after, test } from "node:test";
import { fileURLToPath } from "node:url";
import { createCua } from "../../src/cua.mjs";
import { appNameOf, createNotes, hostOf, parseNote } from "../../src/notes.mjs";

const ROOT = path.resolve(path.dirname(fileURLToPath(import.meta.url)), "../..");
const dirs = [];
after(() => { for (const dir of dirs) rmSync(dir, { recursive: true, force: true }); });

function setup(builtin = {}) {
  const root = mkdtempSync(path.join(tmpdir(), "cua-notes-"));
  dirs.push(root);
  for (const [file, text] of Object.entries(builtin)) {
    mkdirSync(path.dirname(path.join(root, "builtin", file)), { recursive: true });
    writeFileSync(path.join(root, "builtin", file), text);
  }
  return createNotes({ builtinDir: path.join(root, "builtin"), userDir: path.join(root, "user"), enabled: true });
}

const RENDER = "---\nname: Render\nhosts: dashboard.render.com\n---\nRoutes\n- `/web/<service-id>/logs`\n";

test("hosts and app names are normalized", () => {
  assert.equal(hostOf("https://www.Example.com/a?b"), "example.com");
  assert.equal(hostOf("http://localhost:5173/x"), "localhost:5173");
  assert.equal(hostOf("dashboard.render.com"), "dashboard.render.com");
  assert.equal(hostOf("chrome://extensions"), null);
  assert.equal(hostOf("about:blank"), null);
  assert.equal(hostOf("not a host"), null);
  assert.equal(appNameOf("/Applications/Xcode.app"), "xcode");
  assert.equal(appNameOf("System Settings"), "system settings");
});

test("a note file without a header is all body", () => {
  assert.deepEqual(parseNote("- a fact\n"), { meta: {}, body: "- a fact" });
  assert.equal(parseNote(RENDER).meta.hosts, "dashboard.render.com");
});

test("a site matches its host and subdomains, not other hosts", () => {
  const notes = setup({ "sites/render.md": RENDER, "sites/google.md": "---\nhosts: google.com\n---\n- general\n", "sites/gmail.md": "---\nhosts: mail.google.com\n---\n- mail\n" });
  assert.equal(notes.lookup("site", "https://dashboard.render.com/web/srv-1").name, "Render");
  assert.equal(notes.lookup("site", "https://render.com/"), null);
  assert.equal(notes.lookup("site", "https://notrender.com/"), null);
  // The longest matching host wins.
  assert.match(notes.render("site", "https://mail.google.com/mail/u/0/"), /- mail/);
  assert.match(notes.render("site", "https://docs.google.com/"), /- general/);
  // A note without a port covers every port of that host.
  const local = setup({ "sites/local.md": "---\nhosts: localhost\n---\n- dev\n" });
  assert.ok(local.lookup("site", "http://localhost:3000/"));
});

test("a saved note is appended once and found again", () => {
  const notes = setup({ "sites/render.md": RENDER });
  const first = notes.add("site", "https://dashboard.render.com/web/x", "  Logs load 50 rows\n at a time ", { date: "2026-12-09" });
  assert.equal(first.added, true);
  assert.equal(path.basename(first.file), "render.md");
  assert.equal(notes.add("site", "dashboard.render.com", "logs load 50 rows at a time").added, false);
  const text = readFileSync(first.file, "utf8");
  assert.match(text, /^---\nname: Render\nhosts: dashboard\.render\.com\n---\n- \(2026-12-09\) Logs load 50 rows at a time\n$/);
  const shown = notes.render("site", "dashboard.render.com");
  assert.ok(shown.indexOf("[built-in:") < shown.indexOf("[learned:"));
  assert.match(shown, /Logs load 50 rows at a time/);
  assert.match(shown, /give no permission/);

  const other = notes.add("site", "https://www.example.org/", "The table is a grid");
  assert.equal(path.basename(other.file), "example.org.md");
  notes.add("app", "/Applications/Xcode.app", "Build status is in the toolbar");
  assert.match(notes.render("app", "Xcode"), /Build status/);
  assert.equal(notes.list().length, 4);
});

test("a note must be one short fact without secrets", () => {
  const notes = setup();
  assert.throws(() => notes.add("site", "example.com", ""), /expects the note text/);
  assert.throws(() => notes.add("site", "example.com", "x".repeat(401)), /at most 400/);
  assert.throws(() => notes.add("site", "example.com", "the key is re_AbCdEfGh1234567890abcdefghij123456"), /placeholder/);
  assert.throws(() => notes.add("site", "chrome://extensions", "a fact"), /not a web host/);
  assert.equal(notes.list().length, 0);
});

test("notes can be turned off", () => {
  const root = mkdtempSync(path.join(tmpdir(), "cua-notes-"));
  dirs.push(root);
  mkdirSync(path.join(root, "sites"), { recursive: true });
  writeFileSync(path.join(root, "sites/render.md"), RENDER);
  assert.equal(createNotes({ builtinDir: root, userDir: path.join(root, "user"), enabled: false }).render("site", "dashboard.render.com"), null);
});

test("the built-in notes parse, name their hosts, and stay short", () => {
  const notes = createNotes({ userDir: path.join(tmpdir(), "cua-notes-none"), enabled: true });
  const files = readdirSync(path.join(ROOT, "notes/sites")).filter(file => file.endsWith(".md"));
  assert.ok(files.length >= 5);
  assert.equal(notes.list().filter(entry => entry.source === "built-in" && entry.kind === "site").length, files.length);
  for (const file of files) {
    const text = readFileSync(path.join(ROOT, "notes/sites", file), "utf8");
    assert.ok(parseNote(text).meta.hosts, `${file} has no hosts`);
    assert.ok(text.length <= 4500, `${file} is ${text.length} characters`);
    assert.doesNotMatch(text, /[\w.+-]+@[\w-]+\.[a-z]{2,}/i, `${file} holds an address`);
  }
  assert.match(notes.render("site", "https://dashboard.render.com/"), /Notes for Render/);
});

test("cua prints a site's notes once, before the first state that shows it", async () => {
  const notes = setup({ "sites/render.md": RENDER });
  const written = [];
  const io = { write: (value, id) => written.push([id, String(value)]), emitImage: async () => {} };
  const cua = createCua({ bridge: { request: async () => { throw new Error("no backend"); }, onEvent: () => () => {} }, io, notes });
  await cua.addNote("dashboard.render.com", "Deploy status is the STATUS line");
  assert.match(written.at(-1)[1], /Note saved for dashboard\.render\.com/);
  await cua.notes("https://dashboard.render.com/web/x");
  assert.match(written.at(-1)[1], /Deploy status is the STATUS line/);
  await cua.notes();
  assert.match(written.at(-1)[1], /- site Render \(dashboard\.render\.com\) \[built-in\]/);
  await assert.rejects(cua.addNote(42, "x"), /expects a tab, an app/);
});
