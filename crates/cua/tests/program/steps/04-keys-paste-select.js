//! expect: keys=cmd\+enter pressed
//! expect: selection=one
//! expect: editor=.*<b>bold</b>
//! expect: notes=line  and two
await tab.getByLabel("Notes").fill("line one");
await tab.pressKey(await tab.getByLabel("Notes").index(), "cmd+Return");
nodeRepl.write("keys=" + await tab.getByRole("status").innerText());
await tab.selectText(await tab.getByLabel("Notes").index(), "one");
nodeRepl.write("selection=" + await tab.evaluate(() => { const t = document.getElementById("notes"); return t.value.slice(t.selectionStart, t.selectionEnd); }));
await tab.paste(await tab.getByLabel("Editor").index(), "<b>bold</b> text", { format: "html" });
nodeRepl.write("editor=" + await tab.getByLabel("Editor").evaluate(el => el.innerHTML));
await tab.typeText(await tab.getByLabel("Notes").index(), " and two");
nodeRepl.write("notes=" + await tab.getByLabel("Notes").inputValue());
