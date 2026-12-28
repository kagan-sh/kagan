#![expect(
    clippy::disallowed_methods,
    reason = "temporary W0-B allowlist: UI filesystem and process call sites are cleaned up in W5"
)]
use super::{
    BRIDGE, MARKS, PageMessage, REFUSED_HOST, REFUSED_SCHEME, allowed, allows_navigation, csp,
    decode_page_message, mime, page_event, page_reply, page_url, panel_allows, panel_target,
    percent_decode, percent_encode_non_alphanumeric, refresh, serve, stylesheet,
};
use crate::theme::Families;
#[cfg(target_os = "macos")]
use crate::web_page::durable_store;
use kg_plugins::{ViewGrant, ViewScheme};

const PLUGIN: &str = "dev.kagan.page";

fn granted(scheme: ViewScheme, host: &str, port: u16) -> ViewGrant {
    ViewGrant {
        scheme,
        host: host.to_owned(),
        port,
    }
}

#[test]
fn a_web_view_only_opens_an_allowed_host() {
    let remote = [granted(ViewScheme::Https, "example.com", 443)];
    let loopback = [granted(ViewScheme::Http, "127.0.0.1", 8080)];
    let open = |url| allowed(url, &remote);
    assert!(allowed("http://127.0.0.1:1/a", &[]).is_err());
    assert!(allowed("https://localhost/a", &[]).is_err());
    assert!(allowed("http://127.0.0.1:8080/a", &loopback).is_ok());
    assert!(allowed("http://127.0.0.1:8081/a", &loopback).is_err());
    assert!(allowed("https://127.0.0.1:8080/a", &loopback).is_err());
    assert!(open("https://example.com/a").is_ok());
    assert!(open("https://EXAMPLE.com/a").is_ok());
    assert!(open("https://example.com:443/a").is_ok());
    assert!(
        allowed(
            "http://127.0.0.1/a",
            &[granted(ViewScheme::Http, "127.0.0.1", 80)]
        )
        .is_ok()
    );
    assert!(open("http://example.com/a").is_err());
    assert!(open("https://example.com:8443/a").is_err());
    assert_eq!(
        allowed("https://example.com/", &[]).unwrap_err(),
        REFUSED_HOST
    );
    assert_eq!(open("file:///etc/passwd").unwrap_err(), REFUSED_SCHEME);
    assert_eq!(
        open("http://127.0.0.1.example.com/").unwrap_err(),
        REFUSED_HOST
    );
    assert!(open("javascript:alert(1)").is_err());
    assert!(open("about:blank").is_err());
    assert!(open("http:///missing").is_err());
    assert_eq!(
        allowed("https://user@example.com/", &remote).unwrap_err(),
        REFUSED_HOST
    );
    assert_eq!(
        allowed("http://user@localhost:8080/", &loopback).unwrap_err(),
        REFUSED_HOST
    );
    assert_eq!(
        allowed("http://user:pass@127.0.0.1:8080/", &loopback).unwrap_err(),
        REFUSED_HOST
    );
}

#[test]
fn a_panel_loads_an_allowed_loopback_address() {
    let grants = [granted(ViewScheme::Http, "127.0.0.1", 8080)];
    let target = panel_target(
        PLUGIN,
        "ui/index.html",
        &grants,
        Some("http://127.0.0.1:8080/app"),
    )
    .unwrap();
    assert_eq!(target, "http://127.0.0.1:8080/app");
}

#[test]
fn a_panel_loads_an_allowed_fetch_host() {
    let grants = [granted(ViewScheme::Https, "files.example", 443)];
    let target = panel_target(
        PLUGIN,
        "ui/index.html",
        &grants,
        Some("https://files.example/draw"),
    )
    .unwrap();
    assert_eq!(target, "https://files.example/draw");
}

#[test]
fn a_panel_refuses_another_host() {
    let grants = [granted(ViewScheme::Https, "files.example", 443)];
    assert_eq!(
        panel_target(
            PLUGIN,
            "ui/index.html",
            &grants,
            Some("https://example.com/"),
        )
        .unwrap_err(),
        REFUSED_HOST
    );
    assert_eq!(
        panel_target(PLUGIN, "ui/index.html", &grants, Some("file:///etc/passwd")).unwrap_err(),
        REFUSED_SCHEME
    );
}

