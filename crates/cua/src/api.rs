//! What the model works with: the texts it reads and the `cua` global.

/// For the MCP client, before any call.
pub(crate) const INSTRUCTIONS: &str = include_str!("docs/instructions.md");
/// The description of the `js` tool.
pub(crate) const JS: &str = include_str!("docs/js.md");
/// The description of the `js_reset` tool.
pub(crate) const RESET: &str = include_str!("docs/reset.md");

/// A function that defines the globals of a session, given the host object.
pub(crate) fn globals() -> String {
    // Printed by the first call that needs them.
    let docs = serde_json::json!({
        "core": include_str!("docs/core.md"),
        "apps": include_str!("docs/apps.md"),
        "browser": include_str!("docs/browser.md"),
    });
    let [tools, app, tab, cua] =
        [include_str!("api/tools.js"), include_str!("api/app.js"), include_str!("api/tab.js"), include_str!("api/cua.js")];
    format!(
        "host => {{ const tools = ({tools}\n)(host); const app = ({app}\n)(tools); const tab = ({tab}\n)(tools); ({cua}\n)(tools, app, tab, {docs}); }}"
    )
}
