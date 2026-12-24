// The `cua` global: one API over desktop apps (native runtime) and Chrome tabs (extension).

import { execFile } from "node:child_process";
import { readWaylandText, writeWaylandText, isHyprland } from "./apps/wayland.mjs";
import { createApp, parseListApps, toolText } from "./apps/app.mjs";
import { createTab } from "./browser/tab.mjs";
import { APP_DOCS, BROWSER_DOCS, CORE_DOCS } from "./docs.mjs";
import path from "node:path";
import { fileURLToPath } from "node:url";
import { withHints } from "./hints.mjs";
import { appNameOf, createNotes, hostOf } from "./notes.mjs";

const DEFAULT_SESSION_NAME = "🤖 Claude";
const CUA_HINTS = {
  getTabs: "cua.listTabs()", tabs: "cua.listTabs()", newTab: "cua.createBrowserTab(\"chrome\", url)", createTab: "cua.createBrowserTab(\"chrome\", url)",
  openTab: "cua.createBrowserTab(\"chrome\", url)", openApp: "cua.getApp(name)", launchApp: "cua.getApp(name)", apps: "cua.listApps()",
  addSiteNote: "cua.addNote(tab, text)", saveNote: "cua.addNote(tab | app, text)", remember: "cua.addNote(tab | app, text)", getNotes: "cua.notes(tab | app)", siteNotes: "cua.notes(tab)", playbook: "cua.notes(tab | app)",
  check: "cua.doctor()", diagnose: "cua.doctor()", clipboard: "cua.readClipboard() or cua.writeClipboard(text)", getClipboard: "cua.readClipboard()", setClipboard: "cua.writeClipboard(text)", waitForPopup: "tab.waitForPopup(() => tab.click(target))",
  screenshot: "tab.getScreenshot() or app.getScreenshot()", getScreenshot: "tab.getScreenshot() or app.getScreenshot()", wait: "cua.waitFor(fn) or cua.sleep(ms)", waitForTimeout: "cua.sleep(ms)", waitUntil: "cua.waitFor(fn)", poll: "cua.waitFor(fn)",
};

function formatTabs(tabs) {
  if (!tabs.length) return "(no tabs)";
  const showProfile = new Set(tabs.map(tab => tab.profile)).size > 1;
  return tabs.map(tab => `- ${tab.id} ${JSON.stringify(tab.title ?? "")} ${tab.url ?? ""}${showProfile && tab.profile ? ` [profile: ${tab.profile}]` : ""}${tab.group ? ` [group: ${tab.group}]` : ""}${tab.session ? " [this session]" : ""}`).join("\n");
}

// One line per Chrome profile that has the extension; shown only when there is more than one.
function formatProfiles(profiles) {
  if (profiles.length < 2) return "";
  const connected = profiles.filter(profile => profile.connected).map(profile => `${profile.label}${profile.account ? ` (${profile.account})` : ""}${profile.default ? " [default]" : ""}`);
  const others = profiles.filter(profile => !profile.connected).map(profile => `${profile.label}: ${profile.reason}`);
  return [`Chrome profiles connected: ${connected.join(", ") || "none"}`, ...(others.length ? [`Not connected: ${others.join("; ")}`] : [])].join("\n");
}

function siteOf(url) {
  try { return new URL(url).host || null; } catch { return null; }
}

function formatApps(apps) {
  return apps.map(app => `- ${app.displayName ?? app.id} (${app.id})${app.isRunning ? " running" : ""}`).join("\n");
}

/**
 * @param {object} deps
 * @param {{ request: Function, onEvent: Function }} deps.bridge
 * @param {{ write: Function, emitImage: Function }} deps.io
 * @param {ReturnType<typeof createNotes>} [deps.notes]
 */