#[test]
fn a_panel_refuses_navigation_away() {
    let grants = [granted(ViewScheme::Https, "files.example", 443)];
    assert!(panel_allows(PLUGIN, &grants, "https://files.example/next"));
    assert!(panel_allows(
        PLUGIN,
        &grants,
        "kagan-plugin://dev.kagan.page/ui/index.html"
    ));
    assert!(!panel_allows(PLUGIN, &grants, "https://example.com/"));
    assert!(!panel_allows(
        PLUGIN,
        &grants,
        "https://files.example.evil.com/"
    ));
}

#[test]
fn a_loopback_grant_covers_localhost_names_on_its_port() {
    let loopback = [granted(ViewScheme::Http, "127.0.0.1", 8080)];
    for url in [
        "http://127.0.0.1:8080/a",
        "http://localhost:8080/a",
        "http://webview-1.localhost:8080/static/a",
        "http://a.b.localhost:8080/a",
    ] {
        assert!(allowed(url, &loopback).is_ok(), "{url}");
        assert!(panel_allows(PLUGIN, &loopback, url), "{url}");
    }
    for url in [
        "http://localhost:8081/a",
        "http://webview-1.localhost:8081/a",
        "https://webview-1.localhost:8080/a",
        "http://webview-1.localhost.example.com:8080/a",
        "http://.localhost:8080/a",
        "http://webview-1.localhost.:8080/a",
        "http://..localhost:8080/a",
        "http://a..localhost:8080/a",
        "http://.a.localhost:8080/a",
        "http://localhost.:8080/a",
        "http://evil-localhost.com:8080/a",
        "http://localhost.evil.com:8080/a",
    ] {
        assert!(allowed(url, &loopback).is_err(), "{url}");
        assert!(!panel_allows(PLUGIN, &loopback, url), "{url}");
    }
    let remote = [granted(ViewScheme::Https, "example.com", 443)];
    assert!(allowed("https://webview-1.localhost/", &remote).is_err());
    assert!(!panel_allows(
        PLUGIN,
        &remote,
        "https://webview-1.localhost/"
    ));
}

#[test]
fn a_panel_allows_safe_frame_documents_of_an_allowed_origin() {
    let grants = [granted(ViewScheme::Http, "127.0.0.1", 47321)];
    for target in [
        "about:blank",
        "about:srcdoc",
        "blob:http://127.0.0.1:47321/5d1f",
        "blob:http://webview-1.localhost:47321/5d1f",
        "blob:kagan-plugin://dev.kagan.page/5d1f",
    ] {
        assert!(panel_allows(PLUGIN, &grants, target), "{target}");
    }
    for target in [
        "blob:https://example.com/5d1f",
        "blob:http://127.0.0.1:8080/5d1f",
        "blob:javascript:alert(1)",
        "blob:about:blank",
        "data:text/html,<script>alert(1)</script>",
        "about:config",
        "about:blank?x",
        "about:blank#x",
        "blob:null/5d1f",
        "blob:data:text/html,<script>alert(1)</script>",
    ] {
        assert!(!panel_allows(PLUGIN, &grants, target), "{target}");
    }
    for target in [
        "about:blank",
        "about:srcdoc",
        "blob:http://127.0.0.1:47321/5d1f",
    ] {
        assert_eq!(
            panel_target(PLUGIN, "ui/index.html", &grants, Some(target)).unwrap_err(),
            REFUSED_SCHEME,
            "{target}"
        );
    }
}

#[test]
fn a_panel_returns_to_its_html_on_null() {
    let grants = [granted(ViewScheme::Https, "files.example", 443)];
    assert_eq!(
        panel_target(PLUGIN, "ui/index.html", &grants, None).unwrap(),
        page_url(PLUGIN, "ui/index.html").unwrap()
    );
}

#[test]
fn the_stylesheet_and_the_refresh_script_share_every_token() {
    let tokens = [
        ("--bg", "#010203".to_owned()),
        ("--ink", "#aabbcc".to_owned()),
    ];
    let css = stylesheet(&tokens, "dark");
    let script = refresh(&tokens, "dark");
    assert!(css.starts_with(":root{--bg:#010203;--ink:#aabbcc;color-scheme:dark}"));
    for (name, value) in &tokens {
        assert!(script.contains(&format!("\"{name}\":\"{value}\"")));
    }
    assert!(script.contains("r.style.colorScheme='dark'"));
}

