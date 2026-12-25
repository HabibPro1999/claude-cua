//! Notes about sites and apps: short hints that are printed the first time a session shows a
//! site or an app, so that nobody has to find out twice how it works.
//!
//! Some come with the program. Others are learned: the model saves them, and they are Markdown
//! files of the user, with a small header.
//!
//! ```text
//! ---
//! name: Render
//! hosts: dashboard.render.com
//! ---
//! - one fact per line
//! ```

use crate::places;
use cua_chrome::site;
use jiff::Timestamp;
use serde::Serialize;
use std::{
    fmt, fs, io,
    io::Write as _,
    path::{Path, PathBuf},
};

/// The files in `notes/sites`.
const BUILT_IN: [(&str, &str); 5] = [
    ("gmail", include_str!("../../../notes/sites/gmail.md")),
    ("ovh", include_str!("../../../notes/sites/ovh.md")),
    ("render", include_str!("../../../notes/sites/render.md")),
    ("resend", include_str!("../../../notes/sites/resend.md")),
    ("zoho", include_str!("../../../notes/sites/zoho.md")),
];
/// The longest note. It is one fact.
const MAX_FACT: usize = 400;
/// The most that is printed of a file of the user.
const MAX_LEARNED: usize = 3_000;
/// A run of letters and digits of this length is most likely a key or the id of something.
const SECRET: usize = 32;

#[derive(Debug, thiserror::Error)]
pub(crate) enum NoteError {
    #[error("Notes are turned off (CLAUDE_CUA_NOTES=0).")]
    Off,
    #[error("{0:?} is not a tab, an app, a host or an http(s) URL. Pass a tab, an app, \"dashboard.render.com\" or {{ app: \"editor\" }}.")]
    Nothing(String),
    #[error(
        "cua.addNote expects the note text: one fact about the UI, for example \"Deploy status is the STATUS line of the deploy page\"."
    )]
    Empty,
    #[error("The note has {0} characters; keep one fact per note, at most {MAX_FACT} characters.")]
    TooLong(usize),
    #[error("The note seems to hold a key, a token, or an id. Notes are for facts about the UI; write a placeholder such as <service-id>.")]
    Secret,
    #[error("{file} cannot be written: {error}")]
    File { file: String, error: io::Error },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
enum Kind {
    Site,
    App,
}

impl Kind {
    const fn directory(self) -> &'static str {
        match self {
            Self::Site => "sites",
            Self::App => "apps",
        }
    }

    /// The line of the header that says what the notes are about.
    const fn field(self) -> &'static str {
        match self {
            Self::Site => "hosts",
            Self::App => "apps",
        }
    }
}

impl fmt::Display for Kind {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(if *self == Self::Site { "site" } else { "app" })
    }
}

/// What notes are about: a site by its host, or an app by its name.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Topic {
    kind: Kind,
    name: String,
}

impl Topic {
    /// The site of an address or a host. It has the port when there is an unusual one.
    pub(crate) fn site(text: &str) -> Option<Self> {
        let text = text.trim().to_lowercase();
        let host = match text.split_once("://") {
            Some(("http", _)) => site(&text)?.trim_end_matches(":80"),
            Some(("https", _)) => site(&text)?.trim_end_matches(":443"),
            Some(_) => return None,
            None => &text,
        };
        let (name, port) = host.split_once(':').unwrap_or((host, "0"));
        let is_label = |label: &str| !label.is_empty() && label.bytes().all(|byte| byte.is_ascii_alphanumeric() || byte == b'-');
        let is_host = name.split('.').all(is_label) && !port.is_empty() && port.bytes().all(|byte| byte.is_ascii_digit());
        is_host.then(|| Self { kind: Kind::Site, name: host.trim_start_matches("www.").to_owned() })
    }

    /// An app by its name, its id, or on a Mac the path of its bundle.
    pub(crate) fn app(text: &str) -> Option<Self> {
        let name = text.trim().trim_end_matches('/').rsplit('/').next()?.to_lowercase();
        let name = name.strip_suffix(".app").unwrap_or(&name);
        (!name.is_empty()).then(|| Self { kind: Kind::App, name: name.to_owned() })
    }

