use std::collections::BTreeMap;
use std::path::{Component, Path};

use kg_plugins::{PageFileError, SCHEME, ViewGrant, ViewScheme};

use crate::theme::{Families, ThemeState};

const THEME_FILE: &str = "__kagan/theme.css";
const MARKS_PREFIX: &str = "__kagan/marks/";
const MARKS: &[(&str, &[u8])] = &[
    ("next.svg", include_bytes!("../../../assets/marks/next.svg")),
    ("run.svg", include_bytes!("../../../assets/marks/run.svg")),
    (
        "run-failed.svg",
        include_bytes!("../../../assets/marks/run-failed.svg"),
    ),
    (
        "seal-ended.svg",
        include_bytes!("../../../assets/brand/seal-ended.svg"),
    ),
    (
        "seal-failed.svg",
        include_bytes!("../../../assets/brand/seal-failed.svg"),
    ),
    (
        "seal-working.svg",
        include_bytes!("../../../assets/brand/seal-working.svg"),
    ),
];
pub(crate) const PAGE_BODY_CAP: usize = kg_plugins::MESSAGE_CAP + 256;
pub(crate) const MAX_PAGE_REQUESTS: usize = 64;
pub(crate) const PAGE_IPC_HEADROOM: usize = 64;
pub(crate) const PAGE_IPC_QUEUE: usize = MAX_PAGE_REQUESTS + PAGE_IPC_HEADROOM;

pub(crate) const REFUSED_SCHEME: &str = "WebView only opens an http or https page.";
pub(crate) const REFUSED_HOST: &str =
    "WebView only opens 127.0.0.1, localhost, or a host this plugin may fetch.";

pub(crate) fn allowed(url: &str, grants: &[ViewGrant]) -> Result<(), &'static str> {
    let parsed = url::Url::parse(url).map_err(|_| REFUSED_SCHEME)?;
    if !matches!(parsed.scheme(), "http" | "https") {
        return Err(REFUSED_SCHEME);
    }
    if !parsed.username().is_empty() || parsed.password().is_some() {
        return Err(REFUSED_HOST);
    }
    let Some(host) = parsed.host_str() else {
        return Err(REFUSED_SCHEME);
    };
    let port = parsed.port_or_known_default().ok_or(REFUSED_HOST)?;
    if grants.iter().any(|grant| {
        grant.scheme.as_str() == parsed.scheme()
            && grant.port == port
            && (grant.host.eq_ignore_ascii_case(host)
                || (grant.host.eq_ignore_ascii_case("127.0.0.1") && loopback_name(host)))
    }) {
        Ok(())
    } else {
        Err(REFUSED_HOST)
    }
}

fn loopback_name(host: &str) -> bool {
    host == "localhost" || (host_token(host) && host.ends_with(".localhost"))
}

pub(crate) fn panel_allows(plugin: &str, grants: &[ViewGrant], target: &str) -> bool {
    let origin = |url: &str| allows_navigation(plugin, url) || allowed(url, grants).is_ok();
    origin(target)
        || matches!(target, "about:blank" | "about:srcdoc")
        || target.strip_prefix("blob:").is_some_and(origin)
}

pub(crate) fn panel_target(
    plugin: &str,
    file: &str,
    grants: &[ViewGrant],
    url: Option<&str>,
) -> Result<String, String> {
    match url {
        Some(url) => {
            allowed(url, grants).map_err(str::to_owned)?;
            Ok(url.to_owned())
        }
        None => page_url(plugin, file),
    }
}