#[test]
fn the_page_gets_the_themes_density_and_type() {
    let json = r##"{
        "name":"Tight",
        "light":{
            "bg":"#ffffff","surface":"#eeeeee","raised":"#dddddd","ink":"#111111",
            "muted":"#555555","line":"#cccccc","accent":"#aa0000",
            "primaryForeground":"#ffffff","working":"#0000aa","needs":"#aa8800",
            "failed":"#aa0000","idle":"#777777","selection":"#112233","input":"#445566"
        },
        "dark":{
            "bg":"#111111","surface":"#222222","raised":"#333333","ink":"#eeeeee",
            "muted":"#999999","line":"#444444","accent":"#ff8800",
            "primaryForeground":"#111111","working":"#7799ff","needs":"#e8cf80",
            "failed":"#ffa1ad","idle":"#999999"
        },
        "look":{
            "space":{"xs":2,"sm":6,"md":10,"lg":14,"xl":20,"xxl":28},
            "radius":{"radius":3},
            "type":{"caption":10,"body":12,"title":14,"display":24,"mono":11},
            "row":24,"control":20
        }
    }"##;
    let file = kg_domain::ThemeFile::parse(json.as_bytes()).unwrap();
    let css = stylesheet(
        &super::tokens(&file.light, &file.look, &Families::default()),
        "light",
    );
    for want in [
        "--space-xs:2px",
        "--space-sm:6px",
        "--space-md:10px",
        "--space-lg:14px",
        "--space-xl:20px",
        "--space-xxl:28px",
        "--radius-xs:3px",
        "--radius-sm:3px",
        "--radius-md:3px",
        "--radius-lg:3px",
        "--text-caption:10px",
        "--text-small:12px",
        "--text-body:12px",
        "--text-title:14px",
        "--text-display:24px",
        "--text-mono:11px",
        "--row:24px",
        "--control:20px",
        "--selection:#112233",
        "--input:#445566",
        "--bg:#ffffff",
    ] {
        assert!(css.contains(want), "{want} missing from {css}");
    }
}

#[test]
fn a_default_look_keeps_the_numbers_the_page_had_before() {
    let file = kg_domain::ThemeFile::parse(
        br##"{"name":"Tight","light":{
            "bg":"#ffffff","surface":"#eeeeee","raised":"#dddddd","ink":"#111111",
            "muted":"#555555","line":"#cccccc","accent":"#aa0000",
            "primaryForeground":"#ffffff","working":"#0000aa","needs":"#aa8800",
            "failed":"#aa0000","idle":"#777777"
        },"dark":{
            "bg":"#111111","surface":"#222222","raised":"#333333","ink":"#eeeeee",
            "muted":"#999999","line":"#444444","accent":"#ff8800",
            "primaryForeground":"#111111","working":"#7799ff","needs":"#e8cf80",
            "failed":"#ffa1ad","idle":"#999999"
        }}"##,
    )
    .unwrap();
    let css = stylesheet(
        &super::tokens(&file.light, &file.look, &Families::default()),
        "light",
    );
    for want in [
        "--space-xs:4px",
        "--space-sm:8px",
        "--space-md:12px",
        "--space-lg:16px",
        "--space-xl:24px",
        "--space-xxl:32px",
        "--radius-xs:8px",
        "--radius-sm:8px",
        "--radius-md:8px",
        "--radius-lg:8px",
        "--text-caption:11px",
        "--text-small:13px",
        "--text-body:13px",
        "--text-title:15px",
        "--text-display:28px",
        "--text-mono:12px",
        "--row:28px",
        "--control:24px",
        "--selection:#aa0000",
        "--input:#cccccc",
    ] {
        assert!(css.contains(want), "{want} missing from {css}");
    }
}

#[test]
fn navigation_stays_on_the_plugin_origin() {
    assert!(allows_navigation(
        PLUGIN,
        "kagan-plugin://dev.kagan.page/ui/index.html"
    ));
    assert!(!allows_navigation(PLUGIN, "https://example.com/"));
    assert!(!allows_navigation(PLUGIN, "https://files.example/draw"));
    assert!(!allows_navigation(
        PLUGIN,
        "kagan-plugin://dev.other.page/ui/index.html"
    ));
    assert!(!allows_navigation(PLUGIN, "file:///etc/passwd"));
    assert!(!allows_navigation(PLUGIN, "javascript:alert(1)"));
    assert!(!allows_navigation(PLUGIN, "about:blank"));
}

