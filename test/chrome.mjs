// Create a user tab outside the MCP session. Use the extension for inventory
// on Linux, where Chrome has no AppleScript interface.
import { execFileSync } from "node:child_process";
import { BrowserBackend } from "../src/backends/browser.mjs";

const osa = script => execFileSync("osascript", ["-e", script], { encoding: "utf8" }).trim();
const browser = () => new BrowserBackend({ sessionId: `fixture-${process.pid}`, onEvent() {}, stateDir: null });

export async function openUserTab(url) {
  if (process.platform === "darwin") {
    osa(`tell application "Google Chrome" to make new tab at end of tabs of window 1 with properties {URL:"${url}"}`);
  } else {
    // A tab that its session leaves behind belongs to the user from then on. Unlike a tab
    // that Chrome's command line opens, it does not take the focus.
    const backend = browser();
    try {
      const tab = await backend.request("createTab", {});
      await backend.request("executeCdp", { tabId: tab.id, method: "Page.navigate", commandParams: { url } });
      await backend.finalize([{ tabId: tab.id }]);
    } finally { backend.close(); }
  }
}

export async function userTabs() {
  const backend = browser();
  try { return await backend.request("getUserTabs"); }
  finally { backend.close(); }
}

export async function closeTestTabs(base) {
  if (process.platform === "darwin") {
    osa(`tell application "Google Chrome" to close (every tab of every window whose URL starts with "${base}/")`);
    return;
  }
  const backend = browser();
  try {
    for (const { id, url } of await backend.request("getUserTabs")) {
      if (!url?.startsWith(`${base}/`)) continue;
      await backend.request("claimUserTab", { tabId: id });
      await backend.request("executeCdp", { tabId: id, method: "Page.close" });
    }
  } finally { backend.close(); }
}

/** Run an expression in an open tab from outside its session, and give the tab back. */
export async function evaluateOutside(url, expression) {
  const backend = browser();
  try {
    const tab = (await backend.request("getUserTabs")).find(entry => entry.url === url);
    if (!tab) throw new Error(`no open tab has the URL ${url}`);
    await backend.request("claimUserTab", { tabId: tab.id });
    const { result } = await backend.request("executeCdp", { tabId: tab.id, method: "Runtime.evaluate", commandParams: { expression, returnByValue: true } });
    await backend.finalize();
    return result?.value;
  } finally { backend.close(); }
}
