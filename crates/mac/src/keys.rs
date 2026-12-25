//! Key chords in the words of the runtime.

use crate::error::MacError;

/// What to send for a chord.
#[derive(Debug, PartialEq, Eq)]
pub(crate) enum Key {
    /// A key with its modifiers, such as `cmd+Up`.
    Press(String),
    /// A character that the runtime has no key for, and can only type.
    Type(String),
}

/// The character of a key that has the name that `xdotool` gives it.
fn punctuation(name: &str) -> Option<&'static str> {
    Some(match name {
        "comma" => ",",
        "period" => ".",
        "minus" => "-",
        "equal" => "=",
        "slash" => "/",
        "backslash" => "\\",
        "semicolon" => ";",
        "apostrophe" => "'",
        "grave" => "`",
        "bracketleft" => "[",
        "bracketright" => "]",
        "plus" => "+",
        _ => return None,
    })
}

pub(crate) fn key(chord: &str) -> Result<Key, MacError> {
    let chord = chord.trim();
    // A plus sign at the end is the key.
    let (modifiers, name) = match chord.strip_suffix('+') {
        Some(rest) => (rest.strip_suffix('+').unwrap_or(rest), "plus"),
        None => chord.rsplit_once('+').unwrap_or(("", chord)),
    };
    let lower = name.to_lowercase();
    let is_character = name.chars().count() == 1 && !name.chars().all(|c| c.is_ascii_alphanumeric());
    if let Some(character) = punctuation(&lower).or(is_character.then_some(name)) {
        let typed = character.to_owned();
        return if modifiers.is_empty() {
            Ok(Key::Type(typed))
        } else {
            Err(MacError::Punctuation { key: typed, chord: chord.to_owned() })
        };
    }
    let name = match &*lower {
        "arrowup" => "Up",
        "arrowdown" => "Down",
        "arrowleft" => "Left",
        "arrowright" => "Right",
        _ => name,
    };
    Ok(Key::Press(if modifiers.is_empty() { name.to_owned() } else { format!("{modifiers}+{name}") }))
}

#[cfg(test)]
mod tests {
    use super::{Key, key};

    #[test]
    fn chords_are_pressed_and_punctuation_is_typed() {
        for (chord, expected) in [
            ("cmd+s", Key::Press("cmd+s".into())),
            ("Return", Key::Press("Return".into())),
            ("shift+ArrowUp", Key::Press("shift+Up".into())),
            ("7", Key::Press("7".into())),
            (",", Key::Type(",".into())),
            ("slash", Key::Type("/".into())),
            ("+", Key::Type("+".into())),
            ("é", Key::Type("é".into())),
        ] {
            assert_eq!(key(chord).unwrap(), expected, "{chord}");
        }
        for chord in ["cmd+comma", "cmd++", "cmd+plus", "cmd+,"] {
            assert!(key(chord).unwrap_err().to_string().contains("no punctuation keys"), "{chord}");
        }
    }
}
