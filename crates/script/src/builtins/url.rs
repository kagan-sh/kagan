#![expect(
    clippy::needless_pass_by_value,
    reason = "rquickjs callbacks receive their arguments by value"
)]

use rquickjs::{
    Array, Ctx, Exception, FromJs, Object, Result as JsResult, Value as JsValue,
    convert::Coerced,
    function::{Func, Opt},
};
use url::Url;

pub(super) fn install(ctx: &Ctx<'_>) -> JsResult<()> {
    let globals = ctx.globals();
    globals.set("__kg_url_parse", Func::from(url_parse))?;
    globals.set("__kg_url_set_part", Func::from(url_set_part))?;
    globals.set("__kg_url_set_query", Func::from(url_set_query))?;
    globals.set("__kg_form_parse", Func::from(form_parse))?;
    globals.set("__kg_form_stringify", Func::from(form_stringify))?;
    Ok(())
}

fn fields<'js>(ctx: &Ctx<'js>, url: &Url) -> JsResult<Object<'js>> {
    let object = Object::new(ctx.clone())?;
    object.set("href", url.as_str())?;
    object.set("protocol", format!("{}:", url.scheme()))?;
    object.set("username", url.username())?;
    object.set("password", url.password())?;
    let host = url.host_str().unwrap_or_default();
    object.set("hostname", host)?;
    if let Some(port_number) = url.port() {
        object.set("port", port_number.to_string())?;
        object.set("host", format!("{host}:{port_number}"))?;
    } else {
        object.set("port", "")?;
        object.set("host", host)?;
    }
    object.set("pathname", url.path())?;
    object.set(
        "search",
        url.query()
            .map_or_else(String::new, |query| format!("?{query}")),
    )?;
    object.set(
        "hash",
        url.fragment()
            .map_or_else(String::new, |fragment| format!("#{fragment}")),
    )?;
    object.set("origin", url.origin().ascii_serialization())?;
    Ok(object)
}

fn parse_failure(ctx: &Ctx<'_>, message: &str) -> rquickjs::Error {
    Exception::throw_type(ctx, message)
}

fn url_parse<'js>(
    ctx: Ctx<'js>,
    input: JsValue<'js>,
    base: Opt<JsValue<'js>>,
) -> JsResult<Object<'js>> {
    let input = Coerced::<String>::from_js(&ctx, input)?.0;
    let parsed = match base
        .0
        .filter(|value| !value.is_undefined() && !value.is_null())
    {
        Some(base) => {
            let base = Coerced::<String>::from_js(&ctx, base)?.0;
            let base =
                Url::parse(&base).map_err(|error| parse_failure(&ctx, &error.to_string()))?;
            base.join(&input)
                .map_err(|error| parse_failure(&ctx, &error.to_string()))?
        }
        None => Url::parse(&input).map_err(|error| parse_failure(&ctx, &error.to_string()))?,
    };
    fields(&ctx, &parsed)
}

fn url_set_part(
    ctx: Ctx<'_>,
    href: String,
    property: String,
    value: String,
) -> JsResult<Object<'_>> {
    let mut url = Url::parse(&href).map_err(|error| parse_failure(&ctx, &error.to_string()))?;
    let invalid = |error: String| parse_failure(&ctx, &error);
    match property.as_str() {
        "protocol" => url
            .set_scheme(value.trim_end_matches(':'))
            .map_err(|()| invalid(format!("invalid protocol `{value}`")))?,
        "username" => url
            .set_username(&value)
            .map_err(|()| invalid("cannot set the username".into()))?,
        "password" => url
            .set_password(if value.is_empty() { None } else { Some(&value) })
            .map_err(|()| invalid("cannot set the password".into()))?,
        "host" => {
            if value.is_empty() {
                url.set_host(None)
                    .map_err(|_| invalid(format!("invalid host `{value}`")))?;
            } else {
                let (host, port) = split_host_port(&value);
                url.set_host(Some(host))
                    .map_err(|_| invalid(format!("invalid host `{value}`")))?;
                if let Some(port) = port {
                    if port.is_empty() {
                        url.set_port(None)
                            .map_err(|()| invalid(format!("invalid port in host `{value}`")))?;
                    } else {
                        let parsed = port
                            .parse::<u16>()
                            .map_err(|_| invalid(format!("invalid port in host `{value}`")))?;
                        url.set_port(Some(parsed))
                            .map_err(|()| invalid(format!("invalid port in host `{value}`")))?;
                    }
                }
            }
        }
        "hostname" => url
            .set_host(if value.is_empty() { None } else { Some(&value) })
            .map_err(|_| invalid(format!("invalid hostname `{value}`")))?,
        "port" => {
            if value.is_empty() {
                let _ = url.set_port(None);
            } else {
                let port = value
                    .parse::<u16>()
                    .map_err(|_| invalid(format!("invalid port `{value}`")))?;
                url.set_port(Some(port))
                    .map_err(|()| invalid(format!("invalid port `{value}`")))?;
            }
        }
        "pathname" => url.set_path(&value),
        "search" => {
            let query = value.strip_prefix('?').unwrap_or(&value);
            url.set_query(if query.is_empty() { None } else { Some(query) });
        }
        "hash" => {
            let fragment = value.strip_prefix('#').unwrap_or(&value);
            url.set_fragment(if fragment.is_empty() {
                None
            } else {
                Some(fragment)
            });
        }
        _ => return Err(invalid(format!("cannot set URL property `{property}`"))),
    }
    fields(&ctx, &url)
}

fn split_host_port(value: &str) -> (&str, Option<&str>) {
    if value.starts_with('[') {
        return match value.find(']') {
            Some(end) => match value[end + 1..].strip_prefix(':') {
                Some(port) => (&value[..=end], Some(port)),
                None => (value, None),
            },
            None => (value, None),
        };
    }
    match value.rsplit_once(':') {
        Some((host, port)) if !host.contains(':') => (host, Some(port)),
        _ => (value, None),
    }
}

fn url_set_query(ctx: Ctx<'_>, href: String, query: String) -> JsResult<Object<'_>> {
    let mut url = Url::parse(&href).map_err(|error| parse_failure(&ctx, &error.to_string()))?;
    let query = query.strip_prefix('?').unwrap_or(&query);
    url.set_query(if query.is_empty() { None } else { Some(query) });
    fields(&ctx, &url)
}

fn form_parse(ctx: Ctx<'_>, input: String) -> JsResult<Array<'_>> {
    let pairs = Array::new(ctx.clone())?;
    for (index, (key, value)) in url::form_urlencoded::parse(input.as_bytes()).enumerate() {
        let pair = Array::new(ctx.clone())?;
        pair.set(0, key.into_owned())?;
        pair.set(1, value.into_owned())?;
        pairs.set(index, pair)?;
    }
    Ok(pairs)
}

fn form_stringify(ctx: Ctx<'_>, pairs: Vec<Vec<String>>) -> JsResult<String> {
    let mut serializer = url::form_urlencoded::Serializer::new(String::new());
    for pair in pairs {
        if pair.len() != 2 {
            return Err(Exception::throw_type(
                &ctx,
                "URLSearchParams entries are [name, value] pairs",
            ));
        }
        serializer.append_pair(&pair[0], &pair[1]);
    }
    Ok(serializer.finish())
}
