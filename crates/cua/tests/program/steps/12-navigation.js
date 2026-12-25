//! expect: Second Page
//! expect: You arrived
//! expect: back=CUA Test Page
//! reject: changes since the last state
await tab.getByRole("link", { name: "Go to second page" }).click();
await tab.getAXState();
await tab.back();
nodeRepl.write("back=" + await tab.title());
