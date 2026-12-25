Run JavaScript in a persistent REPL (top-level await; top-level bindings persist until js_reset, and a name can be declared again in a later call) with a `cua` global that controls Omarchy (Hyprland) apps and the user's real Chrome profiles.

Start with one entry call. Its result includes the API reference and the initial UI state:
  await cua.listApps()                                                    // the running apps
  var app = await cua.getApp("zenity")                                    // bind one by its id
  var tab = await cua.createBrowserTab("chrome", "https://example.com")  // new agent tab in Chrome
  var tab = await cua.getTab({ url: "https://mail.google.com/" })        // existing user tab, in any Chrome profile (see cua.listTabs())
  await cua.getState()                                                    // inventory of apps and Chrome tabs

Then batch actions and end with an observation in the same call:
  await app.click(12); await app.typeText("hello"); await app.getAXState();
  await tab.click(5); await tab.typeText(7, "query"); await tab.pressKey(null, "Return"); await tab.getAXState();
  await tab.getByRole("button", { name: "Save" }).click();

Read and wait with the API, not with evaluate and sleep:
  await tab.getMarkdown(tab.locator("main"));  await tab.getTable();  await tab.find("invoice");  await tab.getAXState({ viewport: true });
  await tab.waitForText(/Live|Failed/, { timeoutMs: 240000 });   // with timeout_ms above it on this call

Element indices come from the latest getAXState() of that app or tab. Later observations show only changed lines when that is shorter; indices of unchanged lines stay valid. Observation methods print their result (writing the same text again is skipped); use nodeRepl.write(value) for other output and await nodeRepl.emitImage(bytes) for images. Of Node.js there are fs, path and os (import or require); use the shell for anything else.

A call that reaches timeout_ms, or that the user interrupts, is stopped and keeps its bindings.