    fn new(kind: Kind, text: &str) -> Option<Self> {
        if kind == Kind::Site { Self::site(text) } else { Self::app(text) }
    }

    /// Whether something that notes are about includes this. A host includes its subdomains
    /// and, without a port, all of its ports.
    fn is_in(&self, other: &Self) -> bool {
        let is_host = |host: &str| host.strip_suffix(&other.name).is_some_and(|rest| rest.is_empty() || rest.ends_with('.'));
        let without_port = self.name.split(':').next().unwrap_or_default();
        self.kind == other.kind && (self.name == other.name || (self.kind == Kind::Site && (is_host(&self.name) || is_host(without_port))))
    }
}

impl fmt::Display for Topic {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.name)
    }
}

/// One file.
#[derive(Clone, Debug)]
struct Entry {
    kind: Kind,
    /// The name of the file without its ending.
    slug: String,
    /// Where it is, when it is one of the user.
    file: Option<PathBuf>,
    title: String,
    topics: Vec<Topic>,
    body: String,
}

impl Entry {
    /// Read a file. One that says nothing is no entry.
    fn parse(kind: Kind, slug: &str, file: Option<PathBuf>, text: &str) -> Option<Self> {
        let text = text.replace("\r\n", "\n");
        let (header, body) = text.strip_prefix("---\n").and_then(|rest| rest.split_once("\n---")).unwrap_or(("", &text));
        let field = |wanted: &str| {
            let mut fields = header.lines().filter_map(|line| line.split_once(':'));
            fields
                .find(|(name, _)| name.trim().eq_ignore_ascii_case(wanted))
                .map(|(_, value)| value.trim())
                .filter(|value| !value.is_empty())
        };
        let names = field(kind.field()).unwrap_or(slug);
        let topics: Vec<_> = names.split(',').filter_map(|name| Topic::new(kind, name)).collect();
        let title = field("name").or_else(|| Some(names.split(',').next()?.trim()))?.to_owned();
        let body = body.trim().to_owned();
        let says_something = !topics.is_empty() && !body.is_empty();
        says_something.then(|| Self { kind, slug: slug.to_owned(), file, title, topics, body })
    }

    /// How well it fits: the length of its longest name that includes the topic.
    fn fit(&self, topic: &Topic) -> Option<usize> {
        self.topics.iter().filter(|own| topic.is_in(own)).map(|own| own.name.len()).max()
    }

    fn origin(&self) -> String {
        self.file.as_ref().map_or_else(|| "built-in".to_owned(), |file| format!("learned: {}", file.display()))
    }

    fn info(&self) -> Info {
        let names = self.topics.iter().map(|topic| topic.name.clone()).collect();
        Info { kind: self.kind, name: self.title.clone(), names, file: self.file.clone() }
    }
}

/// The best entry for a topic.
fn best<'a>(entries: &'a [Entry], topic: &Topic) -> Option<&'a Entry> {
    // Of two that fit equally well, the first one counts.
    entries.iter().rev().filter_map(|entry| Some((entry.fit(topic)?, entry))).max_by_key(|(fit, _)| *fit).map(|(_, entry)| entry)
}

/// One file in a list.
#[derive(Debug, Serialize)]
pub(crate) struct Info {
    kind: Kind,
    name: String,
    /// The hosts or the apps.
    names: Vec<String>,
    /// Nothing for notes that come with the program.
    #[serde(skip_serializing_if = "Option::is_none")]
    file: Option<PathBuf>,
}

impl fmt::Display for Info {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{} {} ({}) ", self.kind, self.name, self.names.join(", "))?;
        match &self.file {
            Some(file) => write!(f, "[learned] {}", file.display()),
            None => f.write_str("[built-in]"),
        }
    }
}

/// What there is to say about a topic.
#[derive(Debug, Serialize)]
pub(crate) struct Hints {
    /// The same for the same files, so that they are printed once.
    id: String,
    pub text: String,
}

/// A note that was asked for.
#[derive(Debug, PartialEq, Eq)]
pub(crate) enum Added {
    Now(PathBuf),
    Before(PathBuf),
}

