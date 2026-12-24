//! Keeping the user's focus where it is.
//!
//! A dialog that an action opens takes the focus. When the user was in another app, they get
//! it back, so that what they are typing does not land in the dialog.

use crate::compositor::{Compositor, FocusChanges, Window, lua};
use std::time::Duration;
use tokio::sync::oneshot;

/// How long after an action a dialog still counts as opened by it.
const AFTERWARDS: Duration = Duration::from_secs(1);

/// Watches the focus while it exists, and a moment longer.
#[derive(Debug)]
pub(crate) struct FocusGuard {
    /// Dropped with the guard, which starts the last moment.
    _acting: oneshot::Sender<()>,
}

impl FocusGuard {
    /// Watch while something is done to `target` and the user is in `active`. Without the
    /// event socket there is nothing to watch, and the action goes on.
    pub(crate) async fn new(compositor: &Compositor, target: &Window, active: Option<&Window>) -> Option<Self> {
        let active = active.filter(|active| active.pid != target.pid)?;
        let changes = compositor.focus_changes().await.ok()?;
        let (acting, done) = oneshot::channel::<()>();
        let watch = keep(compositor.clone(), changes, target.clone(), active.address.clone());
        tokio::spawn(async move {
            let over = async {
                let _ = done.await;
                tokio::time::sleep(AFTERWARDS).await;
            };
            tokio::select! {
                () = watch => {}
                () = over => {}
            }
        });
        Some(Self { _acting: acting })
    }
}

/// Wait for the target app to take the focus, and give it back once. When the user goes
/// somewhere else themselves, that is their choice.
async fn keep(compositor: Compositor, mut changes: FocusChanges, target: Window, active: String) {
    while let Some(address) = changes.next().await {
        if address == active {
            continue;
        }
        let Ok(windows) = compositor.windows().await else { return };
        let Some(now) = windows.into_iter().find(|window| window.address == address) else { continue };
        if now.pid != target.pid {
            return;
        }
        // A dialog belongs on the workspace of its window. When it cannot be moved, the user
        // still gets the focus back.
        if now.address != target.address && now.workspace != target.workspace {
            let workspace = lua(&target.workspace.name);
            let there = format!(r#"hl.dsp.window.move({{ workspace = {workspace}, follow = false, window = "address:{address}" }})"#);
            let _ = compositor.dispatch(&there).await;
        }
        let _ = compositor.dispatch(&focus(&active)).await;
        return;
    }
}

/// The dispatcher that gives a window the focus.
pub(crate) fn focus(address: &str) -> String {
    format!(r#"hl.dsp.focus({{ window = "address:{address}" }})"#)
}
