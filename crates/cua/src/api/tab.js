// A tab of Chrome and its locators. A locator is a list of steps, which Rust looks up each
// time it is used. Functions that run in the page go there as text.
({ host, request, peek, show, answer, pattern, timeout, poll, withHints }) => {
  // Wrong names that a model tends to try, mostly Playwright's, and what to use instead.
  const TAB_HINTS = {
    screenshot: "tab.getScreenshot()", snapshot: "tab.getAXState()", getState: "tab.getAXState()", content: "tab.evaluate(() => document.documentElement.outerHTML)",
    innerText: "tab.getText()", textContent: "tab.getText()", innerHTML: "tab.getMarkdown() or tab.evaluate(() => document.body.innerHTML)", waitForTimeout: "cua.sleep(ms)", waitForSelector: "tab.locator(css).waitFor()",
    waitForRequest: "tab.waitForResponse(url) or tab.requests()", network: "tab.requests()", networkLog: "tab.requests()", getRequests: "tab.requests()", waitForEvent: "tab.waitForPopup(action), tab.waitForDownload(action) or tab.waitForResponse(url)", waitFor: "tab.waitForText(text), tab.waitForFunction(fn) or locator.waitFor()",
    search: "tab.find(text)", findText: "tab.find(text)", getContent: "tab.getMarkdown()", text: "tab.getText()", markdown: "tab.getMarkdown()", table: "tab.getTable()",
    waitForNavigation: "tab.waitForURL(matcher) or tab.waitForLoadState()", fill: "tab.locator(css).fill(value) or tab.setValue(target, value)",
    type: "tab.typeText(target, text)", press: "tab.pressKey(target, key)", keyboard: "tab.pressKey(target, key) or tab.typeText(target, text)",
    mouse: "tab.click(target) or tab.drag(from, to)", goBack: "tab.back()", goForward: "tab.forward()", bringToFront: "tab.activate()",
    $: "tab.locator(css)", $$: "tab.locator(css).all()", querySelector: "tab.locator(css)", querySelectorAll: "tab.locator(css).all()",
    getByAltText: "tab.locator('[alt=\"…\"]')", getByTitle: "tab.locator('[title=\"…\"]')", selectOption: "tab.setValue(target, option) or locator.selectOption(option)",
    setInputFiles: "tab.uploadFiles(target, paths)", dblclick: "tab.click(target, { clickCount: 2 })",
  };
  const LOCATOR_HINTS = {
    screenshot: "locator.getScreenshot()", text: "locator.getText()", snapshot: "locator.getAXState()", ariaSnapshot: "locator.getAXState()", isHidden: "!(await locator.isVisible())", isDisabled: "!(await locator.isEnabled())", clear: "locator.fill(\"\")",
    tap: "locator.click()", innerHTML: "locator.evaluate(el => el.innerHTML)", getByAltText: "locator.locator('[alt=\"…\"]')", getByTitle: "locator.locator('[title=\"…\"]')",
    allInnerTexts: "locator.getText()", allTextContents: "locator.getText()", and: "locator.filter({ hasText })", or: "two locators",
    uploadFiles: "locator.setInputFiles(paths)", setValue: "locator.fill(value)", typeText: "locator.type(text)", pressKey: "locator.press(key)",
  };

  const STEPS = Symbol("steps");
  // What an action is about, for Rust: an index, [x, y], a locator, or nothing.
  const aim = target => target?.[STEPS]?.() ?? target ?? null;
  const optional = value => (value === undefined ? undefined : pattern(value));
  // An expression that calls a function of the agent in the page.
  const inPage = (code, argument) => (typeof code === "function" ? `(${code})(${argument === undefined ? "" : JSON.stringify(argument)})` : String(code));
  // (target?, options?) of the methods that read.
  function about(first, second) {
    if (first === undefined || first === null) return [null, second ?? {}];
    if (first[STEPS] || typeof first !== "object" || Array.isArray(first)) return [first, second ?? {}];
    return [null, first];
  }
  // (action?, options?) of the waits that take the action that causes what they wait for.
  const after = (action, options) => (typeof action === "function" ? [action, options] : [async () => {}, action]);

  // `openPopup` waits for a tab that an action opens, `showNotes` prints what is known about
  // the site before its first state, and `onClose` is told when this tab is gone.
  return ({ id, openPopup, showNotes, onClose }) => {
    const act = async (what, fields, options) => answer(await request("useTab", { tab: id, action: { do: what, ...fields } }), options);
    // The same for what prints a part of the page.
    async function look(what, fields, options) {
      const result = await request("useTab", { tab: id, action: { do: what, ...fields } });
      if (options.emit !== false) showNotes({ tab: id });
      return answer(result, options);
    }
    const wait = options => ({ timeoutMs: timeout(options), intervalMs: options?.intervalMs });
    const load = options => ({ waitUntil: options?.waitUntil, timeoutMs: timeout(options) });

    async function observe(options = {}) {
      const result = await request("observeTab", { tab: id, options: { ...options, root: options.root === undefined ? undefined : aim(options.root) } });
      if (options.emit !== false) showNotes({ tab: id });
      return answer(result);
    }
    const find = (text, { role, root, limit, secrets, emit } = {}) => look("find", { search: { text: text === null ? undefined : optional(text), role, root: aim(root), limit, secrets } }, { emit });
    async function read(format, first, second) {
      const [target, { offset, maxChars, links, secrets, emit }] = about(first, second);
      return look("text", { target: aim(target), format, part: { offset, maxChars, links, secrets } }, { emit });
    }
    async function table(first, second) {
      const [target, { maxRows, secrets, emit }] = about(first, second);
      return look("table", { target: aim(target), maxRows, secrets }, { emit });
    }
    async function screenshot({ path, emit, ...options } = {}) {
      const image = await request("pictureTab", { tab: id, options: { ...options, target: aim(options.target) }, path });
      if (emit !== false) await nodeRepl.emitImage(image);
      return image;
    }

    function locate(steps, name) {
      const add = (by, called, args, fields) => locate([...steps, { by, ...fields }], `${name}.${called}(${args.map(value => (typeof value === "string" ? JSON.stringify(value) : host.inspect(value))).join(", ")})`);
      const at = options => ({ steps, name, timeoutMs: timeout(options), visible: options?.visible });
      const inspect = options => act("inspect", { target: at(options) });
      const set = (value, options) => act("setValue", { target: at(options), value: String(value) });
      const locator = {
        [STEPS]: at,
        locator: css => add("css", "locator", [css], { css: String(css) }),
        getByRole: (...args) => add("role", "getByRole", args, { ...args[1], role: String(args[0]), name: optional(args[1]?.name) }),
        getByText: (...args) => add("text", "getByText", args, { text: pattern(args[0]), exact: args[1]?.exact }),
        getByLabel: (...args) => add("label", "getByLabel", args, { text: pattern(args[0]), exact: args[1]?.exact }),
        getByPlaceholder: (...args) => add("placeholder", "getByPlaceholder", args, { text: pattern(args[0]), exact: args[1]?.exact }),
        getByTestId: id => add("testId", "getByTestId", [id], { id: String(id) }),
        filter: (options = {}) => add("filter", "filter", [options], { hasText: optional(options.hasText), hasNotText: optional(options.hasNotText) }),
        nth: index => add("nth", "nth", [index], { index }),
        first: () => add("nth", "first", [], { index: 0 }),
        last: () => add("nth", "last", [], { index: -1 }),

        count: () => act("count", { locator: at() }),
        all: async () => Array.from({ length: await locator.count() }, (_, index) => locator.nth(index)),
        describe: () => act("describe", { locator: at() }),
        index: options => act("index", { target: at(options) }),
        innerText: async options => (await inspect(options)).text,
        textContent: options => act("textContent", { target: at(options) }),
        inputValue: async options => (await inspect(options)).value,
        getAttribute: (name, options) => act("attribute", { target: at(options), name: String(name) }),
        isVisible: () => act("isVisible", { locator: at() }),
        isEnabled: async options => (await inspect(options)).enabled,
        isChecked: async options => (await inspect(options)).checked,
        boundingBox: options => act("boundingBox", { target: at(options) }),
        evaluate: (code, argument, options) => act("evaluateOn", { target: at(options), function: String(code), argument }),
        getAXState: options => observe({ ...options, root: locator }),
        getText: options => read("text", locator, options),
        getMarkdown: options => read("markdown", locator, options),
        getTable: options => table(locator, options),
        getScreenshot: options => screenshot({ ...options, target: locator }),
        find: (text, options) => find(text, { ...options, root: locator }),

        click: (options = {}) => act("click", { target: at(options), click: options }),
        dblclick: (options = {}) => act("click", { target: at(options), click: { ...options, clickCount: 2 } }),
        hover: options => act("hover", { target: at(options) }),
        focus: options => act("focus", { target: at(options) }),
        scrollIntoView: options => act("scrollIntoView", { target: at({ visible: false, ...options }) }),
        fill: (value, options) => act("fill", { target: at(options), value: String(value) }),
        selectOption: set,
        async check(options) { await set(true, options); },
        async uncheck(options) { await set(false, options); },
        async setChecked(checked, options) { await set(Boolean(checked), options); },
        press: (key, options) => act("pressKeys", { target: at(options), keys: [key].flat().map(String), durationMs: options?.durationMs }),
        type: (text, options) => act("typeText", { target: at(options), text: String(text), typing: { newline: options?.newline } }),
        pressSequentially: (text, options) => act("typeText", { target: at(options), text: String(text), typing: { perKey: true, delayMs: options?.delayMs ?? options?.delay, newline: options?.newline } }),
        setInputFiles: (files, options) => act("upload", { target: at(options), files: [files].flat().map(String) }),
        waitFor: options => act("waitForElement", { locator: at(options), state: options?.state }),
        toString: () => name,
      };
      return withHints(locator, "locator", LOCATOR_HINTS, "browser");
    }

    const requests = ({ url, type, failed, limit } = {}, since) => peek("requests", { tab: id, wanted: { url: optional(url), types: type === undefined ? undefined : [type].flat().map(String), failed, limit, since } });
    const page = locate([], "tab");
    const tab = {
      get id() { return id; },
      get browserId() { return "chrome"; },
      get dialog() { return answer(peek("dialog", { tab: id })); },

      getAXState: observe,
      find,
      getText: (target, options) => read("text", target, options),
      getMarkdown: (target, options) => read("markdown", target, options),
      getTable: table,
      getScreenshot: screenshot,
      getAXStateAndScreenshot: async (options = {}) => ({ state: await observe(options), screenshot: await screenshot(options) }),
      url: () => act("url"),
      title: () => act("title"),
      evaluate: (code, argument) => act("evaluate", { expression: inPage(code, argument) }),
      consoleLogs: ({ clear, level } = {}) => answer(peek("console", { tab: id, clear, level })),
      requests: options => answer(requests(options), options),
      responseBody: response => act("responseBody", { id: String(response?.id ?? response) }),
      cdp: (method, params, options) => act("cdp", { method: String(method), params: params ?? {}, sessionId: options?.sessionId }),

      click: (target, options) => act("click", { target: aim(target), click: options ?? {} }),
      hover: target => act("hover", { target: aim(target) }),
      drag: (from, to, options) => act("drag", { from: aim(from), to: aim(to), steps: options?.steps }),
      scroll: (target, direction, pages = 1) => act("scroll", { target: aim(target), direction, distance: pages }),
      typeText: (target, text, options = {}) => act("typeText", { target: aim(target), text: String(text), typing: options }),
      pressKey: (target, key, options) => act("pressKeys", { target: aim(target), keys: [key].flat().map(String), durationMs: options?.durationMs }),
      paste: (target, text, options) => act("paste", { target: aim(target), text: String(text), format: options?.format }),
      setValue: (target, value) => act("setValue", { target: aim(target), value: String(value) }),
      selectText: (target, text, options) => act("selectText", { target: aim(target), selection: { ...options, text: String(text) } }),
      performSecondaryAction: (target, action) => act("perform", { target: aim(target), action: String(action) }),
      uploadFiles: (target, files) => act("upload", { target: aim(target), files: [files].flat().map(String) }),

      goto: (url, options) => act("goto", { url: String(url), load: load(options) }),
      back: options => act("go", { steps: -1, load: load(options) }),
      forward: options => act("go", { steps: 1, load: load(options) }),
      reload: options => act("reload", { ignoreCache: options?.ignoreCache, load: load(options) }),
      activate: () => act("activate"),
      async close() { await request("closeTab", { tab: id }); onClose(id); },

      waitForLoadState: (state = "load", options) => act("waitForLoad", { state, wait: wait(options) }),
      waitForURL(url, options) {
        if (typeof url !== "function") return act("waitForUrl", { url: pattern(url), wait: wait(options) });
        const check = async () => { const now = await tab.url(); return (await url(now)) && now; };
        return poll(check, options, 150, "The URL did not match the function");
      },
      waitForText: (text, options) => act("waitForText", { text: pattern(text), gone: options?.gone, wait: wait(options) }),
      waitForFunction(code, ...rest) {
        // Playwright's order is (fn, arg, options). A function that takes no argument has no
        // use for one, so its second argument is the options.
        const takesArgument = rest.length > 1 || (typeof code === "function" && code.length > 0);
        const [argument, options] = takesArgument ? rest : [undefined, rest[0]];
        return act("waitForFunction", { expression: inPage(code, argument), wait: wait(options) });
      },
      waitForNetworkIdle: options => act("waitForNetworkIdle", { idleMs: options?.idleMs, wait: wait(options) }),
      async waitForResponse(url, first, second) {
        const [action, options] = after(first, second);
        const since = await act("moment");
        await action();
        if (typeof url !== "function") return act("waitForResponse", { url: pattern(url), since, body: options?.body, wait: wait(options) });
        const check = () => requests({ type: "all", limit: Number.MAX_SAFE_INTEGER }, since).value.find(response => response.ms !== undefined && url(response.url));
        const response = await poll(check, options, 50, "No response matched the function");
        return { ...response, body: options?.body === false ? undefined : await tab.responseBody(response.id).catch(() => undefined) };
      },
      async waitForDownload(first, second) {
        const [action, options] = after(first, second);
        const earlier = await act("earlierDownloads");
        await action();
        return act("waitForDownload", { earlier, wait: wait(options) });
      },
      waitForPopup(first, second) {
        const [action, options] = after(first, second);
        return openPopup(action, options);
      },

      handleNextDialog: ({ accept = true, promptText } = {}) => act("handleNextDialog", { accept: Boolean(accept), promptText: promptText === undefined ? undefined : String(promptText) }),
      dialogs: () => act("dialogs"),
      acceptDialog: promptText => act("closeDialog", { accept: true, promptText: promptText === undefined ? undefined : String(promptText) }),
      dismissDialog: () => act("closeDialog", { accept: false }),
      markDeliverable: () => act("keep", { reason: "deliverable" }),
      markHandoff: () => act("keep", { reason: "handoff" }),
      unmark: () => act("keep"),

      locator: page.locator,
      getByRole: page.getByRole,
      getByText: page.getByText,
      getByLabel: page.getByLabel,
      getByPlaceholder: page.getByPlaceholder,
      getByTestId: page.getByTestId,
      toString: () => `Tab ${id}`,
    };
    return withHints(tab, "tab", TAB_HINTS, "browser");
  };
}