// The page's base layer: no literals beyond structure, so a theme changes the look alone.
const BASE: &str = r#"body{margin:0;background:var(--bg);color:var(--ink);font-family:var(--font-ui);font-size:var(--text-body);line-height:1.54}
h1,h2{font-size:var(--text-title)}
h3{font-size:var(--text-body)}
h1,h2,h3{margin:0 0 var(--space-sm);font-weight:600;line-height:1.25}
code{padding:0 var(--space-xs);background:var(--surface);border-radius:var(--radius-xs);font-family:var(--font-mono);font-size:var(--text-mono)}
:focus-visible{outline:2px solid var(--focus);outline-offset:2px}
.kagan-button{box-sizing:border-box;display:inline-block;max-width:100%;height:var(--control);padding:0 var(--space-md);overflow:hidden;text-overflow:ellipsis;white-space:nowrap;line-height:calc(var(--control) - 2px);text-align:center;background:var(--raised);color:var(--ink);border:1px solid var(--line);border-radius:var(--radius-md);font-family:var(--font-ui);font-size:var(--text-small);cursor:pointer}
.kagan-button:hover{background:var(--hover)}
.kagan-button.primary{background:var(--action);color:var(--action-ink);border-color:var(--action)}
.kagan-card{padding:var(--space-lg);background:var(--surface);border:1px solid var(--line);border-radius:var(--radius-lg)}
.kagan-row{display:flex;align-items:center;gap:var(--space-sm);min-height:var(--row);padding:var(--space-xs) 0;border-radius:var(--radius-sm);overflow-wrap:anywhere}
.kagan-row>*{min-width:0}
.kagan-row:hover{background:var(--hover)}
.kagan-field{box-sizing:border-box;width:100%;min-height:var(--control);padding:0 var(--space-sm);background:var(--bg);color:var(--ink);border:1px solid var(--input);border-radius:var(--radius-md);font-family:var(--font-ui);font-size:var(--text-small)}
.kagan-chip{display:inline-block;flex:none;min-width:0;max-width:50%;height:var(--control);padding:0 var(--space-sm);overflow:hidden;text-overflow:ellipsis;white-space:nowrap;line-height:var(--control);vertical-align:middle;background:var(--raised);border-radius:var(--radius-xs);font-size:var(--text-small)}
.kagan-empty{padding:var(--space-xxl);color:var(--muted);font-size:var(--text-small);text-align:center}
.kagan-menu{position:absolute;z-index:10;box-sizing:border-box;min-width:160px;margin:0;padding:var(--space-xs);background:var(--raised);color:var(--ink);border:1px solid var(--line);border-radius:var(--radius-md);font-family:var(--font-ui);font-size:var(--text-small)}
.kagan-menu-item{display:flex;align-items:center;gap:var(--space-sm);width:100%;min-height:var(--row);padding:0 var(--space-sm);background:none;color:inherit;border:0;border-radius:var(--radius-sm);font:inherit;text-align:left;white-space:nowrap;cursor:pointer}
.kagan-menu-item:hover,.kagan-menu-item:focus-visible{background:var(--hover)}
.kagan-menu-item:disabled,.kagan-menu-item[aria-disabled="true"]{color:var(--muted);cursor:default}
.kagan-select{box-sizing:border-box;min-height:var(--control);padding:0 var(--space-sm);background:var(--bg);color:var(--ink);border:1px solid var(--input);border-radius:var(--radius-md);font-family:var(--font-ui);font-size:var(--text-small);cursor:pointer}
.kagan-status{display:inline-flex;align-items:center;gap:var(--space-xs);color:var(--muted);font-size:var(--text-small);white-space:nowrap;vertical-align:middle}
.kagan-status::before{content:"";flex:none;display:inline-block;width:calc(var(--space-md) + var(--space-xs));height:calc(var(--space-md) + var(--space-xs));background-color:currentColor}
.kagan-status[data-status="idle"],.kagan-status[data-status="pending"]{color:var(--idle)}
.kagan-status[data-status="idle"]::before,.kagan-status[data-status="pending"]::before{background:radial-gradient(circle,var(--idle) 0,var(--idle) calc(var(--space-xs) / 2),transparent calc(var(--space-xs) / 2))}
.kagan-status[data-status="starting"],.kagan-status[data-status="active"],.kagan-status[data-status="stopping"]{color:var(--working)}
.kagan-status[data-status="starting"]::before,.kagan-status[data-status="active"]::before,.kagan-status[data-status="stopping"]::before{background-color:var(--working);-webkit-mask:url("/__kagan/marks/seal-working.svg") center/contain no-repeat;mask:url("/__kagan/marks/seal-working.svg") center/contain no-repeat;animation:kagan-spin .8s linear infinite}
.kagan-status[data-status="error"]{color:var(--failed)}
.kagan-status[data-status="error"]::before{background-color:var(--failed);-webkit-mask:url("/__kagan/marks/seal-failed.svg") center/contain no-repeat;mask:url("/__kagan/marks/seal-failed.svg") center/contain no-repeat}
@keyframes kagan-spin{to{transform:rotate(360deg)}}
@media (prefers-reduced-motion:reduce){.kagan-status::before{animation:none}}
.kagan-markdown{overflow-wrap:anywhere}
.kagan-markdown>:first-child{margin-top:0}
.kagan-markdown>:last-child{margin-bottom:0}
.kagan-markdown p,.kagan-markdown ul,.kagan-markdown ol,.kagan-markdown blockquote,.kagan-markdown pre,.kagan-markdown table{margin:0 0 var(--space-sm)}
.kagan-markdown ul,.kagan-markdown ol{padding-left:var(--space-lg)}
.kagan-markdown li+li{margin-top:var(--space-xs)}
.kagan-markdown strong{font-weight:600}
.kagan-markdown a{color:var(--accent)}
.kagan-markdown blockquote{padding-left:var(--space-md);border-left:2px solid var(--line);color:var(--muted)}
.kagan-markdown pre{padding:var(--space-sm);overflow:auto;background:var(--surface);border-radius:var(--radius-sm);font-family:var(--font-mono);font-size:var(--text-mono)}
.kagan-markdown pre code{padding:0;background:none}
.kagan-markdown table{border-collapse:collapse;width:100%}
.kagan-markdown th,.kagan-markdown td{padding:var(--space-xs) var(--space-sm);border:1px solid var(--line);text-align:left}
.kagan-markdown hr{margin:var(--space-md) 0;border:0;border-top:1px solid var(--line)}
.kagan-markdown img{max-width:100%}
"#;

