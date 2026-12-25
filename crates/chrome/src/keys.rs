//! Key chords such as "ctrl+shift+a", "Return" or `KP_0` as the parameters of
//! `Input.dispatchKeyEvent`. The names are those of xdotool, with common other names.

use crate::error::{ChromeError, Result};
use serde_json::{Value, json};

const ALT: u8 = 1;
const CONTROL: u8 = 2;
const META: u8 = 4;
const SHIFT: u8 = 8;

/// The two events of a chord.
#[derive(Debug)]
pub(crate) struct Chord {
    pub down: Value,
    pub up: Value,
}

#[derive(Debug)]
struct Key {
    name: String,
    code: String,
    number: u32,
    text: Option<String>,
}

fn modifier(name: &str) -> Option<u8> {
    match &*name.trim().to_lowercase() {
        "alt" | "option" | "opt" => Some(ALT),
        "ctrl" | "control" => Some(CONTROL),
        "meta" | "cmd" | "command" | "super" | "win" => Some(META),
        "shift" => Some(SHIFT),
        _ => None,
    }
}

/// The modifiers of a click, such as "shift" or "ctrl+shift".
pub(crate) fn modifiers(chord: &str) -> Result<u8> {
    let bit = |name| modifier(name).ok_or_else(|| ChromeError::ClickModifier(str::to_owned(name)));
    chord.split('+').try_fold(0, |bits, name| Ok(bits | bit(name)?))
}

fn named(name: &str) -> Option<Key> {
    let (key, code, number, text) = match &*name.to_lowercase() {
        "return" | "enter" => ("Enter", "Enter", 13, Some("\r")),
        "kp_enter" => ("Enter", "NumpadEnter", 13, Some("\r")),
        "space" => (" ", "Space", 32, Some(" ")),
        "tab" => ("Tab", "Tab", 9, None),
        "escape" | "esc" => ("Escape", "Escape", 27, None),
        "backspace" => ("Backspace", "Backspace", 8, None),
        "delete" | "del" => ("Delete", "Delete", 46, None),
        "insert" => ("Insert", "Insert", 45, None),
        "up" | "arrowup" => ("ArrowUp", "ArrowUp", 38, None),
        "down" | "arrowdown" => ("ArrowDown", "ArrowDown", 40, None),
        "left" | "arrowleft" => ("ArrowLeft", "ArrowLeft", 37, None),
        "right" | "arrowright" => ("ArrowRight", "ArrowRight", 39, None),
        "home" => ("Home", "Home", 36, None),
        "end" => ("End", "End", 35, None),
        "page_up" | "pageup" | "prior" => ("PageUp", "PageUp", 33, None),
        "page_down" | "pagedown" | "next" => ("PageDown", "PageDown", 34, None),
        _ => return None,
    };
    Some(Key { name: key.to_owned(), code: code.to_owned(), number, text: text.map(str::to_owned) })
}

/// The code of a punctuation key, its number, and what it writes with shift.
fn punctuation(character: char) -> Option<(&'static str, u32, char)> {
    Some(match character {
        '-' => ("Minus", 189, '_'),
        '=' => ("Equal", 187, '+'),
        '[' => ("BracketLeft", 219, '{'),
        ']' => ("BracketRight", 221, '}'),
        '\\' => ("Backslash", 220, '|'),
        ';' => ("Semicolon", 186, ':'),
        '\'' => ("Quote", 222, '"'),
        ',' => ("Comma", 188, '<'),
        '.' => ("Period", 190, '>'),
        '/' => ("Slash", 191, '?'),
        '`' => ("Backquote", 192, '~'),
        _ => return None,
    })
}

fn of_character(character: char, shift: bool) -> Key {
    let writes = |key: char, code: String, number| Key { name: key.to_string(), code, number, text: Some(key.to_string()) };
    if character.is_ascii_alphabetic() {
        let upper = character.to_ascii_uppercase();
        return writes(if shift { upper } else { character }, format!("Key{upper}"), upper.into());
    }
    if character.is_ascii_digit() {
        return writes(character, format!("Digit{character}"), character.into());
    }
    match punctuation(character) {
        Some((code, number, shifted)) => writes(if shift { shifted } else { character }, code.to_owned(), number),
        None => writes(character, String::new(), 0),
    }
}