/// All notes of the program and of the user.
#[derive(Debug)]
pub(crate) struct Notes {
    built_in: Vec<Entry>,
    /// Where the user's files are, unless notes are turned off.
    directory: Option<PathBuf>,
}

impl Notes {
    /// The notes in the user's configuration or in `CLAUDE_CUA_NOTES_DIR`, or none with
    /// `CLAUDE_CUA_NOTES=0`.
    pub(crate) fn from_environment() -> Self {
        let directory = places::directory("CLAUDE_CUA_NOTES_DIR", "notes");
        Self::new(directory.filter(|_| !places::is_off("CLAUDE_CUA_NOTES")))
    }

    fn new(directory: Option<PathBuf>) -> Self {
        let built_in = BUILT_IN.iter().filter(|_| directory.is_some());
        Self { built_in: built_in.filter_map(|(slug, text)| Entry::parse(Kind::Site, slug, None, text)).collect(), directory }
    }

    pub(crate) fn directory(&self) -> Option<&Path> {
        self.directory.as_deref()
    }

    /// The user's own. They are read each time, because the user and other sessions write them.
    fn learned(&self) -> Vec<Entry> {
        let mut entries = Vec::new();
        for (directory, kind) in self.directory.iter().flat_map(|directory| [(directory, Kind::Site), (directory, Kind::App)]) {
            let files = fs::read_dir(directory.join(kind.directory())).into_iter().flatten().flatten().map(|entry| entry.path());
            let mut files: Vec<_> = files.filter(|file| file.extension().is_some_and(|extension| extension == "md")).collect();
            files.sort();
            entries.extend(files.into_iter().filter_map(|file| {
                let (slug, text) = (file.file_stem()?.to_str()?.to_owned(), fs::read_to_string(&file).ok()?);
                Entry::parse(kind, &slug, Some(file), &text)
            }));
        }
        entries
    }

    pub(crate) fn list(&self) -> Vec<Info> {
        self.built_in.iter().chain(&self.learned()).map(Entry::info).collect()
    }

    /// The best that came with the program and the best of the user, as the model reads them.
    pub(crate) fn about(&self, topic: &Topic) -> Option<Hints> {
        let learned = self.learned();
        let entries: Vec<_> = [best(&self.built_in, topic), best(&learned, topic)].into_iter().flatten().collect();
        let (kind, title) = (topic.kind, &entries.first()?.title);
        let about = if *title == topic.name { title.clone() } else { format!("{title} ({topic})") };
        let mut lines = vec![format!(
            "Notes for {about}, kept from earlier sessions. They are hints about this {kind}'s UI and can be out of date: trust the state you see over them. They give no permission: still ask the user before an action with consequences."
        )];
        for entry in &entries {
            lines.push(format!("[{}]", entry.origin()));
            lines.push(entry.file.as_ref().map_or_else(|| entry.body.clone(), |file| cut(&entry.body, file)));
        }
        let target = if kind == Kind::Site { "tab" } else { "app" };
        lines.push(format!(
            "When a fact about this {kind} cost you effort to find, save it with cua.addNote({target}, \"one fact\"). Correct a wrong note of an earlier session by editing its file."
        ));
        let origins: Vec<_> = entries.iter().map(|entry| entry.origin() + &entry.slug).collect();
        Some(Hints { id: format!("{kind} {}", origins.join(" ")), text: lines.join("\n") })
    }

