//! reset
//! expect: rebound=CUA Test Page
var tabs = await cua.listTabs({ emit: false });
var mine = tabs.find(t => t.session && t.url.startsWith(base));
var tab = await cua.getTab(mine.id, { emit: false });
nodeRepl.write("rebound=" + await tab.title());
