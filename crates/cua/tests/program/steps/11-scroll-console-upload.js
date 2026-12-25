//! expect: scrollY>0=true
//! expect: logged=true
//! expect: upload=Uploaded second\.html|upload-blocked=File upload is blocked by Chrome
await tab.scroll(null, "down", 2);
nodeRepl.write("scrollY>0=" + (await tab.evaluate(() => scrollY) > 0));
nodeRepl.write("logged=" + tab.consoleLogs().some(l => l.text.includes("saved")));
try {
  await tab.getByLabel("Upload").setInputFiles([file]);
  nodeRepl.write("upload=" + await tab.locator("#upload-name").innerText());
} catch (e) { nodeRepl.write("upload-blocked=" + e.message); }