pub(crate) struct Served {
    pub(crate) status: u16,
    pub(crate) mime: &'static str,
    pub(crate) body: Vec<u8>,
    pub(crate) csp: String,
}

// Only the plugin's own origin passes.
pub(crate) fn allows_navigation(plugin: &str, target: &str) -> bool {
    let target = unwork(target);
    let Ok(url) = url::Url::parse(&target) else {
        return false;
    };
    if !url.username().is_empty() || url.password().is_some() || url.port().is_some() {
        return false;
    }
    url.scheme() == SCHEME && url.host_str() == Some(plugin)
}

// WebView2 serves `kagan-plugin://<id>/` as `http://kagan-plugin.<id>/`, and navigation reports
// that form. The protocol handler gets the original back.
#[cfg(any(test, target_os = "windows"))]
fn unwork(target: &str) -> std::borrow::Cow<'_, str> {
    use std::borrow::Cow;
    let Some(rest) = target
        .strip_prefix("http://")
        .and_then(|rest| rest.strip_prefix(SCHEME))
        .and_then(|rest| rest.strip_prefix('.'))
    else {
        return Cow::Borrowed(target);
    };
    let (host, tail) = rest.split_at(rest.find(['/', '?', '#']).unwrap_or(rest.len()));
    Cow::Owned(format!("{SCHEME}://{host}{tail}"))
}

#[cfg(not(any(test, target_os = "windows")))]
fn unwork(target: &str) -> std::borrow::Cow<'_, str> {
    std::borrow::Cow::Borrowed(target)
}

// Only the page's own files load, plus fetch to the `powers.fetch` grants: remote grants
// stay `https`, and a loopback grant stays `http` on its approved port.
pub(crate) fn csp(grants: &[ViewGrant]) -> String {
    let mut connect = String::from("'self'");
    for grant in grants {
        if !host_token(&grant.host) {
            continue;
        }
        match grant.scheme {
            ViewScheme::Https => {
                connect.push_str(" https://");
                connect.push_str(&grant.host);
            }
            ViewScheme::Http => {
                connect.push_str(" http://");
                connect.push_str(&grant.host);
                connect.push(':');
                connect.push_str(&grant.port.to_string());
            }
        }
    }
    format!(
        "default-src 'none'; script-src 'self'; style-src 'self'; img-src 'self' data:; font-src 'self'; connect-src {connect}; frame-src 'none'; object-src 'none'; base-uri 'none'; form-action 'none'"
    )
}

pub(crate) fn mime(path: &str) -> &'static str {
    let extension = path
        .rsplit('.')
        .next()
        .unwrap_or_default()
        .to_ascii_lowercase();
    match extension.as_str() {
        "html" | "htm" => "text/html; charset=utf-8",
        "css" => "text/css; charset=utf-8",
        "js" | "mjs" => "text/javascript; charset=utf-8",
        "json" | "map" => "application/json",
        "svg" => "image/svg+xml",
        "png" => "image/png",
        "jpg" | "jpeg" => "image/jpeg",
        "gif" => "image/gif",
        "webp" => "image/webp",
        "ico" => "image/x-icon",
        "woff" => "font/woff",
        "woff2" => "font/woff2",
        "txt" => "text/plain; charset=utf-8",
        "wasm" => "application/wasm",
        _ => "application/octet-stream",
    }
}