#[test]
fn a_windows_page_keeps_the_plugin_origin_through_webview2() {
    // WebView2 rewrites the page's own origin, and navigation reports the rewritten form.
    let page = "http://kagan-plugin.dev.kagan.page/ui/index.html";
    assert!(allows_navigation(PLUGIN, page));
    assert!(allows_navigation(
        PLUGIN,
        "http://kagan-plugin.dev.kagan.page/a?b#c"
    ));
    assert!(!allows_navigation(
        PLUGIN,
        "http://kagan-plugin.dev.other.page/ui/index.html"
    ));
    assert!(!allows_navigation(
        PLUGIN,
        "http://kagan-plugin.dev.kagan.page:8080/x"
    ));
    assert!(!allows_navigation(PLUGIN, "http://example.com/"));
    assert!(!allows_navigation(
        PLUGIN,
        "http://kagan-plugin.dev.kagan.page@evil.com/"
    ));
    let own = page_url(PLUGIN, "ui/index.html").unwrap();
    assert!(allows_navigation(PLUGIN, &own));
}

#[test]
fn fetch_hosts_are_only_a_connect_source() {
    use kg_plugins::{ViewGrant, ViewScheme};
    let grants = [
        ViewGrant {
            scheme: ViewScheme::Https,
            host: "files.example".into(),
            port: 443,
        },
        ViewGrant {
            scheme: ViewScheme::Https,
            host: "not a host".into(),
            port: 443,
        },
        ViewGrant {
            scheme: ViewScheme::Http,
            host: "127.0.0.1".into(),
            port: 8080,
        },
    ];
    let policy = csp(&grants);
    assert!(policy.contains("connect-src 'self' https://files.example http://127.0.0.1:8080"));
    assert!(!policy.contains("http://files.example"));
    assert!(!policy.contains("https://127.0.0.1"));
    assert!(!policy.contains("not a host"));
    assert!(!policy.contains("example.com "));
    assert!(policy.contains("script-src 'self'"));
    assert!(policy.contains("default-src 'none'"));
    assert!(!allows_navigation(PLUGIN, "https://files.example/draw"));
}

#[test]
fn ipc_only_accepts_the_plugin_origin() {
    assert!(allows_navigation(
        PLUGIN,
        "kagan-plugin://dev.kagan.page/ui/index.html"
    ));
    for foreign in [
        "https://dev.kagan.page/ui/index.html",
        "http://dev.kagan.page/ui/index.html",
        "kagan-plugin://dev.other.page/ui/index.html",
        "kagan-plugin://dev.kagan.page.evil.com/ui/index.html",
        "kagan-plugin://dev.kagan.page:8080/ui/index.html",
        "javascript:alert(1)",
    ] {
        assert!(
            !allows_navigation(PLUGIN, foreign),
            "{foreign} must not reach the page bridge"
        );
    }
}

#[test]
fn mime_types_follow_the_extension() {
    assert_eq!(mime("ui/index.html"), "text/html; charset=utf-8");
    assert_eq!(mime("ui/INDEX.HTML"), "text/html; charset=utf-8");
    assert_eq!(mime("app.css"), "text/css; charset=utf-8");
    assert_eq!(mime("APP.CSS"), "text/css; charset=utf-8");
    assert_eq!(mime("app.js"), "text/javascript; charset=utf-8");
    assert_eq!(mime("APP.JS"), "text/javascript; charset=utf-8");
    assert_eq!(mime("icon.svg"), "image/svg+xml");
    assert_eq!(mime("pic.png"), "image/png");
    assert_eq!(mime("no-extension"), "application/octet-stream");
}

#[test]
fn the_page_is_served_from_its_own_folder() {
    let root = tempfile::tempdir().unwrap();
    let ui = root.path().join("ui");
    std::fs::create_dir(&ui).unwrap();
    std::fs::write(ui.join("index.html"), b"<p>hello</p>").unwrap();
    std::fs::write(ui.join("app.js"), b"kagan.post(1)").unwrap();
    let page = serve(
        root.path(),
        PLUGIN,
        "GET",
        "kagan-plugin://dev.kagan.page/ui/index.html",
        &[],
        ":root{}",
    );
    assert_eq!(page.status, 200);
    assert_eq!(page.mime, "text/html; charset=utf-8");
    assert_eq!(page.body, b"<p>hello</p>");
    assert!(page.csp.contains("default-src 'none'"));

    let script = serve(
        root.path(),
        PLUGIN,
        "GET",
        "kagan-plugin://dev.kagan.page/ui/app.js",
        &[],
        "",
    );
    assert_eq!(script.mime, "text/javascript; charset=utf-8");

    let theme = serve(
        root.path(),
        PLUGIN,
        "GET",
        "kagan-plugin://dev.kagan.page/__kagan/theme.css",
        &[],
        ":root{--bg:#fff}",
    );
    assert_eq!(theme.status, 200);
    assert_eq!(theme.body, b":root{--bg:#fff}");
    assert_eq!(theme.mime, "text/css; charset=utf-8");
    let theme_case = serve(
        root.path(),
        PLUGIN,
        "GET",
        "kagan-plugin://dev.kagan.page/__KAGAN/theme.css",
        &[],
        ":root{--bg:#fff}",
    );
    assert_eq!(theme_case.status, 200);
    assert_eq!(theme_case.body, b":root{--bg:#fff}");

    assert_eq!(
        serve(
            root.path(),
            PLUGIN,
            "GET",
            "https://example.com/ui/index.html",
            &[],
            ""
        )
        .status,
        403
    );
    assert_eq!(
        serve(
            root.path(),
            PLUGIN,
            "POST",
            "kagan-plugin://dev.kagan.page/ui/index.html",
            &[],
            ""
        )
        .status,
        405
    );
    assert_eq!(
        serve(
            root.path(),
            PLUGIN,
            "GET",
            "kagan-plugin://dev.kagan.page/missing.html",
            &[],
            ""
        )
        .status,
        404
    );
}

