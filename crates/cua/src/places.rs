//! Where the program keeps its files.

use std::{
    env,
    ffi::OsString,
    path::{Path, PathBuf},
};

/// A variable of the environment that is not empty.
pub(crate) fn variable(name: &str) -> Option<OsString> {
    env::var_os(name).filter(|value| !value.is_empty())
}

/// Whether a variable turns something off.
pub(crate) fn is_off(name: &str) -> bool {
    variable(name).is_some_and(|value| value == "0")
}

/// The directory that a variable names, or else the one with this name in the configuration
/// of the user.
pub(crate) fn directory(name: &str, usual: &str) -> Option<PathBuf> {
    variable(name).map(PathBuf::from).or_else(|| {
        let config = variable("XDG_CONFIG_HOME").map(PathBuf::from).or_else(|| Some(env::home_dir()?.join(".config")))?;
        Some(config.join("claude-cua").join(usual))
    })
}

/// A program that can be started by its name.
pub(crate) fn program(name: &str) -> Option<PathBuf> {
    use std::os::unix::fs::PermissionsExt as _;
    let is_program = |file: &Path| file.metadata().is_ok_and(|file| file.is_file() && file.permissions().mode() & 0o111 != 0);
    env::split_paths(&variable("PATH")?).map(|directory| directory.join(name)).find(|file| is_program(file))
}