pub(crate) fn theme_css(cx: &gpui::App) -> String {
    let state = ThemeState::global(cx);
    let state = state.read(cx);
    stylesheet(&state_tokens(state), scheme(state.mode))
}

fn state_tokens(state: &ThemeState) -> Vec<(&'static str, String)> {
    tokens(&state.palette, &state.look(), &state.families())
}

pub(crate) fn workbench_theme(cx: &gpui::App) -> kg_plugins::WorkbenchTheme {
    let state = ThemeState::global(cx);
    workbench_theme_of(state.read(cx))
}

pub(crate) fn workbench_theme_of(state: &ThemeState) -> kg_plugins::WorkbenchTheme {
    kg_plugins::WorkbenchTheme {
        id: state.theme_id().to_owned(),
        mode: scheme(state.mode).to_owned(),
        colors: workbench_colors(&state.palette),
        css_vars: state_tokens(state)
            .into_iter()
            .map(|(name, value)| (name.to_owned(), value))
            .collect(),
    }
}

fn workbench_colors(palette: &kg_domain::Palette) -> kg_plugins::WorkbenchColors {
    kg_plugins::WorkbenchColors {
        bg: palette.bg.hex(),
        sky: palette.sky().hex(),
        surface: palette.surface.hex(),
        sidebar: palette.surface.hex(),
        raised: palette.raised.hex(),
        hover: palette.hover.unwrap_or(palette.raised).hex(),
        ink: palette.ink.hex(),
        muted: palette.muted.hex(),
        line: palette.line.hex(),
        accent: palette.accent.hex(),
        action: palette.action.unwrap_or(palette.ink).hex(),
        action_ink: palette.primary_foreground.hex(),
        focus: palette.ink.hex(),
        needs: palette.needs.hex(),
        working: palette.working.hex(),
        failed: palette.failed.hex(),
        idle: palette.idle.hex(),
        added: palette.added().hex(),
        selection: palette.selection().hex(),
        input: palette.input().hex(),
    }
}

