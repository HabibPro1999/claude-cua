// The `cua` global: the apps and the tabs that the agent works with.
({ host, request, peek, show, answer, timeout, poll, withHints }, createApp, createTab, docs) => {
  const HINTS = {
    getTabs: "cua.listTabs()", tabs: "cua.listTabs()", newTab: "cua.createBrowserTab(\"chrome\", url)", createTab: "cua.createBrowserTab(\"chrome\", url)", openTab: "cua.createBrowserTab(\"chrome\", url)",
    openApp: "cua.getApp(id)", launchApp: "cua.getApp(id)", apps: "cua.listApps()", clipboard: "cua.readClipboard() or cua.writeClipboard(text)",
    getClipboard: "cua.readClipboard()", setClipboard: "cua.writeClipboard(text)", waitForPopup: "tab.waitForPopup(() => tab.click(target))",
    screenshot: "tab.getScreenshot() or app.getScreenshot()", getScreenshot: "tab.getScreenshot() or app.getScreenshot()",
    addSiteNote: "cua.addNote(tab, text)", saveNote: "cua.addNote(tab | app, text)", remember: "cua.addNote(tab | app, text)",
    getNotes: "cua.notes(tab | app)", siteNotes: "cua.notes(tab)", playbook: "cua.notes(tab | app)", check: "cua.doctor()", diagnose: "cua.doctor()",
    wait: "cua.waitFor(fn) or cua.sleep(ms)", waitForTimeout: "cua.sleep(ms)", waitUntil: "cua.waitFor(fn)", poll: "cua.waitFor(fn)",
  };
  const shown = new Set();
  const showDocs = (...topics) => { for (const topic of topics) if (!shown.has(topic)) { shown.add(topic); show(docs[topic]); } };
  const checkBrowser = id => { if (id !== "chrome") throw new Error(`Unknown browser ${JSON.stringify(id)}. Available: "chrome" (the user's Chrome profiles through the Open Browser Use extension).`); };

  const apps = new Map();
  const tabs = new Map();

  // Notes are printed once, before the first state of their site or app.
  const noted = new Set();
  function showNotes(about) {
    const notes = peek("notes", { about });
    if (!notes || noted.has(notes.id)) return;
    noted.add(notes.id);
    show(notes.text);
  }
  // What a note is about: a bound tab or app, a host or an address, or { app: name }.
  function subject(target) {
    for (const [tab, binding] of tabs) if (binding === target) return { tab };
    for (const [app, binding] of apps) if (binding === target) return { app };
    if (typeof target === "string") return apps.has(target) ? { app: target } : { site: target };
    if (Object(target) === target && typeof target.app === "string") return { app: target.app };
    throw new Error("Expected a tab, an app, a host or URL (\"dashboard.render.com\"), or { app: \"editor\" }.");
  }

  async function bindTab({ id, profile }) {
    if (!tabs.has(id)) {
      await request("bindTab", { tab: id, profile });
      tabs.set(id, createTab({ id, openPopup, showNotes, onClose: id => tabs.delete(id) }));
    }
    return tabs.get(id);
  }
  // Bind the tab that an action opens: the first one that was not there before it.
  async function openPopup(action, options = {}) {
    const before = new Set((await cua.listTabs({ emit: false })).map(tab => tab.id));
    await action();
    const find = async () => (await cua.listTabs({ emit: false })).find(tab => !before.has(tab.id));
    const limit = timeout(options) ?? 10_000;
    const opened = await poll(find, { timeoutMs: limit }, 150, "").catch(() => { throw new Error(`No new tab opened within ${limit} ms. A page can also open its target in the same tab; check tab.url().`); });
    return cua.getTab(opened.id, { emit: options.emit });
  }

  const cua = {
    async getState(options) {
      showDocs("core");
      return answer(await request("overview"), options);
    },
    listApps: async options => answer(await request("listApps"), options),
    async getApp(target, options) {
      showDocs("core", "apps");
      const id = target?.id ?? target;
      if (typeof id !== "string" || !id) throw new Error("cua.getApp expects the id of an app from cua.listApps().");
      if (!apps.has(id)) {
        await request("bindApp", { app: id });
        apps.set(id, createApp(id));
      }
      if (options?.emit !== false) showNotes({ app: id });
      await apps.get(id).getAXState({ emit: options?.emit, disableDiffing: true });
      return apps.get(id);
    },

    async createBrowserTab(browser = "chrome", url, { profile, sessionName, emit } = {}) {
      showDocs("core", "browser");
      checkBrowser(browser);
      const tab = await bindTab(answer(await request("openTab", { url, profile, sessionName }), { emit }));
      if (url) await tab.goto(url);
      if (emit !== false) await tab.getAXState({ disableDiffing: true });
      return tab;
    },
    async getTab(wanted, { profile, takeover, sessionName, emit } = {}) {
      showDocs("core", "browser");
      const { id, url, title } = Object(wanted) === wanted ? wanted : { id: wanted };
      const reference = { id: id === undefined ? undefined : Number(id), url, title };
      const tab = await bindTab(await request("takeTab", { reference, profile, takeover: Boolean(takeover), sessionName }));
      if (emit !== false) await tab.getAXState({ disableDiffing: true });
      return tab;
    },
    listTabs: async ({ url, title, profile, emit } = {}) => answer(await request("listTabs", { listing: { url, title, profile } }), { emit }),
    async listBrowsers(options) {
      const profiles = (await request("listProfiles")).map(profile => ({ id: "chrome", ...profile }));
      show(host.inspect(profiles), options);
      return profiles;
    },
    async getBrowser({ id = "chrome", profile } = {}) {
      showDocs("core", "browser");
      checkBrowser(id);
      return Object.freeze({
        browserId: id,
        documentation: async () => docs.browser,
        listTabs: options => cua.listTabs({ profile, ...options }),
        createTab: (url, options) => cua.createBrowserTab(id, url, { profile, ...options }),
      });
    },
    async finalizeTabs(keep = []) {
      await request("finalizeTabs", { keep });
      tabs.clear();
    },

    addNote: async (target, text) => answer(await request("addNote", { about: subject(target), text: String(text ?? "") })),
    notes: async target => answer(await request("notes", { about: target === undefined ? undefined : subject(target) })),
    doctor: async () => answer(await request("doctor")),

    readClipboard: () => request("readClipboard"),
    writeClipboard: text => request("writeClipboard", { text: String(text ?? "") }),
    async waitFor(check, options) {
      if (typeof check !== "function") throw new Error("cua.waitFor expects a function, for example cua.waitFor(async () => (await app.windows({ emit: false })).length > 1, { timeoutMs: 60000 })");
      return poll(check, options, 250, "cua.waitFor: the condition was not met");
    },
    sleep: ms => host.sleep(Number(ms) || 0),
    help(topic) {
      const text = topic ? docs[topic === "app" ? "apps" : topic] : Object.values(docs).join("\n\n");
      if (!text) throw new Error(`cua.help topics: ${Object.keys(docs).map(name => JSON.stringify(name)).join(", ")}, or none for everything`);
      show(text);
    },
  };
  Object.defineProperty(globalThis, "cua", { value: withHints(cua, "cua", HINTS), configurable: false, writable: false });
}