export function createCua({ bridge, io, notes = createNotes() }) {
  const shown = new Set();
  const docs = { core: CORE_DOCS, apps: APP_DOCS, browser: BROWSER_DOCS };
  const showDocs = (...keys) => { for (const key of keys) if (!shown.has(key)) { shown.add(key); io.write(docs[key], `cua.docs.${key}`); } };

  async function native(tool, args) {
    const result = await bridge.request("native", "tools/call", { name: tool, arguments: args });
    if (result?.isError) throw new Error(toolText(result) || `${tool} failed`);
    return result;
  }
  const browser = (method, params = {}, timeoutMs) => bridge.request("browser", method, params, timeoutMs);

  const apps = new Map();
  const tabs = new Map();

  // Notes about a site or an app are printed once per session, before the first state
  // that shows it. A tab can move to another site, so every shown state is checked.
  const notesShown = new Set();
  const hostsChecked = new Set();
  function showNotes(kind, target) {
    try {
      const found = notes.lookup(kind, target);
      if (!found || notesShown.has(found.id)) return;
      notesShown.add(found.id);
      io.write(notes.render(kind, target), "cua.notes");
    } catch { /* notes are a help; a broken notes file must not fail the call */ }
  }
  function observed(url) {
    const host = hostOf(url);
    if (!host || hostsChecked.has(host)) return;
    hostsChecked.add(host);
    showNotes("site", host);
  }

  // What a note is about: a bound tab or app, a host or URL, or { app: name }.
  async function noteTarget(target, method) {
    if ([...tabs.values()].includes(target)) return ["site", await target.url()];
    for (const [name, binding] of apps) if (binding === target) return ["app", name];
    if (target && typeof target === "object" && typeof target.app === "string") return ["app", target.app];
    if (typeof target === "string" && apps.has(target)) return ["app", target];
    if (typeof target === "string" && hostOf(target)) return ["site", target];
    throw new Error(`${method} expects a tab, an app, a host or URL ("dashboard.render.com"), or { app: "editor" }.`);
  }
  let sessionNamed = false;
  let profileCount = 1;

  // The tab header names the profile only when several profiles are connected.
  function bindTab(id, profile) {
    let tab = tabs.get(id);
    if (!tab) {
      tab = createTab({ id, bridge, io, onClose: () => tabs.delete(id), profile: profileCount > 1 ? profile : undefined, onObserve: observed, openPopup });
      tabs.set(id, tab);
    }
    return tab;
  }

  // Bind the tab that an action opens: the first tab that was not there before it.
  async function openPopup(action, options = {}) {
    const before = new Set((await userTabs()).map(entry => entry.id));
    if (action) await action();
    const timeoutMs = options.timeoutMs ?? options.timeout ?? 10_000;
    const opened = await cua.waitFor(async () => (await userTabs()).find(entry => !before.has(entry.id)), { timeoutMs, intervalMs: 150 })
      .catch(error => { throw /^This js call was stopped/.test(error.message) ? error : new Error(`No new tab opened within ${timeoutMs} ms. A page can also open its target in the same tab; check tab.url().`); });
    return cua.getTab(opened.id, { emit: options.emit });
  }

  const run = (command, args, input) => new Promise((resolve, reject) => {
    const child = execFile(command, args, { timeout: 10_000, maxBuffer: 20 * 1024 * 1024 }, (error, stdout) => (error ? reject(new Error(`${command} failed: ${error.message}`)) : resolve(stdout)));
    if (input !== undefined) child.stdin.end(input);
  });

  async function profiles() {
    const list = (await browser("listProfiles")) ?? [];
    profileCount = Math.max(1, list.filter(profile => profile.connected).length);
    return list;
  }

  async function nameSession(name) {
    if (!name && sessionNamed) return;
    await browser("nameSession", { name: name ?? DEFAULT_SESSION_NAME });
    sessionNamed = true;
  }

  function checkBrowser(browserId) {
    if (browserId !== "chrome") throw new Error(`Unknown browser ${JSON.stringify(browserId)}. Available: "chrome" (the user's Chrome profiles through the Open Browser Use extension).`);
  }

  // Tabs of every connected profile, or of one profile when a selector is given.
  async function userTabs(profile) {
    const [user, session] = await Promise.all([browser("getUserTabs", { profile }), browser("getTabs", { profile })]);
    const sessionIds = new Set((session ?? []).map(tab => tab.id));
    if (!profile) profileCount = Math.max(1, new Set((user ?? []).map(tab => tab.profile)).size, profileCount);
    return (user ?? []).map(tab => ({
      id: tab.id,
      title: tab.title ?? "",
      url: tab.url ?? "",
      ...(tab.profile ? { profile: tab.profile } : {}),
      ...(tab.tabGroup ? { group: tab.tabGroup } : {}),
      ...(sessionIds.has(tab.id) ? { session: true } : {}),
    }));
  }

  async function findTab(reference, profile) {
    const all = await userTabs(profile);
    const list = () => `Open tabs:\n${formatTabs(all.slice(0, 30))}`;
    if (typeof reference === "number" || (typeof reference === "string" && /^\d+$/.test(reference)) || typeof reference?.id === "number") {
      const id = Number(reference?.id ?? reference);
      const tab = all.find(entry => entry.id === id);
      if (!tab) throw new Error(`No Chrome tab with id ${id}. ${list()}`);
      return tab;
    }
    if (reference && typeof reference === "object" && (reference.url || reference.title)) {
      const key = reference.url ? "url" : "title";
      const wanted = String(reference[key]);
      const exact = all.filter(tab => tab[key] === wanted);
      const loose = exact.length ? exact : all.filter(tab => tab[key].toLowerCase().includes(wanted.toLowerCase()));
      if (loose.length === 1) return loose[0];
      if (loose.length > 1) throw new Error(`${loose.length} tabs match ${key} ${JSON.stringify(wanted)}; pass a tab id instead.\n${formatTabs(loose)}`);
      throw new Error(`No tab matches ${key} ${JSON.stringify(wanted)}. ${list()}`);
    }
    throw new Error("cua.getTab expects a tab id, { url }, or { title }");
  }

  const cua = {
    async getState(options = {}) {
      showDocs("core");
      const errors = [];
      let appList = [];
      let browsers = [];
      let profileList = [];
      await Promise.all([
        native("list_apps", {}).then(result => { appList = parseListApps(toolText(result)); }).catch(error => errors.push(`apps: ${error.message}`)),
        Promise.all([userTabs(), profiles().catch(() => [])]).then(([list, known]) => {
          profileList = known;
          const byProfile = new Map();
          for (const tab of list) {
            if (!byProfile.has(tab.profile)) byProfile.set(tab.profile, []);
            byProfile.get(tab.profile).push(tab);
          }
          browsers = [...byProfile].map(([profile, entries]) => ({ id: "chrome", type: "extension", ...(profile ? { profile } : {}), tabs: entries }));
        }).catch(error => errors.push(`chrome: ${error.message}`)),
      ]);
      const state = { apps: appList, browsers, ...(profileList.length > 1 ? { profiles: profileList } : {}), ...(errors.length ? { errors } : {}) };
      if (options.emit !== false) {
        const parts = [`Apps:\n${formatApps(appList) || "(none)"}`];
        const summary = formatProfiles(profileList);
        if (summary) parts.push(summary);
        for (const entry of browsers) parts.push(`Chrome tabs${browsers.length > 1 && entry.profile ? ` (profile ${entry.profile})` : ""}:\n${formatTabs(entry.tabs)}`);
        if (errors.length) parts.push(`Errors:\n${errors.map(error => `- ${error}`).join("\n")}`);
        io.write(parts.join("\n\n"), "cua.state");
      }
      return state;
    },

    async listApps(options = {}) {
      const appList = parseListApps(toolText(await native("list_apps", {})));
      if (options.emit !== false) io.write(formatApps(appList), "cua.state");
      return appList;
    },

    async getApp(target, options = {}) {
      showDocs("core", "apps");
      const app = typeof target === "string" ? target : target?.id ?? target?.app;
      if (!app) throw new Error(isHyprland ? "Use a running window class from cua.listApps()." : "cua.getApp expects an app name, bundle id, or path");
      let binding = apps.get(app);
      if (!binding) {
        binding = createApp({ app, call: native, io, sleep: ms => cua.sleep(ms) });
        apps.set(app, binding);
      }
      if (options.emit !== false) showNotes("app", app);
      await binding.getAXState({ emit: options.emit, disableDiffing: true });
      return binding;
    },

    async listBrowsers(options = {}) {
      const list = (await profiles()).map(profile => ({ id: "chrome", type: "extension", ...profile }));
      if (options.emit !== false) io.write(list, "cua.state");
      return list;
    },

    async getBrowser(options = {}) {
      showDocs("core", "browser");
      checkBrowser(options.id ?? "chrome");
      const info = await browser("getInfo", { profile: options.profile });
      return Object.freeze({
        browserId: "chrome",
        profile: info?.profile,
        documentation: async () => BROWSER_DOCS,
        listTabs: listOptions => cua.listTabs({ profile: options.profile, ...listOptions }),
        createTab: (url, tabOptions) => cua.createBrowserTab("chrome", url, { profile: options.profile, ...tabOptions }),
      });
    },

    async createBrowserTab(browserId = "chrome", url, options = {}) {
      showDocs("core", "browser");
      checkBrowser(browserId);
      let profile = options.profile;
      let note = "";
      if (!profile && url && siteOf(url)) {
        // A login lives in one profile: open the site where it is already open.
        const open = await userTabs().catch(() => []);
        const owners = [...new Set(open.filter(entry => siteOf(entry.url) === siteOf(url)).map(entry => entry.profile))];
        if (profileCount > 1 && owners.length === 1 && owners[0]) {
          profile = owners[0];
          note = `Opened in Chrome profile ${profile}, where ${siteOf(url)} is already open. Pass { profile } to choose another profile.`;
        }
      }
      await nameSession(options.sessionName);
      const created = await browser("createTab", { profile });
      if (!note && profileCount > 1 && created.profile) note = `Opened in Chrome profile ${created.profile}.`;
      if (note && options.emit !== false) io.write(note, "cua.state");
      const tab = bindTab(Number(created.id), created.profile);
      if (url) await tab.goto(url);
      if (options.emit !== false) await tab.getAXState({ disableDiffing: true });
      return tab;
    },

    async getTab(reference, options = {}) {
      showDocs("core", "browser");
      const info = await findTab(reference, options.profile);
      if (!info.session) {
        await nameSession(options.sessionName);
        await browser("claimUserTab", { tabId: info.id, takeover: Boolean(options.takeover) });
      }
      const tab = bindTab(info.id, info.profile);
      if (options.emit !== false) await tab.getAXState({ disableDiffing: true });
      return tab;
    },

    async listTabs(options = {}) {
      const [all, known] = await Promise.all([userTabs(options.profile), options.profile ? [] : profiles().catch(() => [])]);
      // { url } and { title } keep the tabs that contain that text, so a search prints only what it is about.
      const wanted = ["url", "title"].filter(key => options[key] !== undefined);
      const list = all.filter(entry => wanted.every(key => entry[key].toLowerCase().includes(String(options[key]).toLowerCase())));
      if (options.emit !== false) io.write([wanted.length ? "" : formatProfiles(known), formatTabs(list)].filter(Boolean).join("\n"), "cua.state");
      return list;
    },

    /** Check the setup (Node, the app runtime and its permissions, Chrome profiles) and print what to fix. */
    doctor() {
      const bin = path.resolve(path.dirname(fileURLToPath(import.meta.url)), "../bin/claude-cua.mjs");
      return new Promise(resolve => {
        execFile(process.execPath, [bin, "doctor"], { timeout: 90_000 }, (error, stdout, stderr) => {
          const report = `${stdout}${stderr}`.trim() || error?.message || "(no output)";
          io.write(report, "cua.state");
          resolve(report);
        });
      });
    },

    readClipboard: () => process.platform === "linux" ? readWaylandText() : run("/usr/bin/pbpaste", []),
    async writeClipboard(text) {
      if (process.platform === "linux") await writeWaylandText(String(text ?? ""));
      else await run("/usr/bin/pbcopy", [], String(text ?? ""));
    },

    async finalizeTabs(keep = []) {
      const result = await browser("finalizeTabs", { keep });
      tabs.clear();
      sessionNamed = false;
      return result;
    },

    /**
     * Save one fact about a site's or an app's UI for later sessions. It is printed the
     * next time a session binds a tab on that site or that app.
     */
    async addNote(target, text) {
      const [kind, key] = await noteTarget(target, "cua.addNote");
      const result = notes.add(kind, key, text);
      io.write(result.added ? `Note saved for ${kind === "site" ? hostOf(key) : appNameOf(key)} in ${result.file}` : `That note is already in ${result.file}`, "cua.notes");
      return result;
    },

    /** Print the notes of a site or an app again; without a target, list every notes file. */
    async notes(target) {
      if (target === undefined) {
        const list = notes.list();
        io.write(list.length ? list.map(entry => `- ${entry.kind} ${entry.name} (${entry.keys.join(", ")}) [${entry.source}] ${entry.file}`).join("\n") : `(no notes yet; learned notes go to ${notes.userDir})`, "cua.notes");
        return list;
      }
      const [kind, key] = await noteTarget(target, "cua.notes");
      const text = notes.render(kind, key);
      io.write(text ?? `(no notes for ${kind === "site" ? hostOf(key) : appNameOf(key)})`, "cua.notes");
      return text;
    },

    help(topic) {
      const text = topic ? docs[topic === "app" ? "apps" : topic] : Object.values(docs).join("\n\n");
      if (!text) throw new Error("cua.help topics: \"apps\", \"browser\", or none for everything");
      io.write(text, "cua.docs");
    },

    rewriteDocumentation() {
      for (const key of Object.keys(docs)) shown.add(key);
      io.write(Object.values(docs).join("\n\n"), "cua.docs");
    },

    // Ends early, with an error, when the js call is stopped (timeout or cancel).
    sleep: ms => bridge.sleep ? bridge.sleep(ms) : new Promise(resolve => setTimeout(resolve, Number(ms) || 0)),

    /**
     * Call `check` until it returns a truthy value, and return that value. For anything a
     * tab wait does not cover: an app's state, a file, two tabs at once. An error thrown
     * by `check` counts as "not yet".
     */
    async waitFor(check, options = {}) {
      if (typeof check !== "function") throw new Error("cua.waitFor expects a function, for example cua.waitFor(async () => (await app.getAXState({ emit: false })).includes(\"Done\"), { timeoutMs: 60000 })");
      const timeoutMs = options.timeoutMs ?? options.timeout ?? 15_000;
      const deadline = Date.now() + timeoutMs;
      let lastError = null;
      for (;;) {
        try {
          const value = await check();
          if (value) return value;
          lastError = null;
        } catch (error) {
          if (/^This js call was stopped/.test(error?.message ?? "")) throw error;
          lastError = error;
        }
        const left = deadline - Date.now();
        if (left <= 0) throw new Error(`cua.waitFor: the condition was not met within ${timeoutMs} ms${lastError ? ` (last error: ${lastError.message})` : ""}. Pass a longer { timeoutMs }, with a js timeout_ms above it.`);
        await cua.sleep(Math.min(options.intervalMs ?? 250, left));
      }
    },
  };
  return withHints(Object.freeze(cua), "cua", CUA_HINTS);
}
