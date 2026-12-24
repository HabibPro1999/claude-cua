// The `cua` global. It gives requests to Rust the shape of an API, and nothing more: every
// check, wait and text that does not need JavaScript is on the other side.
(host, docs, withHints) => {
  const CUA_HINTS = {
    openApp: "cua.getApp(id)", launchApp: "cua.getApp(id)", apps: "cua.listApps()", clipboard: "cua.readClipboard() or cua.writeClipboard(text)",
    getClipboard: "cua.readClipboard()", setClipboard: "cua.writeClipboard(text)", screenshot: "app.getScreenshot()", getScreenshot: "app.getScreenshot()",
    wait: "cua.waitFor(fn) or cua.sleep(ms)", waitForTimeout: "cua.sleep(ms)", waitUntil: "cua.waitFor(fn)", poll: "cua.waitFor(fn)",
  };
  const APP_HINTS = {
    screenshot: "app.getScreenshot()", snapshot: "app.getAXState()", getState: "app.getAXState()", type: "app.typeText(text)", press: "app.pressKey(key)",
    fill: "app.setValue(index, value)", hover: "app.click(index) (apps have no hover)", doubleClick: "app.click(index, { clickCount: 2 })", dblclick: "app.click(index, { clickCount: 2 })",
    rightClick: "app.click(index, { mouseButton: \"right\" })", evaluate: "app.getAXState() (apps run no JavaScript)", getByRole: "an element index from app.getAXState()",
    getByText: "app.find(text)", search: "app.find(text)", waitFor: "app.waitForText(text)", waitForSelector: "app.waitForText(text)", locator: "an element index from app.getAXState()",
    menu: "app.find(), app.click() or app.pressKey() for menu commands", menuItems: "app.find(), app.click() or app.pressKey() for menu commands",
    listWindows: "app.windows()", getWindows: "app.windows()", selectWindow: "app.focusWindow(title)", activateWindow: "app.focusWindow(title)", activate: "app.focusWindow(title)",
  };

  const request = (method, fields) => host.request(JSON.stringify({ method, ...fields }));
  const show = (text, options) => { if (options?.emit !== false) host.write(text, true); };
  const shown = new Set();
  const showDocs = (...topics) => { for (const topic of topics) if (!shown.has(topic)) { shown.add(topic); show(docs[topic]); } };

  // Repeat a check until it gives a value. An error of the check counts as "not yet".
  async function poll(check, { timeoutMs, timeout, intervalMs }, interval, failure) {
    const limit = timeoutMs ?? timeout ?? 15_000;
    const deadline = Date.now() + limit;
    for (;;) {
      let problem = "";
      try {
        const value = await check();
        if (value) return value;
      } catch (error) {
        problem = ` (last error: ${error?.message ?? error})`;
      }
      const left = deadline - Date.now();
      if (left <= 0) throw new Error(`${failure} within ${limit} ms${problem}. Pass a longer { timeoutMs }, with a js timeout_ms above it.`);
      // This fails when the js call is stopped, and ends the wait.
      await host.sleep(Math.min(intervalMs ?? interval, left));
    }
  }

  // Lines of a state that match. Only JavaScript knows what its regular expressions match.
  const named = query => (query instanceof RegExp ? String(query) : JSON.stringify(String(query)));
  function search(state, query, place, limit) {
    const pattern = query instanceof RegExp && new RegExp(query.source, query.flags.replace(/[gy]/g, ""));
    const wanted = pattern ? { lines: state.split("\n").flatMap((line, at) => (pattern.test(line.trim()) ? [at] : [])) } : { text: String(query) };
    return request("search", { state, wanted, named: named(query), place, limit });
  }

  function createApp(app) {
    const ask = (method, fields) => request(method, { app, ...fields });
    const act = (what, fields) => ask("act", { action: { do: what, ...fields } });
    // The value is the whole state. What is printed can be a part of it, or what changed.
    async function observe(options = {}) {
      const { state, print } = await ask("observe", { options });
      if (print !== null) show(print);
      return state;
    }
    // tab.typeText(target, text) takes a target first. That works here too: an index or
    // [x, y] is clicked first, and null is the control that has the focus.
    async function afterTarget([first, ...rest]) {
      if (typeof rest[0] !== "string" && !Array.isArray(rest[0])) return first;
      if (first !== null && first !== undefined) await binding.click(first);
      return rest[0];
    }

    const binding = {
      get id() { return app; },
      getAXState: observe,
      async windows(options) {
        const titles = await ask("windows");
        show(`Windows of ${app}: ${titles.map(title => JSON.stringify(title)).join(", ")}`, options);
        return titles;
      },
      focusWindow: title => ask("focusWindow", { title: String(title) }),
      async find(query, { limit, secrets, emit } = {}) {
        const { matches, print } = await search(await observe({ secrets, emit: false }), query, app, limit);
        show(print, { emit });
        return matches;
      },
      waitForText(query, options = {}) {
        const check = async () => {
          const { matches } = await search(await observe({ secrets: true, emit: false }), query, app, 1);
          return options.gone ? !matches.length : matches[0]?.line;
        };
        return poll(check, options, 500, `The text ${named(query)} did not ${options.gone ? "go away" : "appear"} in ${app}`);
      },
      async getScreenshot({ path, emit } = {}) {
        const bytes = await ask("screenshot", { path });
        if (emit !== false) await nodeRepl.emitImage(bytes);
        return bytes;
      },
      getAXStateAndScreenshot: async options => ({ state: await observe(options), screenshot: await binding.getScreenshot(options) }),
      click: (target, { mouseButton, clickCount } = {}) => act("click", { target: target ?? null, button: mouseButton, count: clickCount }),
      drag: (from, to) => act("drag", { from, to }),
      scroll: (index, direction, pages) => act("scroll", { index, direction, pages }),
      setValue: (index, value) => act("setValue", { index, value: String(value) }),
      performSecondaryAction: (index, action) => act("perform", { index, name: String(action) }),
      async typeText(...args) { await act("typeText", { text: String(await afterTarget(args)) }); },
      async pressKey(...args) { await act("pressKeys", { keys: [await afterTarget(args)].flat().map(String) }); },
      paste: (text, { format } = {}) => act("paste", { text: String(text), format }),
      async selectText() { throw new Error("selectText is not available for apps. Click the field, then use app.pressKey() (for example shift+Left) to select."); },
    };
    return withHints(binding, "app", APP_HINTS, "apps");
  }

  const apps = new Map();
  const cua = {
    async getState(options) {
      showDocs("core");
      return { apps: await cua.listApps(options) };
    },
    async listApps(options) {
      const ids = await request("listApps");
      show(ids.length ? `Running apps:\n${ids.map(id => `- ${id}`).join("\n")}` : "No app has a window.", options);
      return ids.map(id => ({ id }));
    },
    async getApp(target, options) {
      showDocs("core", "apps");
      const id = target?.id ?? target;
      if (typeof id !== "string" || !id) throw new Error("cua.getApp expects the id of a running app from cua.listApps().");
      if (!apps.has(id)) apps.set(id, createApp(id));
      await apps.get(id).getAXState({ emit: options?.emit, disableDiffing: true });
      return apps.get(id);
    },
    readClipboard: () => request("readClipboard"),
    writeClipboard: text => request("writeClipboard", { text: String(text ?? "") }),
    async waitFor(check, options = {}) {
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
  // Until these parts are here, they say so.
  const missing = what => async () => { throw new Error(`This version of claude-cua has no ${what} yet.`); };
  for (const name of ["createBrowserTab", "getTab", "listTabs", "listBrowsers", "getBrowser", "finalizeTabs"]) cua[name] = missing("Chrome tabs");
  for (const name of ["addNote", "notes"]) cua[name] = missing("notes");
  cua.doctor = missing("doctor");

  Object.defineProperty(globalThis, "cua", { value: withHints(cua, "cua", CUA_HINTS), configurable: false, writable: false });
}
