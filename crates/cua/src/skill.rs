//! The skill that tells Claude Code when and how to use this program.

use std::{env, fs, io, path::PathBuf};

const FILES: [(&str, &str); 5] = [
    ("SKILL.md", include_str!("../../../skill/cua/SKILL.md")),
    ("references/alternatives.md", include_str!("../../../skill/cua/references/alternatives.md")),
    ("references/apps.md", include_str!("../../../skill/cua/references/apps.md")),
    ("references/browser.md", include_str!("../../../skill/cua/references/browser.md")),
    ("references/troubleshooting.md", include_str!("../../../skill/cua/references/troubleshooting.md")),
];

/// Write the skill into a directory, or to where Claude Code looks for it. Files of the same
/// name are replaced, and nothing else is touched.
pub(crate) fn install(directory: Option<PathBuf>) -> io::Result<String> {
    let usual = || env::home_dir().map(|home| home.join(".claude/skills/cua"));
    let directory = directory.or_else(usual).ok_or_else(|| io::Error::other("there is no home directory; pass a directory"))?;
    for (name, text) in FILES {
        let file = directory.join(name);
        fs::create_dir_all(file.parent().unwrap_or(&directory))?;
        fs::write(file, text)?;
    }
    let (count, directory) = (FILES.len(), directory.display());
    Ok(format!("Installed the cua skill ({count} files) in {directory}. Start a new Claude Code session to load it."))
}

#[cfg(test)]
mod tests {
    use super::{FILES, install};
    use std::fs;

    #[test]
    fn all_files_of_the_skill_are_installed() {
        let source = concat!(env!("CARGO_MANIFEST_DIR"), "/../../skill/cua");
        let count = |directory: &str| fs::read_dir(directory).unwrap().filter(|entry| entry.as_ref().unwrap().path().is_file()).count();
        assert_eq!(count(source) + count(&format!("{source}/references")), FILES.len());

        let target = std::env::temp_dir().join(format!("claude-cua-skill-{}", std::process::id()));
        fs::create_dir_all(&target).unwrap();
        fs::write(target.join("SKILL.md"), "old").unwrap();
        fs::write(target.join("own.md"), "of the user").unwrap();
        let message = install(Some(target.clone())).unwrap();
        assert!(message.starts_with("Installed the cua skill (5 files) in /"), "{message}");
        assert!(fs::read_to_string(target.join("SKILL.md")).unwrap().starts_with("---\nname: cua\n"));
        assert!(target.join("references/browser.md").exists() && target.join("own.md").exists());
        fs::remove_dir_all(target).unwrap();
    }
}
