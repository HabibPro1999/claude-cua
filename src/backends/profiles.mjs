// Chrome profile discovery for the Open Browser Use extension. Each Chrome profile
// with the extension turned on runs its own native host and socket, so several
// profiles can be connected at the same time. These helpers name a connected host's
// profile and explain why a profile is not connected.
//
// resolveProfile is adapted from open-browser-use (resolveProfileForInstanceID),
// MIT License, Copyright (c) 2026 Leo. See THIRD_PARTY_NOTICES.md.

import { existsSync, readdirSync, readFileSync, statSync } from "node:fs";
import { homedir } from "node:os";
import path from "node:path";

export const EXTENSION_ID = "bgjoihaepiejlfjinojjfgokghnodnhd";
const MAX_LEVELDB_SCAN_BYTES = 8 * 1024 * 1024;
// Chrome sets this disable reason on an extension that another program installed,
// until the user turns it on in that profile.
export const DISABLE_EXTERNAL_EXTENSION = 8192;

/** Chrome user data directories to search, newest channel last. */
export function browserRoots(home = homedir(), env = process.env) {
  if (process.platform === "darwin") {
    return [
      { browser: "chrome", browserName: "Google Chrome", root: path.join(home, "Library/Application Support/Google/Chrome") },
      { browser: "chrome-beta", browserName: "Google Chrome Beta", root: path.join(home, "Library/Application Support/Google/Chrome Beta") },
    ];
  }
  if (process.platform === "win32") {
    const local = env.LOCALAPPDATA || path.join(home, "AppData", "Local");
    return [
      { browser: "chrome", browserName: "Google Chrome", root: path.join(local, "Google", "Chrome", "User Data") },
      { browser: "chrome-beta", browserName: "Google Chrome Beta", root: path.join(local, "Google", "Chrome Beta", "User Data") },
    ];
  }
  const config = env.CHROME_CONFIG_HOME || env.XDG_CONFIG_HOME || path.join(home, ".config");
  return [
    { browser: "chrome", browserName: "Google Chrome", root: env.CHROME_USER_DATA_DIR || path.join(config, "google-chrome") },
    { browser: "chrome-beta", browserName: "Google Chrome Beta", root: path.join(config, "google-chrome-beta") },
    { browser: "chrome-dev", browserName: "Google Chrome Dev", root: path.join(config, "google-chrome-unstable") },
    { browser: "chromium", browserName: "Chromium", root: path.join(config, "chromium") },
  ];
}

function readJson(file) {
  try { return JSON.parse(readFileSync(file, "utf8")); } catch { return null; }
}

/**
 * Profiles listed in Chrome's Local State. Chrome shows the account's given name for
 * a profile that still has its default name ("Person 1"), so two profiles can show the
 * same name; the directory and account tell them apart.
 */
export function readProfiles(root) {
  const cache = readJson(path.join(root.root, "Local State"))?.profile?.info_cache ?? {};
  const directories = new Set(Object.keys(cache));
  try {
    for (const entry of readdirSync(root.root)) if (entry === "Default" || /^Profile \d+$/.test(entry)) directories.add(entry);
  } catch { /* no such browser */ }
  return [...directories].map(directory => {
    const info = cache[directory] ?? {};
    const displayName = (info.is_using_default_name && info.gaia_given_name) || info.name || directory;
    return {
      browser: root.browser,
      browserName: root.browserName,
      root: root.root,
      directory,
      displayName,
      account: info.user_name || "",
      aliases: [info.name, info.gaia_name, info.gaia_given_name, info.user_name].filter(Boolean),
    };
  });
}

/** "Profile 3 \"Mohamed Habib\"", prefixed with the browser when it is not stable Chrome. */
export function profileLabel(profile) {
  if (!profile?.directory) return profile?.displayName ?? "unknown profile";
  const name = profile.displayName && profile.displayName !== profile.directory ? ` ${JSON.stringify(profile.displayName)}` : "";
  return `${profile.browser && profile.browser !== "chrome" ? `${profile.browserName}: ` : ""}${profile.directory}${name}`;
}

// Chrome stores disable reasons as a list (current) or as a bit mask (older versions).
function disableReasons(profileDir, extensionId) {
  for (const file of ["Secure Preferences", "Preferences"]) {
    const settings = readJson(path.join(profileDir, file))?.extensions?.settings?.[extensionId];
    if (!settings) continue;
    const reasons = settings.disable_reasons;
    if (Array.isArray(reasons)) return reasons.filter(Number.isInteger);
    if (Number.isInteger(reasons) && reasons > 0) {
      const bits = [];
      for (let bit = 1; bit <= reasons; bit *= 2) if (reasons & bit) bits.push(bit);
      return bits;
    }
    return settings.state === 0 ? [1] : [];
  }
  return [];
}

/** Every profile that has the extension installed, and whether Chrome has it turned on. */
export function installedProfiles({ roots = browserRoots(), extensionId = EXTENSION_ID } = {}) {
  const out = [];
  for (const root of roots) {
    for (const profile of readProfiles(root)) {
      const dir = path.join(root.root, profile.directory);
      if (!existsSync(path.join(dir, "Extensions", extensionId))) continue;
      const reasons = disableReasons(dir, extensionId);
      out.push({ ...profile, enabled: reasons.length === 0, disableReasons: reasons });
    }
  }
  return out;
}

/**
 * The profile whose extension storage holds this instance id. The extension writes a
 * random instance id to chrome.storage.local, and LevelDB keeps the string verbatim in
 * that profile's .log/.ldb files, so the host does not need to know its profile.
 */
export function resolveProfile(instanceId, { roots = browserRoots(), extensionId = EXTENSION_ID } = {}) {
  if (!instanceId) return null;
  const needle = Buffer.from(instanceId, "utf8");
  for (const root of roots) {
    for (const profile of readProfiles(root)) {
      const storage = path.join(root.root, profile.directory, "Local Extension Settings", extensionId);
      let entries;
      try { entries = readdirSync(storage); } catch { continue; }
      for (const name of entries) {
        if (!name.endsWith(".log") && !name.endsWith(".ldb")) continue;
        const file = path.join(storage, name);
        try {
          if (statSync(file).size > MAX_LEVELDB_SCAN_BYTES) continue;
          if (readFileSync(file).includes(needle)) return profile;
        } catch { /* file rotated while reading */ }
      }
    }
  }
  return null;
}

/**
 * Profiles that match a selector: a directory ("Profile 3"), a shown or account name,
 * or an account email. A directory match wins; names can be ambiguous.
 */
export function matchProfiles(selector, profiles) {
  const wanted = String(selector ?? "").trim().toLowerCase();
  if (!wanted) return [];
  const byDirectory = profiles.filter(profile => profile.directory?.toLowerCase() === wanted);
  if (byDirectory.length) return byDirectory;
  return profiles.filter(profile => [profile.displayName, profileLabel(profile), ...(profile.aliases ?? [])]
    .some(name => typeof name === "string" && name.toLowerCase() === wanted));
}
