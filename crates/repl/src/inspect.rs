//! Values as text, close to how Node.js shows them.

use rquickjs::{Array, Ctx, Function, Object, TypedArray, Value, function::This, object::Filter};
use std::fmt::Write as _;

const MAX_DEPTH: usize = 6;
const MAX_ITEMS: usize = 200;
const MAX_STRING: usize = 20_000;
/// Longer lists and objects are printed on several lines.
const MAX_WIDTH: usize = 100;

/// A value as text. A string is shown as it is.
#[expect(clippy::needless_pass_by_value, reason = "JavaScript calls it with a value")]
pub(crate) fn inspect(value: Value<'_>) -> String {
    match value.as_string().map(rquickjs::String::to_string) {
        Some(Ok(text)) => text,
        _ => Inspector { open: Vec::new() }.show(&value),
    }
}

/// An error as text: its name and message, or whatever else was thrown.
pub(crate) fn error_text(thrown: &Value<'_>) -> String {
    match thrown.as_object().filter(|object| object.is_error()) {
        Some(error) => {
            let part = |name| error.get::<_, String>(name).ok().filter(|part| !part.is_empty());
            let name = part("name").unwrap_or_else(|| "Error".to_owned());
            part("message").map_or_else(|| name.clone(), |message| format!("{name}: {message}"))
        }
        None => format!("Error: {}", inspect(thrown.clone())),
    }
}

struct Inspector<'js> {
    /// The objects that are being shown, to notice a circle.
    open: Vec<Object<'js>>,
}

impl<'js> Inspector<'js> {
    fn show(&mut self, value: &Value<'js>) -> String {
        if let Some(object) = value.as_object() {
            return self.show_object(object);
        }
        if let Some(text) = value.as_string() {
            return quoted(&text.to_string().unwrap_or_default());
        }
        if value.is_undefined() {
            return "undefined".to_owned();
        }
        if value.is_big_int() {
            return format!("{}n", converted(value));
        }
        converted(value)
    }

    fn show_object(&mut self, object: &Object<'js>) -> String {
        if self.open.iter().any(|open| open == object) {
            return "[Circular]".to_owned();
        }
        if object.is_error() {
            return format!("[{}]", error_text(object.as_value()));
        }
        let class = class_name(object);
        if object.is_function() {
            let name = object.get::<_, String>("name").unwrap_or_default();
            return if name.is_empty() { "[Function (anonymous)]".to_owned() } else { format!("[Function: {name}]") };
        }
        match class.as_str() {
            "Date" => return method(object, "toISOString").unwrap_or_else(|| "Invalid Date".to_owned()),
            "RegExp" | "URL" | "URLSearchParams" => return method(object, "toString").unwrap_or_default(),
            "Promise" => return "Promise {}".to_owned(),
            _ => {}
        }
        if self.open.len() >= MAX_DEPTH {
            return format!("[{}]", if class.is_empty() { "Object" } else { &class });
        }
        self.open.push(object.clone());
        let shown = self.show_contents(object, &class);
        self.open.pop();
        shown
    }

