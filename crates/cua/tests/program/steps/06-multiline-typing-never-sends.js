//! expect: chat="line one\\nline two" sent=0
//! expect: notes="a\\nb"
//! expect: after-return sent=1
//! expect: submit=Saved re@x\.y
const status = 1;
await tab.typeText(await tab.getByLabel("Message").index(), "line one\nline two");
nodeRepl.write("chat=" + JSON.stringify(await tab.getByLabel("Message").innerText()) + " sent=" + await tab.evaluate(() => window.sent));
await tab.getByLabel("Notes").fill("");
await tab.typeText(await tab.getByLabel("Notes").index(), "a\nb");
nodeRepl.write("notes=" + JSON.stringify(await tab.getByLabel("Notes").inputValue()));
await tab.pressKey(await tab.getByLabel("Message").index(), "Return");
nodeRepl.write("after-return sent=" + await tab.evaluate(() => window.sent));
await tab.typeText(await tab.getByLabel("Email").index(), "\n");
nodeRepl.write("submit=" + await tab.getByRole("status").innerText());
