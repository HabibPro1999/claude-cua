//! expect: response=200,GET,fetch,42
//! expect: \d+ requests? in tab \d+(?s:.*)GET 200 fetch \d+ms {2}http://127\.0\.0\.1:\d+/slow\?ms=900
//! expect: body=\{"value":42\}
//! expect: documents=true
//! expect: timeout=No response matched "/never" within 400 ms
//! expect: shot=true
//! expect: clipboard=string
//! expect: download=/.*claude-cua-report.*\.txt
await tab.goto(base + "/data.html");
const response = await tab.waitForResponse("/slow", () => tab.getByRole("button", { name: "Load report" }).click());
nodeRepl.write("response=" + [response.status, response.method, response.type, response.body.value].join(","));
const logged = await tab.requests({ url: /slow/ });
nodeRepl.write("body=" + JSON.stringify(await tab.responseBody(logged.at(-1).id)));
nodeRepl.write("documents=" + (await tab.requests({ type: "document", emit: false })).some(entry => entry.url.endsWith("/data.html") && entry.status === 200));
try { await tab.waitForResponse("/never", { timeoutMs: 400 }); } catch (e) { nodeRepl.write("timeout=" + e.message); }
const file = require("node:path").join(require("node:os").tmpdir(), "claude-cua-e2e-shot.jpg");
await tab.getScreenshot({ path: file, emit: false });
nodeRepl.write("shot=" + (require("node:fs").statSync(file).size > 1000));
require("node:fs").rmSync(file);
nodeRepl.write("clipboard=" + typeof (await cua.readClipboard()));
await tab.goto(base + "/frames.html");
const download = await tab.waitForDownload(() => tab.getByRole("link", { name: "Download report" }).click(), { timeoutMs: 15000 });
nodeRepl.write("download=" + download.path);
require("node:fs").rmSync(download.path);
await tab.goto(base + "/form.html");
