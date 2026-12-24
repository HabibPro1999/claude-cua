//! Which key types which character on the user's layout.
//!
//! Hyprland sends a window without focus only physical keys, so text for such a window is
//! typed key by key. `xkbcli` comes with the library that Hyprland itself uses.

use crate::{
    compositor::Keyboard,
    error::{DesktopError, KeyError},
    keys::{Chord, Key, Modifier, Stroke, Symbol},
    tools::Tools,
};
use futures_util::{StreamExt as _, TryStreamExt as _, stream};
use std::collections::{BTreeSet, HashMap};

/// Lookups that run at the same time.
const AT_ONCE: usize = 24;

/// The keys found so far, by layout.
#[derive(Debug, Default)]
pub(crate) struct Keymap {
    layouts: HashMap<Vec<String>, HashMap<char, Option<Stroke>>>,
}

impl Keymap {
    /// The strokes that type a text, or an error before anything is typed.
    pub(crate) async fn type_text(&mut self, tools: &Tools, keyboard: &Keyboard, text: &str) -> Result<Vec<Stroke>, DesktopError> {
        let text = text.replace("\r\n", "\n").replace('\r', "\n");
        let keys = self.look_up(tools, keyboard, text.chars().filter(|char| !matches!(char, '\n' | '\t')).collect()).await?;
        let lacking: BTreeSet<_> =
            text.chars().filter(|char| !matches!(char, '\n' | '\t') && keys.get(char).is_none_or(Option::is_none)).collect();
        if !lacking.is_empty() {
            let some: Vec<_> = lacking.iter().take(5).map(|char| format!("\"{char}\"")).collect();
            return Err(KeyError::NotOnLayout(some.join(", ")).into());
        }
        let stroke = |char| match char {
            '\n' => Some(Stroke::named("Return")),
            '\t' => Some(Stroke::named("Tab")),
            _ => keys.get(&char).cloned().flatten(),
        };
        Ok(text.chars().filter_map(stroke).collect())
    }

    /// The stroke for a chord.
    pub(crate) async fn press(&mut self, tools: &Tools, keyboard: &Keyboard, chord: &Chord) -> Result<Stroke, DesktopError> {
        let char = match chord.symbol {
            Symbol::Named(name) => return Ok(Stroke { modifiers: chord.modifiers.clone(), key: Key::Named(name) }),
            Symbol::Char(char) => char,
        };
        let found = self.look_up(tools, keyboard, [char].into()).await?.get(&char).cloned().flatten();
        let own = found.ok_or_else(|| KeyError::NotOnLayout(format!("\"{char}\"")))?;
        let mut modifiers = chord.modifiers.clone();
        // On a layout with digits on shift (French), a shortcut such as ctrl+1 is still the bare key.
        if modifiers.is_empty() || !char.is_ascii_digit() {
            modifiers.extend(own.modifiers.iter().filter(|modifier| !chord.modifiers.contains(modifier)));
        }
        Ok(Stroke { modifiers, key: own.key })
    }

    async fn look_up(
        &mut self,
        tools: &Tools,
        keyboard: &Keyboard,
        wanted: BTreeSet<char>,
    ) -> Result<&HashMap<char, Option<Stroke>>, DesktopError> {
        let layout = layout_arguments(keyboard);
        let known = self.layouts.entry(layout.clone()).or_default();
        // All of ASCII is looked up at once, so that the command lines do not tell what is typed.
        let missing: BTreeSet<char> = wanted.into_iter().chain(' '..='~').filter(|char| !known.contains_key(char)).collect();
        let layout = &layout;
        let found: Vec<_> = stream::iter(missing)
            .map(|char| async move {
                let arguments = [&["how-to-type".to_owned()], layout.as_slice(), &[format!("U+{:04X}", u32::from(char))]].concat();
                let table = tools.run("xkbcli", &arguments, None).await?;
                Ok::<_, DesktopError>((char, first_way(&String::from_utf8_lossy(&table))))
            })
            .buffer_unordered(AT_ONCE)
            .try_collect()
            .await?;
        known.extend(found);
        Ok(known)
    }
}

