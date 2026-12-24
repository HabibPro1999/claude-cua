import assert from "node:assert/strict";
import { mkdirSync, mkdtempSync, rmSync, writeFileSync } from "node:fs";
import { createServer } from "node:net";
import { tmpdir } from "node:os";
import path from "node:path";
import { after, before, test } from "node:test";
import { BrowserBackend } from "../../src/backends/browser.mjs";
import { EXTENSION_ID, installedProfiles, matchProfiles, readProfiles, resolveProfile } from "../../src/backends/profiles.mjs";

const DEFAULT_ID = "11111111-aaaa-4bbb-8ccc-000000000001";
const WORK_ID = "22222222-aaaa-4bbb-8ccc-000000000002";

// A Chrome user data directory with two profiles that both show "Mohamed Habib":
// Default (signed in, default name) and Profile 3 (extension turned off by Chrome).
function chromeFixture(root) {
  writeFileSync(path.join(root, "Local State"), JSON.stringify({
    profile: {
      info_cache: {
        Default: { name: "Person 1", is_using_default_name: true, gaia_given_name: "Mohamed Habib", gaia_name: "Mohamed Habib Soula", user_name: "me@example.com" },
        "Profile 3": { name: "Mohamed Habib", is_using_default_name: false },
        "Profile 6": { name: "Budgywell", user_name: "app@example.com" },
      },
    },
  }));
  const profile = (dir, { instanceId, disableReasons }) => {
    mkdirSync(path.join(root, dir, "Extensions", EXTENSION_ID, "1.0.0_0"), { recursive: true });
    const storage = path.join(root, dir, "Local Extension Settings", EXTENSION_ID);
    mkdirSync(storage, { recursive: true });
    if (instanceId) writeFileSync(path.join(storage, "000003.log"), Buffer.concat([Buffer.from([0, 1, 2]), Buffer.from(`"extensionInstanceId""${instanceId}"`), Buffer.from([9])]));
    writeFileSync(path.join(root, dir, "Secure Preferences"), JSON.stringify({ extensions: { settings: { [EXTENSION_ID]: { disable_reasons: disableReasons } } } }));
  };
  profile("Default", { instanceId: DEFAULT_ID, disableReasons: [] });
  profile("Profile 3", { instanceId: WORK_ID, disableReasons: [] });
  profile("Profile 6", { disableReasons: [8192] });
}

// A fake Open Browser Use host plus extension on a Unix socket (4-byte length + JSON).
function fakeHost(socketPath, { instanceId, tabs, nextTabId }) {
  const calls = [];
  const sessionTabs = new Set();
  const server = createServer(socket => {
    let buffer = Buffer.alloc(0);
    socket.on("data", chunk => {
      buffer = Buffer.concat([buffer, chunk]);
      while (buffer.length >= 4) {
        const length = buffer.readUInt32LE(0);
        if (buffer.length < 4 + length) return;
        const message = JSON.parse(buffer.subarray(4, 4 + length).toString("utf8"));
        buffer = buffer.subarray(4 + length);
        calls.push({ method: message.method, params: message.params });
        let result = {};
        if (message.method === "getInfo") result = { name: "Open Browser Use Chrome", version: "1.0.0", metadata: { extensionId: EXTENSION_ID, extensionInstanceId: instanceId } };
        else if (message.method === "getUserTabs") result = tabs;
        else if (message.method === "getTabs") result = tabs.filter(tab => sessionTabs.has(tab.id));
        else if (message.method === "createTab") { const tab = { id: nextTabId++, title: "", url: "about:blank" }; tabs.push(tab); sessionTabs.add(tab.id); result = tab; }
        else if (message.method === "claimUserTab") { sessionTabs.add(message.params.tabId); result = tabs.find(tab => tab.id === message.params.tabId); }
        else if (message.method === "executeCdp") result = { ok: true };
        else if (message.method === "finalizeTabs") result = { closed: [...sessionTabs] };
        const payload = Buffer.from(JSON.stringify({ jsonrpc: "2.0", id: message.id, result }));
        const header = Buffer.alloc(4);
        header.writeUInt32LE(payload.length, 0);
        socket.write(Buffer.concat([header, payload]));
      }
    });
  });
  return new Promise(resolve => server.listen(socketPath, () => resolve({ server, calls, methods: () => calls.map(call => call.method) })));
}

let dir, roots, socketDir, home, work, backend;

