//! The Chrome profiles of the user. Each profile in which the extension is turned on starts
//! its own native host, so several can be connected. The host does not know its profile: what
//! is here finds its name, and why a profile is not connected.
//!
//! Finding a profile by the instance id of its extension is adapted from open-browser-use, MIT
//! License, Copyright (c) 2026 Leo. See `THIRD_PARTY_NOTICES.md`.

use serde::Deserialize;
use serde_json::Value;
use std::{
    collections::BTreeMap,
    env, fmt, fs,
    path::{Path, PathBuf},
};

pub(crate) const EXTENSION: &str = "bgjoihaepiejlfjinojjfgokghnodnhd";
/// Larger files of the extension's storage are not searched.
const MAX_STORAGE: u64 = 8 * 1024 * 1024;
/// Chrome turns off an extension that another program installed until the user allows it.
const NOT_YET_ALLOWED: u64 = 8192;

/// One browser of the Chrome family and where it keeps its profiles.
#[derive(Clone, Debug)]
pub struct Browser {
    /// A short name, such as "chrome-beta".
    pub id: &'static str,
    /// The name that the user knows.
    pub name: &'static str,
    /// The user data directory.
    pub directory: PathBuf,
}

impl Browser {
    /// The browsers whose data can be on this machine.
    #[must_use]
    pub fn all() -> Vec<Self> {
        let home = env::home_dir().unwrap_or_default();
        let browser = |id, name, directory| Self { id, name, directory };
        if cfg!(target_os = "macos") {
            let support = home.join("Library/Application Support/Google");
            return vec![
                browser("chrome", "Google Chrome", support.join("Chrome")),
                browser("chrome-beta", "Google Chrome Beta", support.join("Chrome Beta")),
            ];
        }
        let variable = |name| env::var_os(name).filter(|value| !value.is_empty()).map(PathBuf::from);
        let config = variable("CHROME_CONFIG_HOME").or_else(|| variable("XDG_CONFIG_HOME")).unwrap_or_else(|| home.join(".config"));
        vec![
            browser("chrome", "Google Chrome", variable("CHROME_USER_DATA_DIR").unwrap_or_else(|| config.join("google-chrome"))),
            browser("chrome-beta", "Google Chrome Beta", config.join("google-chrome-beta")),
            browser("chrome-dev", "Google Chrome Dev", config.join("google-chrome-unstable")),
            browser("chromium", "Chromium", config.join("chromium")),
        ]
    }

    /// The profiles that Chrome's own list or a directory shows.
    pub(crate) fn profiles(&self) -> Vec<Profile> {
        let state: LocalState = read_json(&self.directory.join("Local State")).unwrap_or_default();
        let mut known = state.profile.info_cache;
        for entry in fs::read_dir(&self.directory).into_iter().flatten().flatten() {
            let name = entry.file_name().to_string_lossy().into_owned();
            let is_numbered = name.strip_prefix("Profile ").is_some_and(|number| number.parse::<u32>().is_ok());
            if name == "Default" || is_numbered {
                known.entry(name).or_default();
            }
        }
        known.into_iter().map(|(directory, info)| Profile::new(self, directory, info)).collect()
    }
}

#[derive(Default, Deserialize)]
#[serde(default)]
struct LocalState {
    profile: ProfileList,
}

#[derive(Default, Deserialize)]
#[serde(default)]
struct ProfileList {
    info_cache: BTreeMap<String, Info>,
}

#[derive(Default, Deserialize)]
#[serde(default)]
struct Info {
    name: String,
    is_using_default_name: bool,
    gaia_name: String,
    gaia_given_name: String,
    user_name: String,
}

/// A profile. Two of them can show the same name: the directory tells them apart.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Profile {
    /// The short name of the browser.
    pub browser: &'static str,
    browser_name: &'static str,
    path: PathBuf,
    /// The directory inside the browser's own, such as "Profile 3".
    pub directory: String,
    /// What Chrome shows: for a profile without a name of its own, the name of the account.
    pub name: String,
    /// The email address of the account, or nothing.
    pub account: String,
    aliases: [String; 3],
}