/// Hyprland sends such keys on the first layout, whichever one is active.
fn layout_arguments(keyboard: &Keyboard) -> Vec<String> {
    let first = |list: &str| list.split(',').next().unwrap_or_default().trim().to_owned();
    let named = [
        ("--rules", keyboard.rules.clone()),
        ("--model", keyboard.model.clone()),
        ("--layout", first(&keyboard.layout)),
        ("--variant", first(&keyboard.variant)),
        ("--options", keyboard.options.clone()),
    ];
    let given = named.into_iter().filter(|(_, value)| !value.is_empty()).flat_map(|(name, value)| [name.to_owned(), value]);
    ["--disable-compose".to_owned()].into_iter().chain(given).collect()
}

/// The first way to type a character without a lock key, from the table that `xkbcli` prints:
/// `KEYCODE  KEY NAME  LAYOUT  LAYOUT NAME  LEVEL  MODIFIERS`.
fn first_way(table: &str) -> Option<Stroke> {
    table.lines().take_while(|line| !line.starts_with("=== Access via Compose")).find_map(|line| {
        let (keys, modifiers) = line.trim_end().strip_suffix(']')?.rsplit_once('[')?;
        let mut columns = keys.split_whitespace();
        let code = columns.next()?.parse().ok()?;
        let layout = columns.nth(1)?;
        let modifiers: Option<Vec<Option<Modifier>>> = modifiers
            .split_whitespace()
            .map(|name| match name {
                "Shift" => Some(Some(Modifier::Shift)),
                "Mod5" => Some(Some(Modifier::Level3)),
                // Another name for the modifier before it.
                "LevelThree" => Some(None),
                _ => None,
            })
            .collect();
        (layout == "1").then_some(())?;
        Some(Stroke { modifiers: modifiers?.into_iter().flatten().collect(), key: Key::Code(code) })
    })
}

#[cfg(test)]
mod tests {
    use super::{Key, Keyboard, Modifier, Stroke, first_way, layout_arguments};

    /// As `xkbcli how-to-type` 1.x prints it.
    fn table(rows: &str) -> String {
        format!(
            "keysym: at (0x0040)\n\n=== Direct access ===\n\nKEYCODE  KEY NAME  LAYOUT   LAYOUT NAME          LEVEL#  MODIFIERS\n{rows}\n\n=== Access via Compose sequences ===\n\n9        ESC       1        French               1       [ ]\n"
        )
    }

    #[test]
    fn reads_the_key_and_its_modifiers() {
        let way = |rows| first_way(&table(rows)).unwrap();
        let bare = "24       AD01      1        French               1       [ ]\n24       AD01      1        French               1       [ Shift Lock ]";
        assert_eq!(way(bare), Stroke { modifiers: vec![], key: Key::Code(24) });
        let shift = "10       AE01      1        French               2       [ Shift ]";
        assert_eq!(way(shift), Stroke { modifiers: vec![Modifier::Shift], key: Key::Code(10) });
        let third_level = "19       AE10      1        French               3       [ Mod5 LevelThree ]";
        assert_eq!(way(third_level), Stroke { modifiers: vec![Modifier::Level3], key: Key::Code(19) });
    }

    #[test]
    fn skips_lock_keys_other_layouts_and_compose_sequences() {
        let rows = "24       AD01      1        French               2       [ Lock ]\n24       AD01      2        English (US)         1       [ ]";
        assert_eq!(first_way(&table(rows)), None);
    }

    #[test]
    fn uses_the_first_layout_only() {
        let keyboard = Keyboard { layout: "fr,us".into(), variant: ",intl".into(), ..Keyboard::default() };
        assert_eq!(layout_arguments(&keyboard), ["--disable-compose", "--layout", "fr"]);
    }
}
