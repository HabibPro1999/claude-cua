Run JavaScript in a persistent REPL (top-level await; top-level bindings persist until js_reset, and a name can be declared again in a later call) with a `cua` global that controls Omarchy (Hyprland) apps.

Start with one entry call. Its result includes the API reference and the initial UI state:
  await cua.listApps()                    // the running apps
  var app = await cua.getApp("zenity")    // bind one by its id and print its state

Then batch actions and end with an observation in the same call:
  await app.click(12); await app.typeText("hello"); await app.getAXState();

Wait with the API, not with sleep:
  await app.waitForText(/Done|Failed/, { timeoutMs: 240000 });   // with timeout_ms above it on this call

Element indices come from the latest getAXState() of that app. Later observations show only changed lines when that is shorter; indices of unchanged lines stay valid. Observation methods print their result (writing the same text again is skipped); use nodeRepl.write(value) for other output and await nodeRepl.emitImage(bytes) for images. Of Node.js there are fs, path and os (import or require); use the shell for anything else.

A call that reaches timeout_ms, or that the user interrupts, is stopped and keeps its bindings.
