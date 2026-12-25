//! The JavaScript that runs inside pages, one file of `page/` per function.

use serde::Serialize;

/// A function for a page. `this` is the element that it is about, if any.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Function(&'static str);

macro_rules! function {
    ($name:literal $(, $helper:literal)*) => {
        Function(concat!(
            "function (...args) {\n",
            $(include_str!(concat!("page/helpers/", $helper, ".js")),)*
            "return (", include_str!(concat!("page/", $name, ".js")), ").apply(this, args); }"
        ))
    };
}

pub(crate) const SET_VALUE: Function = function!("set_value");
pub(crate) const SELECT_TEXT: Function = function!("select_text");
pub(crate) const PASTE: Function = function!("paste", "focused");
pub(crate) const POINTER: Function = function!("pointer");
pub(crate) const SCROLL: Function = function!("scroll");
pub(crate) const SCROLL_POSITION: Function = function!("scroll_position");
pub(crate) const CHOOSE_OPTION: Function = function!("choose_option");
pub(crate) const QUERY_CSS: Function = function!("query_css", "deep");
pub(crate) const QUERY_ATTRIBUTE: Function = function!("query_attribute", "deep");
pub(crate) const FIND_TEXT: Function = function!("find_text", "deep");
pub(crate) const FIND_LABEL: Function = function!("find_label", "deep");
pub(crate) const FILTER_TEXT: Function = function!("filter_text");
pub(crate) const DESCRIBE: Function = function!("describe");
pub(crate) const ELEMENT_INFO: Function = function!("element_info");
pub(crate) const FRAME_LINE: Function = function!("frame_line", "frame_line");
pub(crate) const READ_TEXT: Function = function!("read_text", "frame_line", "table_rows");
pub(crate) const READ_TABLE: Function = function!("read_table", "deep", "table_rows");
pub(crate) const FIND_IN_TEXT: Function = function!("find_in_text");
pub(crate) const REPAINT: Function = function!("repaint");
pub(crate) const HOLD_DIALOGS: Function = function!("hold_dialogs");
pub(crate) const BLUR: Function = Function("function () { this.blur?.(); }");
pub(crate) const CONTAINS: Function = Function("function (other) { return this.contains(other); }");
pub(crate) const TEXT_CONTENT: Function = Function("function () { return this.textContent; }");
pub(crate) const ATTRIBUTE: Function = Function("function (name) { return this.getAttribute(name); }");

pub(crate) const RELEASE_DIALOGS: &str = "window.__claudeCuaDialogs?.release()";
/// The number of changes so far, or -1 without a document.
pub(crate) const MUTATION_COUNT: &str = concat!("((", include_str!("page/change_counter.js"), ")?.n ?? -1)");
/// The same text only as long as the accessibility tree of the document is the same.
pub(crate) const CHANGE_STAMP: &str = concat!("(c => c && `${c.id}:${c.n}:${c.e}`)(", include_str!("page/change_counter.js"), ")");
/// The element with the focus, as an object.
pub(crate) const FOCUSED: &str = concat!("(() => {\n", include_str!("page/helpers/focused.js"), "return focused(); })()");
/// Whether the element with the focus takes several lines.
pub(crate) const FOCUS_IS_MULTILINE: &str = concat!(
    "(() => {\n",
    include_str!("page/helpers/focused.js"),
    "const el = focused(); return el.tagName === \"TEXTAREA\" || Boolean(el.isContentEditable); })()"
);

impl Function {
    pub(crate) const fn declaration(self) -> &'static str {
        self.0
    }

    /// An expression that calls it, without an element.
    pub(crate) fn call(self, arguments: &impl Serialize) -> String {
        // Arguments are texts, numbers and lists of them, which always become JSON.
        let arguments = serde_json::to_string(arguments).unwrap_or_default();
        format!("({}).apply(document, {arguments})", self.0)
    }

    /// A function for the number of what this one finds.
    pub(crate) fn count(self) -> String {
        format!("function (...args) {{ return ({}).apply(this, args).length; }}", self.0)
    }
}
