//! expect: Note saved for 127\.0\.0\.1:\d+ in .*127\.0\.0\.1\.md
//! expect: That note is already in
//! expect: ---again\nNotes for Test site(?s:.*)The Save button is under the form\n- \(\d{4}-\d\d-\d\d\) Plan is a native select: use setValue\n
//! expect: refused=.*placeholder
//! expect: ---localhost\nNotes for localhost:\d+, kept(?s:.*)Reached through localhost
//! reject: Notes for Test site(?s:.*)---again
await cua.addNote(tab, "Plan is a native select: use setValue");
await cua.addNote(tab, "plan is a native select: use setValue");
await tab.getAXState({ disableDiffing: true });
nodeRepl.write("---again");
await cua.notes(tab);
try { await cua.addNote(tab, "token " + "a1".repeat(20)); } catch (e) { nodeRepl.write("refused=" + e.message); }
// A new session that binds without a state gets the notes with its first read.
var other = await cua.createBrowserTab("chrome", "http://localhost:" + new URL(await tab.url()).port + "/second.html", { emit: false });
await cua.addNote(other, "Reached through localhost");
nodeRepl.write("---localhost");
await other.find("page");
await other.close();
