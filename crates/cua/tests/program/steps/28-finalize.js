//! expect: left=0
await cua.finalizeTabs([]);
var left = (await cua.listTabs({ emit: false })).filter(t => t.url.startsWith(base));
nodeRepl.write("left=" + left.length);