/// Such as `Profile 3 "Work"`, after the browser when it is not the usual Chrome.
impl fmt::Display for Profile {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        if self.browser != "chrome" {
            write!(f, "{}: ", self.browser_name)?;
        }
        f.write_str(&self.directory)?;
        if self.name == self.directory { Ok(()) } else { write!(f, " {:?}", self.name) }
    }
}

/// Whether the extension runs in a profile that has it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Extension {
    On,
    Off { waits_for_the_user: bool },
}

impl Profile {
    fn new(browser: &Browser, directory: String, info: Info) -> Self {
        let Info { name, is_using_default_name, gaia_name, gaia_given_name, user_name: account } = info;
        let shown = if is_using_default_name && !gaia_given_name.is_empty() { &gaia_given_name } else { &name };
        Self {
            browser: browser.id,
            browser_name: browser.name,
            path: browser.directory.join(&directory),
            name: if shown.is_empty() { directory.clone() } else { shown.clone() },
            directory,
            account,
            aliases: [name, gaia_name, gaia_given_name],
        }
    }

    /// The profile as messages list it: with the account, which is never the same twice.
    pub(crate) fn describe(&self) -> String {
        if self.account.is_empty() { self.to_string() } else { format!("{self} ({})", self.account) }
    }

    /// The state of the extension, or `None` when this profile does not have it.
    pub(crate) fn extension(&self) -> Option<Extension> {
        if !self.path.join("Extensions").join(EXTENSION).exists() {
            return None;
        }
        let settings = ["Secure Preferences", "Preferences"].into_iter().find_map(|file| {
            let preferences: Value = read_json(&self.path.join(file))?;
            preferences.pointer(&format!("/extensions/settings/{EXTENSION}")).cloned()
        });
        let Some(settings) = settings else { return Some(Extension::On) };
        let (is_off, waits_for_the_user) = match &settings["disable_reasons"] {
            Value::Array(reasons) => (!reasons.is_empty(), reasons.iter().any(|reason| reason.as_u64() == Some(NOT_YET_ALLOWED))),
            // Older versions of Chrome add the reasons up.
            Value::Number(reasons) => {
                let reasons = reasons.as_u64().unwrap_or_default();
                (reasons != 0, reasons & NOT_YET_ALLOWED != 0)
            }
            _ => (settings["state"].as_u64() == Some(0), false),
        };
        Some(if is_off { Extension::Off { waits_for_the_user } } else { Extension::On })
    }

    /// Whether the storage of the extension holds this instance id, which it wrote itself.
    fn stores(&self, extension: &str, instance: &str) -> bool {
        let storage = self.path.join("Local Extension Settings").join(extension);
        fs::read_dir(storage).into_iter().flatten().flatten().any(|entry| {
            let file = entry.path();
            file.extension().is_some_and(|extension| extension == "log" || extension == "ldb")
                && entry.metadata().is_ok_and(|file| file.len() <= MAX_STORAGE)
                && fs::read(file).is_ok_and(|content| String::from_utf8_lossy(&content).contains(instance))
        })
    }

    fn has_name(&self, wanted: &str) -> bool {
        let names = [&self.name, &self.account].into_iter().chain(&self.aliases);
        names.map(|name| name.to_lowercase()).any(|name| name == wanted) || self.to_string().to_lowercase() == wanted
    }
}

/// The profile in which this instance of the extension runs.
pub(crate) fn with_instance(browsers: &[Browser], extension: &str, instance: &str) -> Option<Profile> {
    browsers.iter().flat_map(Browser::profiles).find(|profile| profile.stores(extension, instance))
}

/// The entries whose profile a directory, a shown name or an email address means. A directory
/// means one profile; a name can mean several.
pub(crate) fn matching<'a, T>(entries: &'a [T], wanted: &str, profile: impl Fn(&T) -> &Profile) -> Vec<&'a T> {
    let wanted = wanted.trim().to_lowercase();
    let by_directory: Vec<_> = entries.iter().filter(|entry| profile(entry).directory.to_lowercase() == wanted).collect();
    if by_directory.is_empty() && !wanted.is_empty() {
        return entries.iter().filter(|entry| profile(entry).has_name(&wanted)).collect();
    }
    by_directory
}

fn read_json<T: for<'de> Deserialize<'de>>(file: &Path) -> Option<T> {
    serde_json::from_slice(&fs::read(file).ok()?).ok()
}