fn key(name: &str, shift: bool) -> Option<Key> {
    if let Some(key) = named(name) {
        return Some(key);
    }
    let mut characters = name.chars();
    if let (Some(character), None) = (characters.next(), characters.next()) {
        return Some(of_character(character, shift));
    }
    let lower = name.to_lowercase();
    if let Some(digit) = lower.strip_prefix("kp_").filter(|digit| digit.len() == 1) {
        let number: u32 = digit.parse().ok()?;
        return Some(Key { name: digit.to_owned(), code: format!("Numpad{digit}"), number: 96 + number, text: Some(digit.to_owned()) });
    }
    let number: u32 = lower.strip_prefix('f')?.parse().ok().filter(|number| (1..=12).contains(number))?;
    Some(Key { name: format!("F{number}"), code: format!("F{number}"), number: 111 + number, text: None })
}

/// Chrome on macOS does nothing for a Cmd shortcut unless the editing command is named.
fn editing_command(name: &str, modifiers: u8) -> Option<&'static str> {
    if !cfg!(target_os = "macos") || modifiers & META == 0 {
        return None;
    }
    Some(match &*name.to_lowercase() {
        "a" => "selectAll",
        "c" => "copy",
        "x" => "cut",
        "v" => "paste",
        "z" if modifiers & SHIFT != 0 => "redo",
        "z" => "undo",
        _ => return None,
    })
}

impl Chord {
    pub(crate) fn parse(chord: &str) -> Result<Self> {
        let chord = chord.trim();
        // In "ctrl++" the key is plus.
        let (before, name) = match chord.strip_suffix("++") {
            Some(before) => (Some(before), "+"),
            None => chord.rsplit_once('+').filter(|_| chord != "+").map_or((None, chord), |(before, name)| (Some(before), name)),
        };
        let mut modifiers = 0;
        for name in before.into_iter().flat_map(|before| before.split('+')) {
            modifiers |= modifier(name).ok_or_else(|| ChromeError::Modifier { name: name.to_owned(), chord: chord.to_owned() })?;
        }
        let Key { name: key, code, number, text } = key(name, modifiers & SHIFT != 0).ok_or_else(|| ChromeError::Key(name.to_owned()))?;
        let up = json!({
            "type": "keyUp", "modifiers": modifiers, "key": key, "code": code,
            "windowsVirtualKeyCode": number, "nativeVirtualKeyCode": number,
        });
        let mut down = up.clone();
        // A key writes nothing while a command modifier is held.
        match text.filter(|_| modifiers & !SHIFT == 0) {
            Some(text) => {
                down["type"] = "keyDown".into();
                down["text"] = text.clone().into();
                down["unmodifiedText"] = text.into();
            }
            None => down["type"] = "rawKeyDown".into(),
        }
        if let Some(command) = editing_command(name, modifiers) {
            down["commands"] = json!([command]);
        }
        Ok(Self { down, up })
    }
}

#[cfg(test)]
mod tests {
    use super::{Chord, modifiers};
    use serde_json::Value;

    fn down(chord: &str) -> Value {
        Chord::parse(chord).unwrap().down
    }

    #[test]
    fn a_key_writes_its_text_unless_a_command_modifier_is_held() {
        let enter = down("Return");
        assert_eq!((&enter["type"], &enter["key"], &enter["text"]), (&"keyDown".into(), &"Enter".into(), &"\r".into()));
        let select = down("ctrl+a");
        assert_eq!((&select["type"], &select["modifiers"], &select["code"]), (&"rawKeyDown".into(), &2.into(), &"KeyA".into()));
        assert!(select.get("text").is_none());
        assert_eq!(down("shift+a")["text"], "A");
        assert_eq!(down("shift+/")["key"], "?");
        assert_eq!(Chord::parse("a").unwrap().up["type"], "keyUp");
    }

    #[test]
    fn names_of_keys() {
        for (chord, code, number) in [
            ("KP_7", "Numpad7", 103),
            ("f12", "F12", 123),
            ("ctrl++", "", 0),
            ("+", "", 0),
            ("cmd+shift+Tab", "Tab", 9),
            ("7", "Digit7", 55),
        ] {
            let key = down(chord);
            assert_eq!((&key["code"], &key["windowsVirtualKeyCode"]), (&code.into(), &number.into()), "{chord}");
        }
        assert_eq!(down("ctrl++")["modifiers"], 2);
        assert!(Chord::parse("F13").unwrap_err().to_string().starts_with("Unknown key \"F13\""));
        assert!(Chord::parse("hyper+a").unwrap_err().to_string().contains("Unknown modifier \"hyper\" in \"hyper+a\""));
        assert!(Chord::parse("").is_err());
    }

    #[test]
    fn a_click_takes_modifiers_only() {
        assert_eq!(modifiers("cmd+shift").unwrap(), 12);
        assert!(modifiers("a").is_err());
    }
}
