//! Keys and chords, and the two ways to send them: `wtype` types where the focus is, and
//! Hyprland sends single keys to one window.

use crate::error::KeyError;

/// A key that is held while another one is pressed.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(crate) enum Modifier {
    Ctrl,
    Shift,
    Alt,
    Super,
    /// The third level of a layout, `AltGr`.
    Level3,
}

impl Modifier {
    fn parse(name: &str) -> Result<Self, KeyError> {
        // Models write chords for macOS as well: cmd is ctrl here.
        match name.to_lowercase().as_str() {
            "ctrl" | "control" | "cmd" | "command" => Ok(Self::Ctrl),
            "shift" => Ok(Self::Shift),
            "alt" | "option" => Ok(Self::Alt),
            "super" | "meta" => Ok(Self::Super),
            _ => Err(KeyError::Modifier(name.to_owned())),
        }
    }

    const fn for_hyprland(self) -> &'static str {
        match self {
            Self::Ctrl => "CTRL",
            Self::Shift => "SHIFT",
            Self::Alt => "ALT",
            Self::Super => "SUPER",
            Self::Level3 => "MOD5",
        }
    }

    const fn for_wtype(self) -> &'static str {
        match self {
            Self::Ctrl => "ctrl",
            Self::Shift => "shift",
            Self::Alt => "alt",
            Self::Super => "logo",
            Self::Level3 => "altgr",
        }
    }
}

/// Hyprland answers "ok" to a key name it does not know and sends nothing, so only these
/// names are accepted.
const NAMED: &[&str] = &[
    "Return",
    "Escape",
    "Tab",
    "BackSpace",
    "Delete",
    "Insert",
    "Home",
    "End",
    "Page_Up",
    "Page_Down",
    "Left",
    "Right",
    "Up",
    "Down",
    "space",
    "Menu",
    "Print",
    "Pause",
    "KP_Enter",
    "F1",
    "F2",
    "F3",
    "F4",
    "F5",
    "F6",
    "F7",
    "F8",
    "F9",
    "F10",
    "F11",
    "F12",
];

/// Other names for a key.
fn alias(name: &str) -> &str {
    match name {
        "enter" => "Return",
        "esc" => "Escape",
        "arrowleft" => "Left",
        "arrowright" => "Right",
        "arrowup" => "Up",
        "arrowdown" => "Down",
        "pageup" => "Page_Up",
        "pagedown" => "Page_Down",
        "del" => "Delete",
        _ => name,
    }
}

/// The names X11 has for punctuation, which `wtype` needs and models use as well.
const PUNCTUATION: &[(char, &str)] = &[
    ('+', "plus"),
    (',', "comma"),
    ('.', "period"),
    ('/', "slash"),
    ('-', "minus"),
    ('=', "equal"),
    ('[', "bracketleft"),
    (']', "bracketright"),
    (';', "semicolon"),
    ('\'', "apostrophe"),
    ('\\', "backslash"),
    ('`', "grave"),
];

/// The key of a chord.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Symbol {
    /// A key with a name in [`NAMED`].
    Named(&'static str),
    /// The key that types a character.
    Char(char),
}

/// A key with its modifiers, such as "ctrl+shift+Tab".
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Chord {
    pub modifiers: Vec<Modifier>,
    pub symbol: Symbol,
}

impl std::str::FromStr for Chord {
    type Err = KeyError;

    fn from_str(chord: &str) -> Result<Self, KeyError> {
        let chord = chord.trim();
        // "ctrl++" is ctrl with the plus key.
        let (modifiers, key) = match chord.strip_suffix('+') {
            Some(rest) => (rest.strip_suffix('+'), "+"),
            None => chord.rsplit_once('+').map_or((None, chord), |(modifiers, key)| (Some(modifiers), key)),
        };
        let modifiers = modifiers.map(|names| names.split('+').map(Modifier::parse).collect()).transpose()?.unwrap_or_default();
        Ok(Self { modifiers, symbol: Symbol::parse(key)? })
    }
}