before(async () => {
  dir = mkdtempSync(path.join(tmpdir(), "cua-"));
  const root = path.join(dir, "chrome");
  mkdirSync(root);
  chromeFixture(root);
  roots = [{ browser: "chrome", browserName: "Google Chrome", root }];
  socketDir = path.join(dir, "s");
  mkdirSync(socketDir);
  home = await fakeHost(path.join(socketDir, "a.sock"), { instanceId: DEFAULT_ID, tabs: [{ id: 101, title: "YouTube", url: "https://www.youtube.com/watch?v=1" }], nextTabId: 150 });
  work = await fakeHost(path.join(socketDir, "b.sock"), { instanceId: WORK_ID, tabs: [{ id: 201, title: "(55) WhatsApp", url: "https://web.whatsapp.com/" }], nextTabId: 250 });
  writeFileSync(path.join(socketDir, "stale.sock"), ""); // a host that exited without cleanup
  writeFileSync(path.join(socketDir, "active.json"), JSON.stringify({ socketPath: path.join(socketDir, "a.sock") }));
  backend = new BrowserBackend({ sessionId: "test-session", onEvent: () => {}, socketDir, roots, stateDir: null });
});

after(() => {
  backend?.close();
  home?.server.close();
  work?.server.close();
  rmSync(dir, { recursive: true, force: true });
});

test("profile names follow Chrome: a default-named profile shows the account's given name", () => {
  const profiles = readProfiles(roots[0]);
  assert.equal(profiles.find(profile => profile.directory === "Default").displayName, "Mohamed Habib");
  assert.equal(profiles.find(profile => profile.directory === "Profile 3").displayName, "Mohamed Habib");
});

test("an instance id resolves to the profile whose extension storage holds it", () => {
  assert.equal(resolveProfile(WORK_ID, { roots }).directory, "Profile 3");
  assert.equal(resolveProfile("33333333-0000-0000-0000-000000000000", { roots }), null);
});

test("installed profiles report a Chrome-disabled extension", () => {
  const installed = installedProfiles({ roots });
  assert.deepEqual(installed.map(profile => [profile.directory, profile.enabled]).sort(), [["Default", true], ["Profile 3", true], ["Profile 6", false]]);
  assert.deepEqual(installed.find(profile => profile.directory === "Profile 6").disableReasons, [8192]);
});

test("profile selectors: a shared name is ambiguous, a directory or email is not", () => {
  const profiles = readProfiles(roots[0]);
  assert.equal(matchProfiles("Mohamed Habib", profiles).length, 2);
  assert.equal(matchProfiles("profile 3", profiles)[0].directory, "Profile 3");
  assert.equal(matchProfiles("me@example.com", profiles)[0].directory, "Default");
});

test("tabs of all connected profiles are listed with their profile", async () => {
  const tabs = await backend.request("getUserTabs");
  assert.deepEqual(tabs.map(tab => [tab.id, tab.profile]).sort(), [[101, 'Default "Mohamed Habib"'], [201, 'Profile 3 "Mohamed Habib"']]);
  const profiles = await backend.listProfiles();
  assert.deepEqual(profiles.map(profile => [profile.directory, profile.connected, Boolean(profile.default)]).sort(), [["Default", true, true], ["Profile 3", true, false], ["Profile 6", false, false]]);
});

test("a tab call goes to the profile that owns the tab", async () => {
  await backend.request("executeCdp", { tabId: 201, method: "Runtime.evaluate", commandParams: { expression: "1" } });
  assert.deepEqual(work.calls.filter(call => call.method === "attach" || call.method === "executeCdp").map(call => call.params.tabId ?? call.params.target.tabId), [201, 201]);
  assert.equal(home.methods().includes("executeCdp"), false);
});

test("new tabs open in the default profile, or in the profile you name, after the session name", async () => {
  await backend.request("nameSession", { name: "🤖 Claude" });
  const plain = await backend.request("createTab");
  assert.equal(plain.id, 150);
  const named = await backend.request("createTab", { profile: "Profile 3" });
  assert.equal(named.id, 250);
  assert.equal(named.profile, 'Profile 3 "Mohamed Habib"');
  const workMethods = work.methods();
  assert.ok(workMethods.lastIndexOf("nameSession") < workMethods.lastIndexOf("createTab"));
  await backend.request("executeCdp", { tabId: 250, method: "Page.enable" });
  assert.equal(work.calls.at(-1).params.target.tabId, 250);
});

test("a name that two profiles share is refused, and a turned-off profile says how to fix it", async () => {
  await assert.rejects(backend.request("createTab", { profile: "Mohamed Habib" }), error => {
    assert.match(error.message, /^2 connected Chrome profiles match "Mohamed Habib"; pass the directory instead/);
    assert.match(error.message, /\n- Default "Mohamed Habib" \(me@example.com\)/);
    assert.match(error.message, /\n- Profile 3 "Mohamed Habib"/);
    return true;
  });
  await assert.rejects(backend.request("createTab", { profile: "Budgywell" }), /turned off \(Chrome waits for the user to approve it\).*chrome:\/\/extensions/);
});

test("finalize releases the session in every profile it used", async () => {
  await backend.finalize();
  assert.ok(home.methods().includes("finalizeTabs"));
  assert.ok(work.methods().includes("finalizeTabs"));
});