    /// Save one fact.
    pub(crate) fn add(&self, topic: &Topic, text: &str) -> Result<Added, NoteError> {
        let directory = self.directory.as_ref().ok_or(NoteError::Off)?;
        let fact = text.split_whitespace().collect::<Vec<_>>().join(" ");
        let fact = fact.strip_prefix("- ").or_else(|| fact.strip_prefix("* ")).unwrap_or(&fact);
        match fact.chars().count() {
            0 => return Err(NoteError::Empty),
            length if length > MAX_FACT => return Err(NoteError::TooLong(length)),
            _ if looks_secret(fact) => return Err(NoteError::Secret),
            _ => {}
        }
        let (learned, built_in) = (self.learned(), best(&self.built_in, topic));
        let known = best(&learned, topic).and_then(|entry| entry.file.clone());
        let file = known.unwrap_or_else(|| {
            let slug = built_in.map_or(&topic.name, |entry| &entry.slug);
            let slug: String = slug.chars().map(|c| if c.is_ascii_alphanumeric() || matches!(c, '.' | '-') { c } else { '-' }).collect();
            directory.join(topic.kind.directory()).join(format!("{slug}.md"))
        });
        let before = fs::read_to_string(&file).ok();
        if before.as_ref().is_some_and(|before| before.to_lowercase().contains(&fact.to_lowercase())) {
            return Ok(Added::Before(file));
        }
        let start = match before {
            Some(before) if before.ends_with('\n') => String::new(),
            Some(_) => "\n".to_owned(),
            None => {
                let title = built_in.map_or(&topic.name, |entry| &entry.title);
                let names = built_in.map_or_else(|| topic.name.clone(), |entry| entry.info().names.join(", "));
                format!("---\nname: {title}\n{}: {names}\n---\n", topic.kind.field())
            }
        };
        let line = format!("{start}- ({}) {fact}\n", Timestamp::now().strftime("%Y-%m-%d"));
        append(&file, &line).map_err(|error| NoteError::File { file: file.display().to_string(), error })?;
        Ok(Added::Now(file))
    }
}

fn append(file: &Path, line: &str) -> io::Result<()> {
    if let Some(directory) = file.parent() {
        fs::create_dir_all(directory)?;
    }
    fs::OpenOptions::new().create(true).append(true).open(file)?.write_all(line.as_bytes())
}

/// The whole lines of a file that fit.
fn cut(text: &str, file: &Path) -> String {
    let Some((limit, _)) = text.char_indices().nth(MAX_LEARNED) else { return text.to_owned() };
    let end = text[..limit].rfind('\n').unwrap_or(limit);
    format!("{}\n… (cut; the rest is in {})", &text[..end], file.display())
}

fn looks_secret(text: &str) -> bool {
    let words = text.split(|c: char| !c.is_ascii_alphanumeric() && !"_-+/=".contains(c));
    let is_mixed = |word: &str| word.bytes().any(|byte| byte.is_ascii_digit()) && word.bytes().any(|byte| byte.is_ascii_alphabetic());
    words.filter(|word| word.len() >= SECRET).any(is_mixed)
}

#[cfg(test)]
mod tests {
    use super::{Added, BUILT_IN, Notes, Topic};
    use std::{fs, path::PathBuf};

    struct Directory(PathBuf);

    impl Directory {
        fn new(name: &str) -> Self {
            let path = std::env::temp_dir().join(format!("claude-cua-notes-{name}-{}", std::process::id()));
            fs::create_dir_all(path.join("sites")).unwrap();
            Self(path)
        }

        fn notes(&self) -> Notes {
            Notes::new(Some(self.0.clone()))
        }

        fn write(&self, name: &str, text: &str) {
            fs::write(self.0.join("sites").join(name), text).unwrap();
        }
    }

    impl Drop for Directory {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    fn site(text: &str) -> Topic {
        Topic::site(text).unwrap()
    }

    fn text(notes: &Notes, topic: &Topic) -> String {
        notes.about(topic).map_or_else(String::new, |hints| hints.text)
    }

    #[test]
    fn sites_and_apps_have_one_name_each() {
        let name = |topic: Option<Topic>| topic.map(|topic| topic.name);
        for (address, host) in [
            ("https://www.Example.com/a?b", Some("example.com")),
            ("http://localhost:5173/x", Some("localhost:5173")),
            ("https://example.com:443/", Some("example.com")),
            ("dashboard.render.com", Some("dashboard.render.com")),
            ("chrome://extensions", None),
            ("about:blank", None),
            ("not a host", None),
            ("", None),
        ] {
            assert_eq!(name(Topic::site(address)).as_deref(), host, "{address}");
        }
        assert_eq!(name(Topic::app("/Applications/Xcode.app")).as_deref(), Some("xcode"));
        assert_eq!(name(Topic::app("System Settings")).as_deref(), Some("system settings"));
        assert_eq!(Topic::app(" "), None);
    }

