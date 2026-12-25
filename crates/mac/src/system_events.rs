//! The items of an app's menus, and the choice between its windows. Both go through System
//! Events, which works while the app is in the background.

use crate::{
    error::MacError,
    script::{Scripts, quote},
};

/// How System Events writes a missing name, as of a separator.
const NO_NAME: &str = "-";

/// An app as System Events finds it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Process {
    /// By the name in its menu bar.
    Name(String),
    Bundle(String),
}

impl Process {
    /// The app that a name, a bundle identifier or a path means.
    pub(crate) fn of(app: &str) -> Self {
        let is_label = |label: &str| !label.is_empty() && label.chars().all(|c| c.is_alphanumeric() || matches!(c, '-' | '_'));
        let name = app.trim_end_matches('/').rsplit('/').next().unwrap_or(app);
        match name.strip_suffix(".app") {
            Some(name) => Self::Name(name.to_owned()),
            None if app.contains('.') && app.split('.').all(is_label) => Self::Bundle(app.to_owned()),
            None => Self::Name(name.to_owned()),
        }
    }

    fn reference(&self) -> String {
        match self {
            Self::Name(name) => format!("(first application process whose name is {})", quote(name)),
            Self::Bundle(id) => format!("(first application process whose bundle identifier is {})", quote(id)),
        }
    }
}

/// A menu of the menu bar, or an item in it or in one of its submenus.
fn menu(path: &[String]) -> String {
    let Some((first, items)) = path.split_first() else { return "menu bar 1".to_owned() };
    let menu = format!("menu bar item {} of menu bar 1", quote(first));
    items.iter().fold(menu, |menu, item| format!("menu item {} of menu 1 of {menu}", quote(item)))
}

/// The name that is meant: the same one, or the only one that is the same without "…" and in
/// lower case, or the only one that starts with it.
fn pick<'a>(names: &'a [String], wanted: &str) -> Option<&'a String> {
    let plain = |name: &str| name.trim().trim_end_matches("...").trim_end_matches('…').trim_end().to_lowercase();
    let wanted_plain = plain(wanted);
    let only = |is_so: &dyn Fn(&str) -> bool| {
        let mut names = names.iter().filter(|name| *name != NO_NAME && is_so(&plain(name)));
        names.next().filter(|_| names.next().is_none())
    };
    let same = names.iter().find(|name| *name == wanted && *name != NO_NAME);
    same.or_else(|| only(&|name| name == wanted_plain)).or_else(|| only(&|name| name.starts_with(&wanted_plain)))
}

impl Scripts {
    async fn tell(&self, process: &Process, what: &str) -> Result<String, MacError> {
        self.apple(&format!("tell application \"System Events\" to tell {} to {what}", process.reference())).await
    }

    async fn names(&self, process: &Process, list: &str) -> Result<Vec<String>, MacError> {
        let script = format!(
            "tell application \"System Events\" to tell {} to set found to {list}
set out to {{}}
repeat with entry in found
set value to contents of entry
if value is missing value then
set end of out to \"{NO_NAME}\"
else
set end of out to (value as text)
end if
end repeat
set AppleScript's text item delimiters to linefeed
return out as text",
            process.reference()
        );
        Ok(self.apple(&script).await?.lines().map(str::to_owned).collect())
    }

    /// The names in the menu bar, in a menu, or in a submenu. A separator is "-".
    pub(crate) async fn menu_items(&self, process: &Process, path: &[String]) -> Result<Vec<String>, MacError> {
        let list = if path.is_empty() {
            "name of every menu bar item of menu bar 1".to_owned()
        } else {
            format!("name of every menu item of menu 1 of {}", menu(path))
        };
        self.names(process, &list).await
    }

    /// Run a menu command, and return its path as the app writes it.
    pub(crate) async fn click_menu(&self, process: &Process, path: &[String]) -> Result<Vec<String>, MacError> {
        if path.len() < 2 {
            return Err(MacError::MenuPath);
        }
        let mut found: Vec<String> = Vec::new();
        for wanted in path {
            let names = self.menu_items(process, &found).await?;
            let Some(name) = pick(&names, wanted) else {
                let place = if found.is_empty() { "in the menu bar".to_owned() } else { format!("in the menu {}", found.join(" > ")) };
                let known: Vec<_> = names.into_iter().filter(|name| name != NO_NAME).collect();
                return Err(MacError::NoItem { what: format!("item {wanted:?} {place}"), known: known.join(", ") });
            };
            found.push(name.clone());
        }
        let item = menu(&found);
        if self.tell(process, &format!("return enabled of {item}")).await? == "false" {
            return Err(MacError::ItemDisabled(found.join(" > ")));
        }
        self.tell(process, &format!("click {item}")).await?;
        Ok(found)
    }

    pub(crate) async fn windows(&self, process: &Process) -> Result<Vec<String>, MacError> {
        self.names(process, "name of every window").await
    }

    /// Bring a window in front of the others of its app, by a part of its title.
    pub(crate) async fn raise_window(&self, process: &Process, title: &str) -> Result<String, MacError> {
        let titles = self.windows(process).await?;
        let holds = |name: &&String| name.to_lowercase().contains(&title.to_lowercase());
        let Some(name) = pick(&titles, title).or_else(|| titles.iter().find(holds)) else {
            let known: Vec<_> = titles.iter().map(|title| format!("{title:?}")).collect();
            return Err(MacError::NoWindow { title: title.to_owned(), known: known.join(", ") });
        };
        self.tell(process, &format!("perform action \"AXRaise\" of (first window whose name is {})", quote(name))).await?;
        Ok(name.clone())
    }
}

#[cfg(test)]
mod tests {
    use super::{Process, menu, pick};

    #[test]
    fn apps_have_names_identifiers_and_paths() {
        assert_eq!(Process::of("Notes"), Process::Name("Notes".into()));
        assert_eq!(Process::of("com.apple.Notes"), Process::Bundle("com.apple.Notes".into()));
        assert_eq!(Process::of("/Applications/My Editor.app/"), Process::Name("My Editor".into()));
        assert_eq!(Process::of("Dr. Who"), Process::Name("Dr. Who".into()));
    }

    #[test]
    fn a_menu_is_found_by_its_path() {
        let path = |names: &[&str]| names.iter().map(|&name| name.to_owned()).collect::<Vec<_>>();
        assert_eq!(menu(&path(&["File"])), r#"menu bar item "File" of menu bar 1"#);
        let nested = r#"menu item "PDF…" of menu 1 of menu item "Export" of menu 1 of menu bar item "File" of menu bar 1"#;
        assert_eq!(menu(&path(&["File", "Export", "PDF…"])), nested);
    }

    #[test]
    fn a_name_is_only_picked_when_it_is_the_only_one() {
        let names = ["Settings…", "-", "Save", "Save As…", "Export PDF", "Export Text"].map(str::to_owned);
        let pick = |wanted: &str| pick(&names, wanted).map(String::as_str);
        assert_eq!((pick("settings"), pick("Save"), pick("save as...")), (Some("Settings…"), Some("Save"), Some("Save As…")));
        assert_eq!((pick("export p"), pick("Export"), pick("-"), pick("Nope")), (Some("Export PDF"), None, None, None));
    }
}