    fn show_contents(&mut self, object: &Object<'js>, class: &str) -> String {
        if let Some(array) = object.as_array() {
            let items =
                array.iter::<Value>().take(MAX_ITEMS).map(|item| item.map_or_else(|_| "[Threw]".to_owned(), |item| self.show(&item)));
            let items = items.collect();
            return enclosed("", '[', items, array.len(), ']');
        }
        if let Ok(bytes) = TypedArray::<u8>::from_value(object.as_value().clone()) {
            let items = (0..50_u32).take(bytes.len()).map(|at| object.get::<_, u8>(at).unwrap_or_default().to_string()).collect();
            return enclosed(&format!("Uint8Array({}) ", bytes.len()), '[', items, bytes.len(), ']');
        }
        if matches!(class, "Map" | "Set") {
            let size = object.get::<_, usize>("size").unwrap_or(0);
            let items = entries(object).unwrap_or_default();
            let items = items.iter().take(MAX_ITEMS).map(|entry| match (class, entry.as_array()) {
                ("Map", Some(pair)) => {
                    let part = |at| pair.get::<Value>(at).ok();
                    let (key, value) = (part(0).map(|key| self.show(&key)), part(1).map(|value| self.show(&value)));
                    format!("{} => {}", key.unwrap_or_default(), value.unwrap_or_default())
                }
                _ => self.show(entry),
            });
            let items = items.collect();
            return enclosed(&format!("{class}({size}) "), '{', items, size, '}');
        }
        let keys: Vec<String> = object.own_keys(Filter::new().string().enum_only()).flatten().collect();
        let items = keys.iter().take(MAX_ITEMS).map(|key| {
            let value = object.get::<_, Value>(key.as_str()).map_or_else(|_| "[Threw]".to_owned(), |value| self.show(&value));
            if is_identifier(key) { format!("{key}: {value}") } else { format!("{}: {value}", quoted(key)) }
        });
        let items = items.collect();
        let prefix = if matches!(class, "" | "Object") { String::new() } else { format!("{class} ") };
        enclosed(&prefix, '{', items, keys.len(), '}')
    }
}

/// A primitive the way `String(value)` shows it.
fn converted(value: &Value<'_>) -> String {
    let string: rquickjs::Result<Function> = value.ctx().globals().get("String");
    string.and_then(|string| string.call((value.clone(),))).unwrap_or_default()
}

fn method(object: &Object<'_>, name: &str) -> Option<String> {
    object.get::<_, Function>(name).and_then(|method| method.call((This(object.clone()),))).ok()
}

fn class_name(object: &Object<'_>) -> String {
    object.get::<_, Object>("constructor").and_then(|class| class.get("name")).unwrap_or_default()
}

/// The entries of a map or a set as an array.
fn entries<'js>(object: &Object<'js>) -> rquickjs::Result<Vec<Value<'js>>> {
    let ctx: &Ctx = object.ctx();
    let array: Object = ctx.globals().get("Array")?;
    let from: Function = array.get("from")?;
    from.call::<_, Array>((This(array), object.clone()))?.iter().collect()
}

fn is_identifier(key: &str) -> bool {
    !key.starts_with(|char: char| char.is_ascii_digit())
        && !key.is_empty()
        && key.chars().all(|char| char.is_alphanumeric() || "_$".contains(char))
}

/// A string inside another value.
fn quoted(text: &str) -> String {
    let quote = ['\'', '"', '`'].into_iter().find(|quote| !text.contains(*quote)).unwrap_or('\'');
    let mut out = String::from(quote);
    for char in text.chars().take(MAX_STRING) {
        match char {
            '\n' => out.push_str("\\n"),
            '\t' => out.push_str("\\t"),
            '\r' => out.push_str("\\r"),
            '\\' => out.push_str("\\\\"),
            _ if char == quote => out.extend(['\\', char]),
            _ => out.push(char),
        }
    }
    out.push(quote);
    let more = text.chars().count().saturating_sub(MAX_STRING);
    if more > 0 {
        // Writing to a String cannot fail.
        let _ = write!(out, "... {more} more characters");
    }
    out
}

/// Items between brackets, on one line when they fit.
fn enclosed(prefix: &str, open: char, mut items: Vec<String>, total: usize, close: char) -> String {
    if items.is_empty() {
        return format!("{prefix}{open}{close}");
    }
    if total > items.len() {
        items.push(format!("... {} more items", total - items.len()));
    }
    let width: usize = items.iter().map(|item| item.chars().count() + 2).sum();
    if width + prefix.len() + 2 <= MAX_WIDTH && !items.iter().any(|item| item.contains('\n')) {
        return format!("{prefix}{open} {} {close}", items.join(", "));
    }
    let lines: Vec<_> = items.iter().map(|item| format!("  {}", item.replace('\n', "\n  "))).collect();
    format!("{prefix}{open}\n{}\n{close}", lines.join(",\n"))
}
