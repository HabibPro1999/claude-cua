//! Pasting without losing what the user had copied.

use crate::{error::MacError, script::Scripts};
use cua_desktop::PasteFormat;
use cua_observe::html_to_text;
use std::{fs::Permissions, os::unix::fs::PermissionsExt as _, time::Duration};
use tokio::time::sleep;

/// How long an app may take to read the pasteboard after the paste shortcut.
const PASTE: Duration = Duration::from_millis(350);

impl Scripts {
    /// Put a text on the pasteboard while `paste` runs, then put back what was there.
    pub(crate) async fn with_pasteboard(
        &self,
        text: &str,
        format: PasteFormat,
        paste: impl Future<Output = Result<(), MacError>>,
    ) -> Result<(), MacError> {
        let failed = |error: std::io::Error| MacError::Tool { program: "The pasteboard helper", message: error.to_string() };
        // Nobody else may read what the user has copied.
        let directory =
            tempfile::Builder::new().prefix("claude-cua-").permissions(Permissions::from_mode(0o700)).tempdir().map_err(failed)?;
        let file = directory.path().join("saved.json").display().to_string();
        let (name, plain) = match format {
            PasteFormat::Text => ("text", text.to_owned()),
            PasteFormat::Html => ("html", html_to_text(text)),
        };
        self.javascript(include_str!("pasteboard_set.js"), &[&*file, text, name, &plain]).await?;
        let pasted = paste.await;
        if pasted.is_ok() {
            sleep(PASTE).await;
        }
        self.javascript(include_str!("pasteboard_restore.js"), &[&file]).await?;
        pasted
    }
}
