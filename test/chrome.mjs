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
    // Check connectivity before opening a window that the test cannot close.
    await userTabs();
    execFileSync("google-chrome-stable", ["--new-tab", url], { timeout: 10000 });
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
