// `const status` repeats a name that the "locators" step declared with var.
//! expect: regex-label=re@x\.y
//! expect: regex-placeholder=1
//! expect: described=tab\.getByLabel\(/nothing like this/\) matched no elements
//! expect: hint=tab\.screenshot does not exist\. Use tab\.getScreenshot\(\)
//! expect: locator-hint=locator\.isHidden does not exist
//! expect: cua-hint=cua\.newTab does not exist\. Use cua\.createBrowserTab
const status = tab.getByRole("status");
await tab.getByLabel(/^Em/).fill("re@x.y");
nodeRepl.write("regex-label=" + await tab.getByLabel("Email").inputValue());
nodeRepl.write("regex-placeholder=" + await tab.getByPlaceholder(/EXAMPLE\.com$/i).count());
try { await tab.getByLabel(/nothing like this/).click({ timeoutMs: 300 }); } catch (e) { nodeRepl.write("described=" + e.message); }
try { await tab.screenshot(); } catch (e) { nodeRepl.write("hint=" + e.message); }
try { await status.isHidden(); } catch (e) { nodeRepl.write("locator-hint=" + e.message); }
try { cua.newTab("x"); } catch (e) { nodeRepl.write("cua-hint=" + e.message); }