impl Symbol {
    fn parse(key: &str) -> Result<Self, KeyError> {
        let lower = key.to_lowercase();
        let wanted = alias(&lower);
        if let Some(name) = NAMED.iter().find(|name| name.eq_ignore_ascii_case(wanted)) {
            return Ok(Self::Named(name));
        }
        if let Some((char, _)) = PUNCTUATION.iter().find(|(_, name)| *name == wanted) {
            return Ok(Self::Char(*char));
        }
        let mut chars = lower.chars();
        match (chars.next(), chars.next()) {
            (Some(char), None) => Ok(Self::Char(char)),
            (None, _) => Err(KeyError::Empty),
            _ => Err(KeyError::Unknown { name: key.to_owned(), known: NAMED.join(", ") }),
        }
    }
}

impl Chord {
    /// Arguments of `wtype` that press the chord.
    ///
    /// The modifiers are released by hand: `wtype` leaves that to the end of its virtual
    /// keyboard, which Chromium does not notice. Text typed after "ctrl+a" then ran as ctrl
    /// shortcuts, and a "w" in it closed the window.
    pub(crate) fn for_wtype(&self) -> Vec<String> {
        let key = match self.symbol {
            Symbol::Named(name) => name.to_owned(),
            Symbol::Char(char) => {
                PUNCTUATION.iter().find(|(own, _)| *own == char).map_or_else(|| char.to_string(), |(_, name)| (*name).to_owned())
            }
        };
        let held = |flag: &'static str| self.modifiers.iter().flat_map(move |modifier| [flag.to_owned(), modifier.for_wtype().to_owned()]);
        held("-M").chain(["-k".to_owned(), key]).chain(held("-m")).collect()
    }
}

/// What Hyprland presses.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Key {
    Named(&'static str),
    /// A physical key, whatever is printed on it.
    Code(u32),
}

/// One key press for one window.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Stroke {
    pub modifiers: Vec<Modifier>,
    pub key: Key,
}

impl Stroke {
    pub(crate) const fn named(name: &'static str) -> Self {
        Self { modifiers: Vec::new(), key: Key::Named(name) }
    }

    /// The Lua dispatcher that sends it. A window address holds no quotes.
    pub(crate) fn dispatcher(&self, window: &str) -> String {
        let modifiers: Vec<_> = self.modifiers.iter().map(|modifier| modifier.for_hyprland()).collect();
        let key = match self.key {
            Key::Named(name) => name.to_owned(),
            Key::Code(code) => format!("code:{code}"),
        };
        format!(r#"hl.dsp.send_shortcut({{ mods = "{}", key = "{key}", window = "address:{window}" }})"#, modifiers.join(" "))
    }
}

#[cfg(test)]
mod tests {
    use super::{Chord, Key, KeyError, Modifier, Stroke, Symbol};

    fn wtype(chord: &str) -> String {
        chord.parse::<Chord>().unwrap().for_wtype().join(" ")
    }

    #[test]
    fn chords_press_and_release_their_modifiers() {
        assert_eq!(wtype("cmd+,"), "-M ctrl -k comma -m ctrl");
        assert_eq!(wtype("Super+ArrowUp"), "-M logo -k Up -m logo");
        assert_eq!(wtype("ctrl+shift+V"), "-M ctrl -M shift -k v -m ctrl -m shift");
        assert_eq!(wtype("ctrl++"), "-M ctrl -k plus -m ctrl");
        assert_eq!(wtype("+"), "-k plus");
        assert_eq!(wtype("enter"), "-k Return");
    }

    #[test]
    fn unknown_names_are_refused() {
        let error = |chord: &str| chord.parse::<Chord>().unwrap_err();
        assert_eq!(error("oops+v"), KeyError::Modifier("oops".into()));
        assert!(matches!(error("nosuchkey"), KeyError::Unknown { .. }));
        assert_eq!(error(""), KeyError::Empty);
    }

    #[test]
    fn a_character_beyond_ascii_is_a_key() {
        assert_eq!("é".parse::<Chord>().unwrap().symbol, Symbol::Char('é'));
    }

    #[test]
    fn a_stroke_names_its_window() {
        let stroke = Stroke { modifiers: vec![Modifier::Ctrl, Modifier::Level3], key: Key::Code(24) };
        assert_eq!(
            stroke.dispatcher("0xabc"),
            r#"hl.dsp.send_shortcut({ mods = "CTRL MOD5", key = "code:24", window = "address:0xabc" })"#
        );
    }
}
