//! expect: old-dialogs=false
var kept = await cua.getTab({ url: base + "/form.html?kept" }, { emit: false });
nodeRepl.write("old-dialogs=" + (await kept.getAXState({ emit: false })).includes("Dialog:"));
await kept.close();
