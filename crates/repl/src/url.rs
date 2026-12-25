//! What `URL` and `URLSearchParams` are built on: the address parser of the web.

use rquickjs::{Ctx, Exception, Object, prelude::Func};
use url::{Url, quirks};

fn parts<'js>(ctx: &Ctx<'js>, url: &Url) -> rquickjs::Result<Object<'js>> {
    let parts = Object::new(ctx.clone())?;
    parts.set("href", quirks::href(url))?;
    parts.set("origin", quirks::origin(url))?;
    parts.set("protocol", quirks::protocol(url))?;
    parts.set("username", quirks::username(url))?;
    parts.set("password", quirks::password(url))?;
    parts.set("host", quirks::host(url))?;
    parts.set("hostname", quirks::hostname(url))?;
    parts.set("port", quirks::port(url))?;
    parts.set("pathname", quirks::pathname(url))?;
    parts.set("search", quirks::search(url))?;
    parts.set("hash", quirks::hash(url))?;
    Ok(parts)
}

#[expect(clippy::needless_pass_by_value, reason = "JavaScript calls them with values")]
mod calls {
    use super::{Ctx, Exception, Object, Url, parts, quirks};
    use rquickjs::{Result, convert::List};
    use url::form_urlencoded;

    pub(super) fn parse(ctx: Ctx<'_>, address: String, base: Option<String>) -> Result<Object<'_>> {
        let base = base.map(|base| Url::parse(&base)).transpose();
        let url = base.and_then(|base| Url::options().base_url(base.as_ref()).parse(&address));
        let url = url.map_err(|error| Exception::throw_type(&ctx, &format!("Invalid URL {address:?}: {error}")))?;
        parts(&ctx, &url)
    }

    pub(super) fn change(ctx: Ctx<'_>, href: String, part: String, value: String) -> Result<Object<'_>> {
        let invalid = |error| Exception::throw_type(&ctx, &format!("Invalid URL: {error}"));
        let mut url = Url::parse(&href).map_err(invalid)?;
        // In browsers, a part that cannot have the new value keeps its old one.
        let _ = match part.as_str() {
            "href" => return parts(&ctx, &Url::parse(&value).map_err(invalid)?),
            "protocol" => quirks::set_protocol(&mut url, &value),
            "username" => quirks::set_username(&mut url, &value),
            "password" => quirks::set_password(&mut url, &value),
            "host" => quirks::set_host(&mut url, &value),
            "hostname" => quirks::set_hostname(&mut url, &value),
            "port" => quirks::set_port(&mut url, &value),
            always => {
                match always {
                    "pathname" => quirks::set_pathname(&mut url, &value),
                    "search" => quirks::set_search(&mut url, &value),
                    _ => quirks::set_hash(&mut url, &value),
                }
                Ok(())
            }
        };
        parts(&ctx, &url)
    }

    pub(super) fn read_query(query: String) -> Vec<List<(String, String)>> {
        form_urlencoded::parse(query.as_bytes()).map(|(name, value)| List((name.into_owned(), value.into_owned()))).collect()
    }

    pub(super) fn write_query(pairs: Vec<List<(String, String)>>) -> String {
        form_urlencoded::Serializer::new(String::new()).extend_pairs(pairs.into_iter().map(|List(pair)| pair)).finish()
    }
}

/// The functions that `url.js` builds the classes from.
pub(crate) fn functions<'js>(ctx: &Ctx<'js>) -> rquickjs::Result<Object<'js>> {
    let functions = Object::new(ctx.clone())?;
    functions.set("parse", Func::from(calls::parse))?;
    functions.set("change", Func::from(calls::change))?;
    functions.set("readQuery", Func::from(calls::read_query))?;
    functions.set("writeQuery", Func::from(calls::write_query))?;
    Ok(functions)
}