#[cfg(unix)]
#[test]
fn a_symlink_out_is_not_served() {
    let root = tempfile::tempdir().unwrap();
    let outside = root.path().join("secret.html");
    std::fs::write(&outside, b"secret-outside").unwrap();
    let plugin = root.path().join("plugin");
    std::fs::create_dir(&plugin).unwrap();
    std::os::unix::fs::symlink(&outside, plugin.join("index.html")).unwrap();
    let served = serve(
        &plugin,
        PLUGIN,
        "GET",
        "kagan-plugin://dev.kagan.page/index.html",
        &[],
        "",
    );
    assert_eq!(served.status, 403);
    assert!(!String::from_utf8_lossy(&served.body).contains("secret-outside"));
}

const BRIDGE_HARNESS: &str = r#"
var __sent = [];
var __listeners = {};
var __timers = [];
var window = globalThis;
window.ipc = { postMessage: function(s) { __sent.push(s); } };
window.location = { href: "kagan-plugin://dev.kagan.page/ui/index.html" };
window.addEventListener = function(type, fn) {
  (__listeners[type] = __listeners[type] || []).push(fn);
};
function setTimeout(fn) { __timers.push(fn); return __timers.length; }
window.setTimeout = setTimeout;
var document = {
  getElementById: function() { return null; },
  createElement: function() { return {}; },
  head: { insertBefore: function() {} },
  documentElement: {}
};
window.document = document;
function TextEncoder() {}
TextEncoder.prototype.encode = function(s) { return { length: s.length }; };
window.TextEncoder = TextEncoder;
function URL(path, base) {
  this.href = String(base).replace(/[^/]*$/, "") + String(path).replace(/^\//, "");
}
window.URL = URL;
"#;

fn run_js(source: &str) -> String {
    let runtime = rquickjs::Runtime::new().expect("a JS runtime");
    let context = rquickjs::Context::full(&runtime).expect("a JS context");
    context
        .with(|ctx| ctx.eval::<String, _>(source))
        .expect("the script ran")
}

fn run_bridge(body: &str) -> String {
    let source = format!("{BRIDGE_HARNESS}\n{BRIDGE}\n(function(){{{body}}})()");
    run_js(&source)
}

#[test]
fn a_page_event_round_trips_its_json_value() {
    for payload in [
        r#"{"from":"plugin"}"#,
        r#""line\u2028break""#,
        r#""quote \"slash \\""#,
    ] {
        let script = page_event(payload).unwrap();
        let source = format!(
            "var __detail; var window={{dispatchEvent:function(e){{__detail=e.detail;}}}}; function CustomEvent(type, init){{this.type=type;this.detail=init.detail;}} {script}; JSON.stringify(__detail)"
        );
        let expected: serde_json::Value = serde_json::from_str(payload).unwrap();
        let got: serde_json::Value = serde_json::from_str(&run_js(&source)).unwrap();
        assert_eq!(got, expected);
    }
}

#[test]
fn the_bridge_posts_and_checks_its_limits() {
    let ok = run_bridge(
        r#"
        kagan.post({ a: 1 });
        if (__sent.length !== 1) throw new Error("post was not sent");
        if (__sent[0] !== '["post",{"a":1}]') throw new Error("post shape: " + __sent[0]);
        var circular = {}; circular.self = circular;
        var nonJson = null;
        try { kagan.post(circular); } catch (e) { nonJson = e; }
        if (!(nonJson instanceof TypeError)) throw new Error("non-JSON post did not throw TypeError");
        var over = null;
        try { kagan.post("x".repeat(1048577)); } catch (e) { over = e; }
        if (!(over instanceof TypeError)) throw new Error("over-cap post did not throw TypeError");
        var request = null;
        try { kagan.request("x".repeat(1048577)); } catch (e) { request = e; }
        if (request) throw new Error("request threw synchronously instead of rejecting");
        return "ok";
        "#,
    );
    assert_eq!(ok, "ok");
}

#[test]
fn the_escape_listener_waits_for_the_key_dispatch_and_respects_prevented() {
    let ok = run_bridge(
        r#"
        var listener = __listeners.keydown && __listeners.keydown[0];
        if (!listener) throw new Error("no keydown listener");
        listener({ key: "Escape", defaultPrevented: false });
        if (__sent.length !== 0) throw new Error("escape posted before the key dispatch finished");
        if (__timers.length !== 1) throw new Error("escape did not defer");
        __timers.shift()();
        if (__sent.pop() !== '["escape"]') throw new Error("escape was not posted");
        listener({ key: "Escape", defaultPrevented: true });
        __timers.shift()();
        if (__sent.length !== 0) throw new Error("a prevented Escape was posted");
        listener({ key: "a", defaultPrevented: false });
        if (__timers.length !== 0) throw new Error("another key deferred an escape");
        return "ok";
        "#,
    );
    assert_eq!(ok, "ok");
}

#[test]
fn the_tab_listener_hands_off_at_the_page_edge() {
    let ok = run_bridge(
        r#"
        function item(disabled) {
          return {
            disabled: !!disabled,
            type: "text",
            getAttribute: function() { return null; }
          };
        }
        var items = [];
        document.querySelectorAll = function() { return items; };
        window.getComputedStyle = function() {
          return { visibility: "visible", display: "block" };
        };
        var tab = __listeners.keydown && __listeners.keydown[__listeners.keydown.length - 1];
        if (!tab) throw new Error("no keydown listener");
        function press(shift, prevented) {
          var event = {
            key: "Tab",
            shiftKey: shift,
            altKey: false,
            ctrlKey: false,
            metaKey: false,
            defaultPrevented: !!prevented,
            prevented: false,
            preventDefault: function() { this.prevented = true; }
          };
          tab(event);
          return event;
        }
        var event = press(false, false);
        if (!event.prevented || __sent.pop() !== '["tab","next"]')
          throw new Error("Tab did not leave a page with no controls");
        event = press(true, false);
        if (!event.prevented || __sent.pop() !== '["tab","prev"]')
          throw new Error("Shift+Tab did not leave a page with no controls");
        var one = item(false), two = item(false);
        items = [one, two];
        document.activeElement = one;
        event = press(false, false);
        if (event.prevented || __sent.length !== 0)
          throw new Error("Tab left the page before the last control");
        event = press(true, false);
        if (!event.prevented || __sent.pop() !== '["tab","prev"]')
          throw new Error("Shift+Tab did not leave the page at the first control");
        document.activeElement = two;
        event = press(false, false);
        if (!event.prevented || __sent.pop() !== '["tab","next"]')
          throw new Error("Tab did not leave the page at the last control");
        event = press(true, false);
        if (event.prevented || __sent.length !== 0)
          throw new Error("Shift+Tab left the page before the first control");
        document.activeElement = one;
        event = press(true, true);
        if (event.prevented || __sent.length !== 0)
          throw new Error("a prevented Tab was handed off");
        return "ok";
        "#,
    );
    assert_eq!(ok, "ok");
}

#[test]
fn a_page_message_decodes_escape() {
    assert!(matches!(
        decode_page_message(r#"["escape"]"#),
        Some(PageMessage::Escape)
    ));
    assert!(decode_page_message(r#"["escape",1]"#).is_none());
}

#[test]
fn a_page_message_decodes_tab_edges() {
    assert!(matches!(
        decode_page_message(r#"["tab","next"]"#),
        Some(PageMessage::TabNext)
    ));
    assert!(matches!(
        decode_page_message(r#"["tab","prev"]"#),
        Some(PageMessage::TabPrev)
    ));
    assert!(decode_page_message(r#"["tab","sideways"]"#).is_none());
    assert!(decode_page_message(r#"["tab",1]"#).is_none());
}

#[test]
fn a_page_message_decodes_post_and_request() {
    let Some(PageMessage::Post(post)) = decode_page_message(r#"["post",{"from":"page"}]"#) else {
        panic!("a post decodes");
    };
    assert_eq!(post, r#"{"from":"page"}"#);
    let Some(PageMessage::Request { id, message }) =
        decode_page_message(r#"["request","7",{"ask":true}]"#)
    else {
        panic!("a request decodes");
    };
    assert_eq!(id, "7");
    assert_eq!(message, r#"{"ask":true}"#);
    assert!(decode_page_message(r#"{"from":"page"}"#).is_none());
    assert!(decode_page_message(r#"["request","",{"ask":true}]"#).is_none());
    assert!(decode_page_message(r#"["request","7"]"#).is_none());
    assert!(decode_page_message(r#"["other",1]"#).is_none());
}

#[test]
fn a_page_reply_is_json_in_a_script() {
    let ok = page_reply("7", &Ok(serde_json::json!({"ok": true}))).unwrap();
    assert!(ok.starts_with("window.__kagan_reply(JSON.parse("));
    assert!(ok.contains("true,JSON.parse("));
    assert!(ok.contains(r#"{\"ok\":true}"#));
    let failed = page_reply("\");alert(1)//", &Err("failed\nline".into())).unwrap();
    assert!(failed.contains("false,JSON.parse("));
    assert!(failed.contains(r#"\");"#));
    assert!(!failed.contains('\n'));
    assert!(page_reply("7", &Ok(serde_json::Value::String("\u{2028}".into()))).is_some());
}

#[test]
fn the_bundled_marks_are_served() {
    let root = tempfile::tempdir().unwrap();
    for (name, bytes) in MARKS {
        let served = serve(
            root.path(),
            PLUGIN,
            "GET",
            &format!("kagan-plugin://{PLUGIN}/__kagan/marks/{name}"),
            &[],
            "",
        );
        assert_eq!(served.status, 200, "{name}");
        assert_eq!(served.mime, "image/svg+xml");
        assert_eq!(served.body, *bytes, "{name}");
        assert!(served.csp.contains("img-src 'self' data:"));
    }
    let missing = serve(
        root.path(),
        PLUGIN,
        "GET",
        &format!("kagan-plugin://{PLUGIN}/__kagan/marks/missing.svg"),
        &[],
        "",
    );
    assert_eq!(missing.status, 404);
    let traversal = serve(
        root.path(),
        PLUGIN,
        "GET",
        &format!("kagan-plugin://{PLUGIN}/__kagan/marks/../theme.css"),
        &[],
        "",
    );
    assert_eq!(traversal.status, 403);
}

#[test]
fn page_paths_round_trip_through_the_url() {
    let root = tempfile::tempdir().unwrap();
    let ui = root.path().join("ui");
    std::fs::create_dir(&ui).unwrap();
    std::fs::write(ui.join("my page.html"), b"<p>space</p>").unwrap();
    std::fs::write(ui.join("café.html"), b"<p>unicode</p>").unwrap();
    std::fs::write(ui.join("100%.html"), b"<p>percent</p>").unwrap();
    // Windows cannot create `?` in a name; `a_query_and_a_hash_stay_in_the_page_path` covers it.
    std::fs::write(ui.join("a#b.html"), b"<p>hash</p>").unwrap();

    for (file, body) in [
        ("ui/my page.html", b"<p>space</p>".as_slice()),
        ("ui/café.html", b"<p>unicode</p>"),
        ("ui/100%.html", b"<p>percent</p>"),
        ("ui/a#b.html", b"<p>hash</p>"),
    ] {
        let url = page_url(PLUGIN, file).unwrap();
        assert!(!url.contains(' '), "{url}");
        assert!(!url.contains('#'), "{url}");
        let served = serve(root.path(), PLUGIN, "GET", &url, &[], "");
        assert_eq!(served.status, 200, "{file} -> {url}");
        assert_eq!(served.body, body, "{file}");
    }

    let traversal = format!(
        "kagan-plugin://{PLUGIN}/{}",
        percent_encode_non_alphanumeric("../secret.html")
    );
    assert_eq!(
        serve(root.path(), PLUGIN, "GET", &traversal, &[], "").status,
        403
    );
    let encoded_dot = format!("kagan-plugin://{PLUGIN}/%2e%2e/secret.html");
    assert_eq!(
        serve(root.path(), PLUGIN, "GET", &encoded_dot, &[], "").status,
        403
    );
    assert_eq!(
        serve(
            root.path(),
            PLUGIN,
            "GET",
            &format!("kagan-plugin://{PLUGIN}/ui/%zz.html"),
            &[],
            ""
        )
        .status,
        403
    );
}

#[test]
fn a_query_and_a_hash_stay_in_the_page_path() {
    for (file, encoded) in [
        ("ui/a?b.html", "ui/a%3Fb.html"),
        ("ui/a#b.html", "ui/a%23b.html"),
    ] {
        let url = page_url(PLUGIN, file).unwrap();
        assert!(url.ends_with(encoded), "{url}");
    }
}

#[cfg(target_os = "macos")]
#[test]
fn a_store_id_is_only_durable_on_macos_14() {
    let id = [1u8; 16];
    assert_eq!(durable_store(Some(id), 13), None);
    assert_eq!(durable_store(Some(id), 14), Some(id));
    assert_eq!(durable_store(None, 14), None);
}

#[test]
fn every_theme_token_reaches_the_page() {
    let file = kg_domain::ThemeFile::parse(include_bytes!("../../../../docs/themes/night.json"))
        .expect("night parses");
    let css = stylesheet(
        &super::tokens(&file.light, &file.look, &Families::default()),
        "light",
    );
    for token in [
        "--bg",
        "--surface",
        "--raised",
        "--hover",
        "--ink",
        "--muted",
        "--line",
        "--accent",
        "--action",
        "--action-ink",
        "--focus",
        "--needs",
        "--failed",
        "--added",
        "--working",
        "--selection",
        "--input",
        "--space-xs",
        "--space-sm",
        "--space-md",
        "--space-lg",
        "--space-xl",
        "--space-xxl",
        "--radius-xs",
        "--radius-sm",
        "--radius-md",
        "--radius-lg",
        "--text-caption",
        "--text-small",
        "--text-body",
        "--text-title",
        "--text-mono",
        "--row",
        "--control",
        "--font-ui",
        "--font-mono",
    ] {
        assert!(
            css.contains(&format!("{token}:")),
            "{token} missing from {css}"
        );
    }
}

#[test]
fn the_example_panel_uses_the_theme() {
    let css = include_str!("../../../../examples/plugins/web-panel/ui/app.css");
    assert!(!css.contains("px"), "app.css keeps a px literal: {css}");
    assert!(
        css.contains("var(--"),
        "app.css uses no theme variable: {css}"
    );
    assert!(css.contains(".kagan-"), "app.css uses no base class: {css}");
}

#[test]
fn the_page_fonts_end_in_a_generic_family() {
    let file = kg_domain::ThemeFile::parse(include_bytes!("../../../../docs/themes/night.json"))
        .expect("night parses");
    let css = stylesheet(
        &super::tokens(&file.light, &file.look, &Families::default()),
        "light",
    );
    for (name, generic) in [("--font-ui", "sans-serif"), ("--font-mono", "monospace")] {
        let value = css
            .split(&format!("{name}:"))
            .nth(1)
            .and_then(|rest| rest.split(';').next())
            .expect("the token is emitted");
        assert!(
            value.ends_with(generic),
            "{name} is {value}, which does not end in {generic}"
        );
    }
}

fn rule<'a>(css: &'a str, selector: &str) -> &'a str {
    let start = css
        .find(selector)
        .unwrap_or_else(|| panic!("{selector} missing from {css}"));
    let rest = &css[start..];
    &rest[..rest.find('}').unwrap_or(rest.len())]
}

#[test]
fn a_long_button_label_stays_inside_the_button() {
    let css = stylesheet(&[], "light");
    let button = rule(&css, ".kagan-button{");
    for want in [
        "display:inline-block",
        "max-width:100%",
        "overflow:hidden",
        "text-overflow:ellipsis",
        "white-space:nowrap",
    ] {
        assert!(
            button.contains(want),
            ".kagan-button lacks {want}: {button}"
        );
    }
}

#[test]
fn a_long_chip_stays_inside_the_row() {
    let css = stylesheet(&[], "light");
    let chip = rule(&css, ".kagan-chip{");
    for want in [
        "min-width:0",
        "max-width:50%",
        "height:var(--control)",
        "overflow:hidden",
        "text-overflow:ellipsis",
    ] {
        assert!(chip.contains(want), ".kagan-chip lacks {want}: {chip}");
    }
}

#[test]
fn percent_encoding_round_trips_and_refuses_bad_input() {
    assert_eq!(
        percent_encode_non_alphanumeric("../a b?c/é"),
        "%2E%2E%2Fa%20b%3Fc%2F%C3%A9"
    );
    assert_eq!(percent_decode("%2e%2E%2fa%20b"), Some("../a b".into()));
    assert_eq!(percent_decode("plain"), Some("plain".into()));
    assert_eq!(percent_decode("%zz"), None);
    assert_eq!(percent_decode("%2"), None);
    assert_eq!(percent_decode("%ff"), None);
}
