//! Which Hyprland session belongs to the user.
//!
//! An MCP host that was not started from the desktop (a systemd service, a server that
//! outlived a login) has no Hyprland variables, or those of a session that is gone. The
//! compositor leaves its process id and Wayland display in its runtime directory.

use std::{
    ffi::OsString,
    fs, io,
    path::{Path, PathBuf},
};

/// A running Hyprland session.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Session {
    runtime_dir: PathBuf,
    signature: String,
    display: String,
}

impl Session {
    /// The session this process belongs to, else the only one that is running.
    ///
    /// Several running sessions without a hint give `None`: the wrong desktop must not be used.
    #[must_use]
    pub fn find() -> Option<Self> {
        let runtime_dir = std::env::var_os("XDG_RUNTIME_DIR").filter(|dir| !dir.is_empty()).map_or_else(default_runtime_dir, PathBuf::from);
        let variable = |name| std::env::var(name).ok().filter(|value| !value.is_empty());
        let is_running = |pid: u32| Path::new("/proc").join(pid.to_string()).exists();
        Self::find_in(&runtime_dir, variable("HYPRLAND_INSTANCE_SIGNATURE").as_deref(), variable("WAYLAND_DISPLAY"), is_running)
    }

    fn find_in(runtime_dir: &Path, signature: Option<&str>, display: Option<String>, is_running: impl Fn(u32) -> bool) -> Option<Self> {
        let mut running: Vec<Self> = fs::read_dir(runtime_dir.join("hypr"))
            .ok()?
            .flatten()
            .filter_map(|entry| {
                let lock = fs::read_to_string(entry.path().join("hyprland.lock")).ok()?;
                let mut lines = lock.lines();
                let pid = lines.next()?.trim().parse().ok()?;
                let display = lines.next().map(str::trim).filter(|display| !display.is_empty())?;
                let signature = entry.file_name().into_string().ok()?;
                let is_live = is_running(pid) && entry.path().join(".socket.sock").exists();
                is_live.then(|| Self { runtime_dir: runtime_dir.to_owned(), signature, display: display.to_owned() })
            })
            .collect();
        if let Some(own) = running.iter().position(|session| Some(session.signature.as_str()) == signature) {
            let own = running.swap_remove(own);
            return Some(Self { display: display.unwrap_or_else(|| own.display.clone()), ..own });
        }
        if running.len() == 1 { running.pop() } else { None }
    }

    /// Where Hyprland takes requests.
    pub(crate) fn control_socket(&self) -> PathBuf {
        self.instance_dir().join(".socket.sock")
    }

    /// Where Hyprland reports events.
    pub(crate) fn event_socket(&self) -> PathBuf {
        self.instance_dir().join(".socket2.sock")
    }

    fn instance_dir(&self) -> PathBuf {
        self.runtime_dir.join("hypr").join(&self.signature)
    }

    /// The variables that a program needs to find this session.
    #[must_use]
    pub fn variables(&self) -> [(&'static str, OsString); 3] {
        [
            ("XDG_RUNTIME_DIR", self.runtime_dir.clone().into()),
            ("WAYLAND_DISPLAY", self.display.clone().into()),
            ("HYPRLAND_INSTANCE_SIGNATURE", self.signature.clone().into()),
        ]
    }
}

fn default_runtime_dir() -> PathBuf {
    use std::os::unix::fs::MetadataExt as _;
    let owner = fs::metadata("/proc/self").map(|own| own.uid());
    owner.map_or_else(|_: io::Error| PathBuf::new(), |uid| PathBuf::from(format!("/run/user/{uid}")))
}

#[cfg(test)]
mod tests {
    use super::Session;
    use std::{fs, path::PathBuf};

    struct Runtime(PathBuf);

    impl Runtime {
        fn new(name: &str) -> Self {
            let dir = std::env::temp_dir().join(format!("cua-session-{name}-{}", std::process::id()));
            fs::create_dir_all(dir.join("hypr")).unwrap();
            Self(dir)
        }

        fn instance(&self, name: &str, pid: u32, has_socket: bool) {
            let dir = self.0.join("hypr").join(name);
            fs::create_dir_all(&dir).unwrap();
            fs::write(dir.join("hyprland.lock"), format!("{pid}\nwayland-{pid}\n")).unwrap();
            if has_socket {
                fs::write(dir.join(".socket.sock"), "").unwrap();
            }
        }

        /// The signature and display found with these variables, when 7 and 8 are running.
        fn find(&self, signature: Option<&str>, display: Option<&str>) -> Option<(String, String)> {
            let found = Session::find_in(&self.0, signature, display.map(str::to_owned), |pid| [7, 8].contains(&pid))?;
            Some((found.signature, found.display))
        }
    }

    impl Drop for Runtime {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    fn session(signature: &str, display: &str) -> (String, String) {
        (signature.into(), display.into())
    }

    #[test]
    fn finds_the_running_session_without_variables() {
        let runtime = Runtime::new("one");
        assert_eq!(runtime.find(None, None), None);
        runtime.instance("crashed", 5, true);
        runtime.instance("starting", 8, false);
        runtime.instance("live", 7, true);
        assert_eq!(runtime.find(None, None), Some(session("live", "wayland-7")));
    }

    #[test]
    fn replaces_variables_of_a_login_that_is_over_and_keeps_those_of_a_running_one() {
        let runtime = Runtime::new("stale");
        runtime.instance("crashed", 5, true);
        runtime.instance("live", 7, true);
        assert_eq!(runtime.find(Some("crashed"), Some("wayland-5")), Some(session("live", "wayland-7")));
        assert_eq!(runtime.find(Some("live"), Some("wayland-9")), Some(session("live", "wayland-9")));
    }

    #[test]
    fn never_guesses_between_two() {
        let runtime = Runtime::new("two");
        runtime.instance("live", 7, true);
        runtime.instance("nested", 8, true);
        assert_eq!(runtime.find(None, None), None);
        assert_eq!(runtime.find(Some("nested"), None), Some(session("nested", "wayland-8")));
    }
}
