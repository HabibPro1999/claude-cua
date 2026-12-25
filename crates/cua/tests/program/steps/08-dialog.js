//! expect: first=Kept
//! expect: Dialog: confirm "Delete everything\?" → dismissed
//! expect: second=Deleted
await tab.getByRole("button", { name: "Delete all" }).click();
nodeRepl.write("first=" + await tab.getByRole("status").innerText());
await tab.getAXState({ disableDiffing: true, emit: false }).then(s => nodeRepl.write(s.split("\n").slice(0, 3).join("\n")));
await tab.handleNextDialog({ accept: true });
await tab.getByRole("button", { name: "Delete all" }).click();
nodeRepl.write("second=" + await tab.getByRole("status").innerText());