fn stylesheet(tokens: &[(&'static str, String)], scheme: &str) -> String {
    let declarations = tokens
        .iter()
        .map(|(name, value)| format!("{name}:{value}"))
        .collect::<Vec<_>>()
        .join(";");
    format!(":root{{{declarations};color-scheme:{scheme}}}\n{BASE}")
}

fn scheme(mode: kg_kit::component::ThemeMode) -> &'static str {
    match mode {
        kg_kit::component::ThemeMode::Light => "light",
        kg_kit::component::ThemeMode::Dark => "dark",
    }
}

fn font_stack(family: &str, fallbacks: &str) -> String {
    let name = if family.contains(char::is_whitespace) {
        format!("\"{family}\"")
    } else {
        family.to_owned()
    };
    format!("{name},{fallbacks}")
}

fn tokens(
    palette: &kg_domain::Palette,
    look: &kg_domain::Look,
    families: &Families,
) -> Vec<(&'static str, String)> {
    let colors = workbench_colors(palette);
    let px = |value: u16| format!("{value}px");
    let mut tokens: Vec<(&'static str, String)> = [
        ("--bg", colors.bg),
        ("--sky", colors.sky),
        ("--surface", colors.surface),
        ("--raised", colors.raised),
        ("--hover", colors.hover),
        ("--ink", colors.ink),
        ("--muted", colors.muted),
        ("--line", colors.line),
        ("--accent", colors.accent),
        ("--action", colors.action),
        ("--action-ink", colors.action_ink),
        ("--focus", colors.focus),
        ("--needs", colors.needs),
        ("--failed", colors.failed),
        ("--idle", colors.idle),
        ("--added", colors.added),
        ("--working", colors.working),
        ("--selection", colors.selection),
        ("--input", colors.input),
    ]
    .into_iter()
    .collect();
    tokens.extend([
        ("--space-xs", px(look.space.xs)),
        ("--space-sm", px(look.space.sm)),
        ("--space-md", px(look.space.md)),
        ("--space-lg", px(look.space.lg)),
        ("--space-xl", px(look.space.xl)),
        ("--space-xxl", px(look.space.xxl)),
        ("--radius-xs", px(look.radius.radius)),
        ("--radius-sm", px(look.radius.radius)),
        ("--radius-md", px(look.radius.radius)),
        ("--radius-lg", px(look.radius.radius)),
        ("--text-caption", px(look.type_sizes.caption)),
        ("--text-small", px(look.type_sizes.body)),
        ("--text-body", px(look.type_sizes.body)),
        ("--text-title", px(look.type_sizes.title)),
        ("--text-display", px(look.type_sizes.display)),
        ("--text-mono", px(look.type_sizes.mono)),
        ("--row", px(look.row)),
        ("--control", px(look.control)),
        (
            "--font-ui",
            font_stack(
                &families.ui,
                "system-ui,-apple-system,\"Segoe UI\",sans-serif",
            ),
        ),
        (
            "--font-mono",
            font_stack(&families.mono, "ui-monospace,Menlo,Consolas,monospace"),
        ),
    ]);
    tokens
}

pub(crate) fn serve(
    root: &Path,
    plugin: &str,
    method: &str,
    target: &str,
    grants: &[ViewGrant],
    theme: &str,
) -> Served {
    let csp = csp(grants);
    let refuse = |status| Served {
        status,
        mime: "text/plain; charset=utf-8",
        body: Vec::new(),
        csp: csp.clone(),
    };
    if !matches!(method, "GET" | "HEAD") {
        return refuse(405);
    }
    if !allows_navigation(plugin, target) {
        return refuse(403);
    }
    let Some(path) = request_path(target) else {
        return refuse(403);
    };
    if path.eq_ignore_ascii_case(THEME_FILE) {
        return Served {
            status: 200,
            mime: mime(THEME_FILE),
            body: if method == "HEAD" {
                Vec::new()
            } else {
                theme.as_bytes().to_vec()
            },
            csp,
        };
    }
    let lower = path.to_ascii_lowercase();
    if let Some(name) = lower.strip_prefix(MARKS_PREFIX) {
        return match MARKS
            .iter()
            .find(|(mark, _)| name.eq_ignore_ascii_case(mark))
        {
            Some((_, bytes)) => Served {
                status: 200,
                mime: "image/svg+xml",
                body: if method == "HEAD" {
                    Vec::new()
                } else {
                    bytes.to_vec()
                },
                csp,
            },
            None => refuse(404),
        };
    }
    let body = match kg_plugins::read_plugin_file(root, &path) {
        Ok(body) => body,
        Err(PageFileError::Missing) => return refuse(404),
        Err(PageFileError::TooBig) => return refuse(413),
        Err(PageFileError::Refused) => return refuse(403),
    };
    Served {
        status: 200,
        mime: mime(&path),
        body: if method == "HEAD" { Vec::new() } else { body },
        csp,
    }
}

// Builds the page URL for `file`, encoding spaces, `#` and `?` so they stay in the path.
pub(crate) fn page_url(plugin: &str, file: &str) -> Result<String, String> {
    let mut url = url::Url::parse(&format!("{SCHEME}://{plugin}/"))
        .map_err(|_| format!("plugin id {plugin:?} is not a page origin"))?;
    // `set_path` leaves a bare `%` alone. Encode it so the request path is decoded exactly once.
    url.set_path(&format!("/{}", file.replace('%', "%25")));
    Ok(url.to_string())
}

// A URL parser would strip `.` and `..` first, which hides traversal from the check.
fn request_path(target: &str) -> Option<String> {
    let rest = target.split_once("://")?.1;
    let encoded = rest.split_once('/')?.1.split(['?', '#']).next()?;
    let decoded = percent_decode(encoded)?;
    let path = decoded.as_str();
    if path.is_empty()
        || path.contains('\\')
        || path.contains('\0')
        || path.starts_with('/')
        || Path::new(path).is_absolute()
        || !Path::new(path)
            .components()
            .all(|part| matches!(part, Component::Normal(_)))
    {
        return None;
    }
    Some(path.to_owned())
}

fn percent_decode(encoded: &str) -> Option<String> {
    let bytes = encoded.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut index = 0;
    while index < bytes.len() {
        if bytes[index] == b'%' {
            let high = hex_digit(*bytes.get(index + 1)?)?;
            let low = hex_digit(*bytes.get(index + 2)?)?;
            out.push((high << 4) | low);
            index += 3;
        } else {
            out.push(bytes[index]);
            index += 1;
        }
    }
    String::from_utf8(out).ok()
}

#[cfg(test)]
fn percent_encode_non_alphanumeric(text: &str) -> String {
    const HEX: &[u8; 16] = b"0123456789ABCDEF";
    let mut out = String::new();
    for byte in text.bytes() {
        if byte.is_ascii_alphanumeric() {
            out.push(char::from(byte));
        } else {
            out.push('%');
            out.push(char::from(HEX[usize::from(byte >> 4)]));
            out.push(char::from(HEX[usize::from(byte & 0x0f)]));
        }
    }
    out
}

fn hex_digit(byte: u8) -> Option<u8> {
    match byte {
        b'0'..=b'9' => Some(byte - b'0'),
        b'a'..=b'f' => Some(byte - b'a' + 10),
        b'A'..=b'F' => Some(byte - b'A' + 10),
        _ => None,
    }
}

pub(crate) fn busy_reply(body: &str) -> Option<String> {
    match decode_page_message(body)? {
        PageMessage::Request { id, .. } => page_reply(&id, &Err("busy".into())),
        _ => None,
    }
}

// The message goes in as a string literal, so its quotes cannot break the script.
pub(crate) fn page_event(message: &str) -> Option<String> {
    let literal = serde_json::to_string(message).ok()?;
    Some(format!(
        "window.dispatchEvent(new CustomEvent(\"kagan\",{{detail:JSON.parse({literal})}}))"
    ))
}

pub(crate) enum PageMessage {
    Post(String),
    Request { id: String, message: String },
    Escape,
    TabNext,
    TabPrev,
}

pub(crate) fn decode_page_message(raw: &str) -> Option<PageMessage> {
    let value: serde_json::Value = serde_json::from_str(raw).ok()?;
    let parts = value.as_array()?;
    match parts.as_slice() {
        [serde_json::Value::String(kind)] if kind == "escape" => Some(PageMessage::Escape),
        [
            serde_json::Value::String(kind),
            serde_json::Value::String(direction),
        ] if kind == "tab" => match direction.as_str() {
            "next" => Some(PageMessage::TabNext),
            "prev" => Some(PageMessage::TabPrev),
            _ => None,
        },
        [serde_json::Value::String(kind), message] if kind == "post" => {
            Some(PageMessage::Post(serde_json::to_string(message).ok()?))
        }
        [
            serde_json::Value::String(kind),
            serde_json::Value::String(id),
            message,
        ] if kind == "request" => {
            if id.is_empty() || id.len() > 64 {
                return None;
            }
            Some(PageMessage::Request {
                id: id.clone(),
                message: serde_json::to_string(message).ok()?,
            })
        }
        _ => None,
    }
}

pub(crate) fn page_reply(
    id: &str,
    reply: &std::result::Result<serde_json::Value, String>,
) -> Option<String> {
    let (ok, value) = match reply {
        Ok(value) => ("true", serde_json::to_string(value).ok()?),
        Err(message) => ("false", serde_json::to_string(message).ok()?),
    };
    let id = serde_json::to_string(id).ok()?;
    let id = serde_json::to_string(&id).ok()?;
    let value = serde_json::to_string(&value).ok()?;
    Some(format!(
        "window.__kagan_reply(JSON.parse({id}),{ok},JSON.parse({value}))"
    ))
}

pub(crate) const BRIDGE: &str = r#"(function(){var cap=1048576,encoder=new TextEncoder(),next=1,inFlight=0,pending=Object.create(null);function bytes(text){return encoder.encode(text).length;}function send(message){var text;try{text=JSON.stringify(message);}catch(e){return null;}return typeof text==="string"?text:null;}function post(message){var text=send(message);if(text===null)throw new TypeError("a page message must be JSON");if(bytes(text)>cap)throw new TypeError("a page message is over the "+cap+"-byte limit");window.ipc.postMessage('["post",'+text+']');}function request(message){return new Promise(function(resolve,reject){var text=send(message);if(text===null){reject(new TypeError("a page message must be JSON"));return;}if(bytes(text)>cap){reject(new TypeError("a page message is over the "+cap+"-byte limit"));return;}if(inFlight>=64){reject(new Error("the page has 64 requests in flight"));return;}var id=String(next++);pending[id]={resolve:resolve,reject:reject};inFlight++;window.ipc.postMessage('["request","'+id+'",'+text+']');});}window.__kagan_reply=function(id,ok,value){var p=pending[id];if(!p)return;delete pending[id];inFlight--;if(ok)p.resolve(value);else p.reject(new Error(String(value)));};window.kagan=Object.freeze({post:post,request:request});window.addEventListener("keydown",function(event){if(event.key!=="Escape")return;setTimeout(function(){if(!event.defaultPrevented)window.ipc.postMessage('["escape"]');},0);},true);function focusables(){var nodes=document.querySelectorAll('a[href],button,input,select,textarea,summary,[tabindex],[contenteditable]:not([contenteditable="false"])');return Array.prototype.filter.call(nodes,function(el){if(el.disabled||el.type==="hidden"||el.getAttribute("tabindex")==="-1"||el.getAttribute("aria-hidden")==="true")return false;var style=window.getComputedStyle(el);return style.visibility!=="hidden"&&style.display!=="none";});}window.addEventListener("keydown",function(event){if(event.key!=="Tab"||event.defaultPrevented||event.altKey||event.ctrlKey||event.metaKey)return;var list=focusables(),i=list.indexOf(document.activeElement);if(!list.length){event.preventDefault();window.ipc.postMessage(event.shiftKey?'["tab","prev"]':'["tab","next"]');return;}if(i<0)return;if(event.shiftKey?i!==0:i!==list.length-1)return;event.preventDefault();window.ipc.postMessage(event.shiftKey?'["tab","prev"]':'["tab","next"]');});var link=document.getElementById("kagan-theme");if(!link){link=document.createElement("link");link.id="kagan-theme";link.rel="stylesheet";link.href=new URL("/__kagan/theme.css",window.location.href).href;var head=document.head||document.documentElement;head.insertBefore(link,head.firstChild);}})();"#;

// Sets the theme tokens, then changes the stylesheet's `?v=` so the view fetches it again.
pub(crate) fn theme_refresh(cx: &gpui::App) -> String {
    let state = ThemeState::global(cx);
    let state = state.read(cx);
    refresh(&state_tokens(state), scheme(state.mode))
}

fn refresh(tokens: &[(&'static str, String)], scheme: &str) -> String {
    let vars: BTreeMap<&str, &str> = tokens
        .iter()
        .map(|(name, value)| (*name, value.as_str()))
        .collect();
    let vars = serde_json::to_string(&vars).unwrap_or_else(|_| "{}".into());
    format!(
        concat!(
            "(function(){{var r=document.documentElement;",
            "var v={vars};",
            "for(var k in v)r.style.setProperty(k,v[k]);",
            "r.style.colorScheme='{scheme}';",
            "var link=document.getElementById('kagan-theme');",
            "if(link){{link.href=link.href.split('?')[0]+'?v='+Date.now();",
            "link.dispatchEvent(new Event('load'));}}}})();"
        ),
        vars = vars,
        scheme = scheme,
    )
}

fn host_token(host: &str) -> bool {
    !host.is_empty()
        && host.len() <= 253
        && !host.starts_with('.')
        && !host.ends_with('.')
        && !host.contains("..")
        && host
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || byte == b'.' || byte == b'-')
}

#[cfg(test)]
mod tests;

// The stylesheet text the web view's protocol callback reads.
//
// That callback is not a GPUI context, so the text cannot live in an entity.
mod theme_cell {
    #![expect(
        clippy::disallowed_types,
        reason = "the WebKit callback needs a std Arc<Mutex> because it has no GPUI context"
    )]

    use std::sync::{Arc, Mutex};

    #[derive(Clone)]
    pub(crate) struct ThemeCss(Arc<Mutex<String>>);

    impl ThemeCss {
        pub(crate) fn new(css: String) -> Self {
            Self(Arc::new(Mutex::new(css)))
        }

        pub(crate) fn get(&self) -> String {
            kg_core::lock(&self.0).clone()
        }

        pub(crate) fn set(&self, css: String) {
            *kg_core::lock(&self.0) = css;
        }
    }
}

pub(crate) use theme_cell::ThemeCss;
