// A new session that binds a tab which already holds a frame of another site
// gets that frame with its first state.
//! reset
//! expect: \[\d+\] Iframe "Other origin"\n\s+\[\d+\] button "Cross button"
//! expect: field=by label and keys
var tab = await cua.getTab({ url: "/frames.html" }, { emit: false });
await tab.getAXState();
nodeRepl.write("field=" + await tab.getByRole("textbox", { name: "Cross field" }).inputValue());
