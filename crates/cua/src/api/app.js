// A running app. It gives requests to Rust the shape of an API, and nothing more: every check,
// wait and text that does not need JavaScript is on the other side.
({ request, show, pattern, poll, withHints }) => {
  const APP_HINTS = {
    screenshot: "app.getScreenshot()", snapshot: "app.getAXState()", getState: "app.getAXState()", type: "app.typeText(text)", press: "app.pressKey(key)",
    fill: "app.setValue(index, value)", hover: "app.click(index) (apps have no hover)", doubleClick: "app.click(index, { clickCount: 2 })", dblclick: "app.click(index, { clickCount: 2 })",
    rightClick: "app.click(index, { mouseButton: \"right\" })", evaluate: "app.getAXState() (apps run no JavaScript)", getByRole: "an element index from app.getAXState()",
    getByText: "app.find(text)", search: "app.find(text)", waitFor: "app.waitForText(text)", waitForSelector: "app.waitForText(text)", locator: "an element index from app.getAXState()",
    clickMenu: "app.menu(\"File\", \"Save\")", selectMenu: "app.menu(\"File\", \"Save\")", menuBar: "app.menuItems()", getMenu: "app.menuItems(\"File\")",
    listWindows: "app.windows()", getWindows: "app.windows()", selectWindow: "app.focusWindow(title)", activateWindow: "app.focusWindow(title)", activate: "app.focusWindow(title)",
  };

  const search = (state, query, place, limit) => request("search", { state, wanted: pattern(query), place, limit });

  return app => {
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
      if (typeof rest[0] !== "string" && !Array.isArray(rest[0])) return [first, rest[0]];
      if (first !== null && first !== undefined) await binding.click(first);
      return rest;
    }
    const menuPath = args => args.flat().map(String);

    const binding = {
      get id() { return app; },
      getAXState: observe,
      async windows(options) {
        const titles = await ask("windows");
        show(`Windows of ${app}: ${titles.map(title => JSON.stringify(title)).join(", ")}`, options);
        return titles;
      },
      focusWindow: title => ask("focusWindow", { title: String(title) }),
      // app.menu("File", "Export To", "PDF…")
      menu: (...path) => ask("menu", { path: menuPath(path) }),
      async menuItems(...path) {
        const names = await ask("menuItems", { path: menuPath(path) });
        show(`${path.length ? `Menu ${menuPath(path).join(" > ")}` : "Menu bar"} of ${app}: ${names.join(", ") || "(empty)"}`);
        return names;
      },
      async find(query, { limit, emit, ...options } = {}) {
        const { matches, print } = await search(await observe({ ...options, emit: false }), query, app, limit);
        show(print, { emit });
        return matches;
      },
      waitForText(query, options = {}) {
        const { gone, timeoutMs, timeout, intervalMs, ...reading } = options;
        const check = async () => {
          const { matches } = await search(await observe({ ...reading, secrets: true, emit: false }), query, app, 1);
          return gone ? !matches.length : matches[0]?.line;
        };
        return poll(check, options, 500, `The text ${query instanceof RegExp ? query : JSON.stringify(query)} did not ${gone ? "go away" : "appear"} in ${app}`);
      },
      async getScreenshot({ path, emit } = {}) {
        const bytes = await ask("screenshot", { path });
        if (emit !== false) await nodeRepl.emitImage(bytes);
        return bytes;
      },
      getAXStateAndScreenshot: async options => ({ state: await observe(options), screenshot: await binding.getScreenshot(options) }),
      click: (target, { mouseButton, clickCount, clickMethod } = {}) => act("click", { target: target ?? null, button: mouseButton, count: clickCount, method: clickMethod }),
      drag: (from, to) => act("drag", { from, to }),
      scroll: (index, direction, pages) => act("scroll", { index, direction, pages }),
      setValue: (index, value) => act("setValue", { index, value: String(value) }),
      performSecondaryAction: (index, action) => act("perform", { index, name: String(action) }),
      async typeText(...args) {
        const [text, options] = await afterTarget(args);
        await act("typeText", { text: String(text), method: options?.keyMethod });
      },
      async pressKey(...args) {
        const [keys, options] = await afterTarget(args);
        await act("pressKeys", { keys: [keys].flat().map(String), method: options?.keyMethod });
      },
      paste: (text, { format, keyMethod } = {}) => act("paste", { text: String(text), format, method: keyMethod }),
      async selectText() { throw new Error("selectText is not available for apps. Click the field, then use app.pressKey() (for example shift+Left) to select."); },
    };
    return withHints(binding, "app", APP_HINTS, "apps");
  };
}
