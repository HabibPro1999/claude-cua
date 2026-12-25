//! What can go wrong. The messages are read by the model, so each one says what works instead.

/// Why an operation in a Mac app did not happen, or not completely.
#[derive(Debug, thiserror::Error)]
pub enum MacError {
    /// The runtime is not there.
    #[error("The Open Computer Use runtime is not installed. Run `npm install -g open-computer-use`, then claude-cua doctor.")]
    NotInstalled,
    /// The runtime does not start.
    #[error("The Open Computer Use runtime does not start: {0}. Run claude-cua doctor.")]
    Start(String),
    /// The runtime ended, or gave no usable answer.
    #[error("The Open Computer Use runtime failed: {0}. Read the state before trying again.")]
    Runtime(String),
    /// What the runtime says about a request that it refused.
    #[error("{0}")]
    Refused(String),
    /// The user has not allowed the scripts yet.
    #[error(
        "macOS did not allow the script to control the app. The user must allow the app that runs Claude Code (the terminal) in System Settings → Privacy & Security → Accessibility, and Automation → System Events."
    )]
    NotAllowed,
    /// A script failed.
    #[error("{0}")]
    Script(String),
    /// A tool of the system is missing or failed.
    #[error("{program} failed: {message}")]
    Tool {
        /// Its name.
        program: &'static str,
        /// What it said.
        message: String,
    },
    /// Too few names for a menu command.
    #[error("app.menu expects the menu and the item, for example app.menu(\"File\", \"Save\"). app.menuItems(\"File\") lists a menu.")]
    MenuPath,
    /// No such menu or item.
    #[error("No {what}. It has: {known}")]
    NoItem {
        /// What was asked for, and where.
        what: String,
        /// What there is.
        known: String,
    },
    /// The item cannot be used now.
    #[error("The menu item {0} is disabled right now.")]
    ItemDisabled(String),
    /// No window has this title.
    #[error("No window {title:?}. Windows: {known}")]
    NoWindow {
        /// What was asked for.
        title: String,
        /// The titles that there are.
        known: String,
    },
    /// The runtime knows letters, digits and named keys only.
    #[error(
        "The app runtime cannot press {key:?} with modifiers ({chord:?}): it has no punctuation keys. Run the menu command instead: app.menu(\"<Menu>\", \"<Item>\"), for example app.menu(\"<App name>\", \"Settings…\"); app.menuItems(\"<Menu>\") lists a menu."
    )]
    Punctuation {
        /// The key.
        key: String,
        /// All of the chord.
        chord: String,
    },
    /// The state has no picture.
    #[error("Screenshot unavailable for {0}. Run claude-cua doctor.")]
    NoPicture(String),
}
