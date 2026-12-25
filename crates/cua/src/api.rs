//! What the model works with: the texts it reads and the `cua` global.

/// What differs between the desktops in texts that are otherwise the same.
struct Words {
    desktop: &'static str,
    /// The first call of someone who wants to work with an app.
    first_app: &'static str,
    /// How to find an app.
    apps: &'static str,
    /// The methods of an app.
    app: &'static str,
}

const HYPRLAND: Words = Words {
    desktop: "Omarchy (Hyprland)",
    first_app: r#"  await cua.listApps()                                                    // the running apps
  var app = await cua.getApp("zenity")                                    // bind one by its id"#,
    apps: "- cua.listApps({ emit? }) → [{ id }]   the running apps, the most recently used first
- cua.getApp(id, { emit? }) → App for a running app from cua.listApps(); prints its state",
    app: include_str!("docs/apps.md"),
};

const MAC: Words = Words {
    desktop: "macOS",
    first_app: r#"  var app = await cua.getApp("Notes")                                     // app name, bundle id, or path"#,
    apps: "- cua.listApps({ emit? }) → [{ id, displayName, isRunning, lastUsedDate?, useCount? }]
- cua.getApp(nameOrBundleIdOrPath, { emit? }) → App, which is started if it does not run; prints its state",
    app: include_str!("docs/apps_mac.md"),
};

const HERE: &Words = if cfg!(target_os = "macos") { &MAC } else { &HYPRLAND };

impl Words {
    fn fill_in(&self, text: &str) -> String {
        text.replace("{desktop}", self.desktop).replace("{first app}", self.first_app).replace("{apps}", self.apps)
    }
}

/// For the MCP client, before any call.
pub(crate) fn instructions() -> String {
    HERE.fill_in(include_str!("docs/instructions.md"))
}

/// The description of the `js` tool.
pub(crate) fn js() -> String {
    HERE.fill_in(include_str!("docs/js.md"))
}

/// The description of the `js_reset` tool.
pub(crate) const RESET: &str = include_str!("docs/reset.md");

/// A function that defines the globals of a session, given the host object.
pub(crate) fn globals() -> String {
    // Printed by the first call that needs them.
    let docs = serde_json::json!({
        "core": HERE.fill_in(include_str!("docs/core.md")),
        "apps": HERE.app,
        "browser": include_str!("docs/browser.md"),
    });
    let [tools, app, tab, cua] =
        [include_str!("api/tools.js"), include_str!("api/app.js"), include_str!("api/tab.js"), include_str!("api/cua.js")];
    format!(
        "host => {{ const tools = ({tools}\n)(host); const app = ({app}\n)(tools); const tab = ({tab}\n)(tools); ({cua}\n)(tools, app, tab, {docs}); }}"
    )
}

#[cfg(test)]
mod tests {
    use super::{HYPRLAND, MAC};

    #[test]
    fn the_texts_name_the_desktop() {
        for words in [HYPRLAND, MAC] {
            for text in [include_str!("docs/core.md"), include_str!("docs/js.md"), include_str!("docs/instructions.md")] {
                let filled = words.fill_in(text);
                assert_ne!(filled, text, "each of them has something to fill in");
                assert!(!["{desktop}", "{first app}", "{apps}"].iter().any(|gap| filled.contains(gap)), "{filled}");
            }
        }
    }
}