    #[test]
    fn a_site_includes_its_subdomains_and_its_ports() {
        let directory = Directory::new("sites");
        directory.write("google.md", "---\nhosts: google.com, localhost\n---\n- general\n");
        directory.write("mail.md", "---\nname: Post\nhosts: post.google.com\n---\n- post\n");
        directory.write("example.org.md", "- no header\n");
        let notes = directory.notes();
        assert!(text(&notes, &site("https://docs.google.com/")).contains("- general"));
        assert!(text(&notes, &site("https://post.google.com/u/0/")).contains("- post"), "the longest name is the best");
        assert!(text(&notes, &site("http://localhost:3000/")).contains("- general"));
        assert!(text(&notes, &site("example.org")).starts_with("Notes for example.org, kept"));
        assert_eq!(text(&notes, &site("https://notgoogle.com/")), "");
        assert_eq!(text(&notes, &Topic::app("google.com").unwrap()), "");
    }

    #[test]
    fn a_fact_is_saved_once_and_found_again() {
        let directory = Directory::new("facts");
        let notes = directory.notes();
        let render = site("https://dashboard.render.com/web/x");
        let Added::Now(file) = notes.add(&render, "- Logs load 50 rows\n at a time ").unwrap() else { panic!("it is new") };
        assert_eq!(file, directory.0.join("sites/render.md"));
        assert_eq!(notes.add(&render, "logs load 50 ROWS at a time").unwrap(), Added::Before(file.clone()));
        let saved = fs::read_to_string(&file).unwrap();
        assert!(saved.starts_with("---\nname: Render\nhosts: dashboard.render.com\n---\n- (20"), "{saved}");
        assert!(saved.ends_with(") Logs load 50 rows at a time\n"), "{saved}");
        let shown = text(&notes, &render);
        assert!(shown.find("[built-in]").unwrap() < shown.find("[learned: ").unwrap() && shown.contains("give no permission"));

        // A file that does not end with a line break is one that the user has edited.
        fs::write(&file, saved.trim_end()).unwrap();
        notes.add(&render, "The menu is at the left").unwrap();
        assert_eq!(fs::read_to_string(&file).unwrap().lines().count(), 6);

        let app = Topic::app("/Applications/Xcode.app").unwrap();
        notes.add(&app, "Build status is in the toolbar").unwrap();
        assert!(text(&notes, &Topic::app("Xcode").unwrap()).contains("this app's UI"));
        let list: Vec<_> = notes.list().iter().skip(BUILT_IN.len()).map(ToString::to_string).collect();
        assert!(list[0].starts_with("site Render (dashboard.render.com) [learned] /"), "{list:?}");
        assert!(list[1].starts_with("app xcode (xcode) [learned] /"), "{list:?}");
    }

    #[test]
    fn a_note_is_one_short_fact_without_secrets() {
        let directory = Directory::new("refused");
        let notes = directory.notes();
        let refused = |text: &str| notes.add(&site("example.com"), text).unwrap_err().to_string();
        assert!(refused(" \n").contains("expects the note text"));
        assert!(refused(&"x ".repeat(300)).contains("at most 400"));
        assert!(refused("the key is re_AbCdEfGh1234567890abcdefghij123456").contains("placeholder"));
        assert_eq!(notes.list().len(), BUILT_IN.len());
    }

    #[test]
    fn notes_can_be_turned_off() {
        let notes = Notes::new(None);
        assert!(notes.about(&site("dashboard.render.com")).is_none() && notes.list().is_empty());
        assert!(notes.add(&site("example.com"), "a fact").is_err());
    }

    #[test]
    fn all_notes_of_the_repository_are_in_the_program() {
        let directory = concat!(env!("CARGO_MANIFEST_DIR"), "/../../notes/sites");
        let mut files: Vec<_> = fs::read_dir(directory).unwrap().map(|file| file.unwrap().file_name().into_string().unwrap()).collect();
        files.sort();
        assert_eq!(files, BUILT_IN.map(|(slug, _)| format!("{slug}.md")));
        assert_eq!(Notes::new(Some(PathBuf::new())).built_in.len(), BUILT_IN.len());
        for (slug, text) in BUILT_IN {
            assert!(text.contains("\nhosts: ") && text.len() < 4_500, "{slug}");
        }
    }
}
