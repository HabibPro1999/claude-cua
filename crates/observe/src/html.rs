//! The text in HTML, for programs that take nothing else.

/// The text of a piece of HTML.
#[must_use]
pub fn html_to_text(html: &str) -> String {
    let mut out = String::with_capacity(html.len());
    let mut rest = html;
    while let Some((text, tag)) = rest.split_once('<') {
        out.push_str(text);
        let Some((tag, after)) = tag.split_once('>') else {
            out.push('<');
            rest = tag;
            continue;
        };
        let name = tag.trim().trim_end_matches('/').trim_end().to_lowercase();
        if ["br", "/p", "/div", "/li", "/h1", "/h2", "/h3", "/h4", "/h5", "/h6"].contains(&&*name) {
            out.push('\n');
        }
        rest = after;
    }
    out.push_str(rest);
    out.replace("&nbsp;", " ").replace("&lt;", "<").replace("&gt;", ">").replace("&amp;", "&")
}

#[cfg(test)]
mod tests {
    use super::html_to_text;

    #[test]
    fn html_becomes_text() {
        assert_eq!(html_to_text("<p>a <b>b</b><br/>c</p>d &lt;e&gt; &amp;"), "a b\nc\nd <e> &");
        assert_eq!(html_to_text("1 < 2"), "1 < 2");
    }
}
