use gpui_kit::base::text::markdown_ast;
use kg_domain::ThreadId;

use super::*;

fn parsed(source: &str) -> markdown_ast::Node {
    markdown::to_mdast(source, &markdown::ParseOptions::gfm()).expect("a document")
}

fn first_code(root: &markdown_ast::Node) -> &markdown_ast::Node {
    let markdown_ast::Node::Root(root) = root else {
        panic!("a root");
    };
    root.children
        .iter()
        .find(|node| matches!(node, markdown_ast::Node::Code(_)))
        .expect("a fenced block")
}

fn thread() -> ThreadId {
    ThreadId("thr_test".into())
}

#[test]
fn a_prototype_fence_becomes_one_frame() {
    let page = "<p>hi</p>";
    let source = format!("before\n\n```prototype\n{page}\n```\n\nafter");
    let root = parsed(&source);
    let node = claim_node(first_code(&root), &source, 0, &thread(), 7).expect("one prototype");
    let fence = node.data::<Fence>().expect("a fence");
    assert_eq!(node.name(), NAME);
    assert_eq!(node.as_text(), page);
    assert_eq!(fence.body.as_deref(), Some(page));
    assert_eq!(fence.bytes, page.len());
    assert_eq!(fence.message, 7);
    assert_eq!(
        fence.offset,
        source.find("```prototype").expect("the fence")
    );

    let other = "```rust\nlet x = 1;\n```";
    let root = parsed(other);
    assert!(claim_node(first_code(&root), other, 0, &thread(), 7).is_none());

    let unclosed = "```prototype\n<p>hi</p>";
    let root = parsed(unclosed);
    assert!(
        claim_node(first_code(&root), unclosed, 0, &thread(), 7).is_none(),
        "a fence still streaming is a code block"
    );

    let empty = "```prototype\n```";
    let root = parsed(empty);
    let node = claim_node(first_code(&root), empty, 0, &thread(), 7).expect("an empty page");
    let fence = node.data::<Fence>().expect("a fence");
    assert_eq!(fence.body.as_deref(), Some(""));
    assert_eq!(fence.bytes, 0);
}

#[test]
fn two_prototypes_in_one_message_get_their_own_frames() {
    let source = "```prototype\n<p>x</p>\n```\n\n```prototype\n<p>x</p>\n```";
    let root = parsed(source);
    let markdown_ast::Node::Root(root) = root else {
        panic!("a root");
    };
    let mut keys = Vec::new();
    for node in &root.children {
        if let Some(node) = claim_node(node, source, 0, &thread(), 7) {
            keys.push(node.data::<Fence>().expect("a fence").key());
        }
    }
    assert_eq!(keys.len(), 2);
    assert_ne!(keys[0], keys[1], "the same page twice is two frames");
}

#[test]
fn the_document_stops_scripts_and_network_before_the_page_runs() {
    let page = concat!(
        "<head><meta http-equiv=\"Content-Security-Policy\" ",
        "content=\"script-src 'unsafe-inline'\"><p>x</p></head>"
    );
    let html = document(":root{--bg:#fff}", page, Scripts::Inert);
    let head = html.find("<head>").expect("a head") + "<head>".len();
    assert!(
        html[head..].starts_with("<meta http-equiv=\"Content-Security-Policy\""),
        "the policy is the head's first child: {html}"
    );
    assert!(html.contains("default-src 'none'"));
    assert!(html.contains("script-src 'none'"));
    assert!(html.contains("--bg:#fff"));
    assert!(
        html.find(&policy(Scripts::Inert)).expect("the policy")
            < html.find(page).expect("the page"),
        "a page cannot put its own head before the policy"
    );
    assert!(!html.contains("<base"));
}

#[test]
fn a_reply_page_never_runs_a_script_and_the_preview_press_does() {
    let page = "<p>x</p>";
    let inert = document(":root{--bg:#fff}", page, Scripts::Inert);
    assert!(inert.contains("script-src 'none'"), "{inert}");
    let running = document(":root{--bg:#fff}", page, Scripts::Run);
    assert!(
        running.contains("script-src 'unsafe-inline'"),
        "the page's own inline script is allowed: {running}"
    );
    assert!(
        running.contains("default-src 'none'"),
        "nothing else is allowed to load: {running}"
    );
    for kept in [
        "style-src 'unsafe-inline'",
        "img-src data:",
        "font-src data:",
        "base-uri 'none'",
        "form-action 'none'",
        "frame-src 'none'",
        "object-src 'none'",
    ] {
        assert!(running.contains(kept), "{kept} left the policy: {running}");
    }
}

#[test]
fn a_full_document_keeps_its_doctype() {
    let page = concat!(
        "<!doctype html><html lang=\"en\"><head>",
        "<title>Mock</title>",
        "<style>body{display:grid;background:#101418}</style></head>",
        "<body><main><h1>Hello</h1></main></body></html>"
    );
    let html = document(":root{--bg:#fff}", page, Scripts::Inert);
    assert!(
        html.starts_with("<!doctype html><meta http-equiv="),
        "kagan's entries go just after the doctype: {html}"
    );
    assert!(html.contains("<title>Mock</title>"), "{html}");
    assert!(
        html.find(&policy(Scripts::Inert)).expect("the policy")
            < html.find("<style>body").expect("its own style"),
        "the policy and theme come before the page's own style: {html}"
    );
    assert!(
        html.contains("style-src 'unsafe-inline'"),
        "inline CSS is allowed"
    );
    assert!(html.contains("<main><h1>Hello</h1></main>"), "{html}");
}

#[test]
fn a_leading_comment_is_wrapped_so_it_cannot_swallow_the_policy() {
    let page = concat!(
        "<!-- written by an agent -->\n<!doctype html><html><head>",
        "<style>body{color:#eee}</style></head><body><p>x</p></body></html>"
    );
    let html = document(":root{--bg:#fff}", page, Scripts::Inert);
    assert!(
        html.starts_with("<!DOCTYPE html><html><head><meta http-equiv="),
        "a comment keeps the fence a fragment: {html}"
    );
    assert!(
        html.find(&policy(Scripts::Inert)).expect("the policy")
            < html.find("<!--").expect("the comment"),
        "the policy precedes author markup: {html}"
    );
}

#[test]
fn a_comment_never_swallows_kagans_head_entries() {
    for page in [
        concat!(
            "<!-- page shell: the <head> holds the styles -->\n",
            "<!doctype html><html lang=\"en\"><head><title>t</title>",
            "<style>body{background:#101418}</style></head>",
            "<body><p>x</p></body></html>"
        ),
        concat!(
            "<!doctype html><html><!-- the <head> holds the styles --><head>",
            "<title>t</title><style>body{color:#eee}</style>",
            "</head><body><p>x</p></body></html>"
        ),
    ] {
        let html = document(":root{--bg:#fff}", page, Scripts::Inert);
        let policy_at = html.find(&policy(Scripts::Inert)).expect("the policy");
        let comment =
            html.find("<!--").expect("the comment")..html.find("-->").expect("its end") + 3;
        assert!(
            !comment.contains(&policy_at),
            "a comment swallowed kagan's head entries: {html}"
        );
        assert!(
            policy_at < html.find("<style>body").expect("the page's own style"),
            "the policy comes before the page's own style: {html}"
        );
    }
}

#[test]
fn an_html_tag_without_a_doctype_is_wrapped() {
    let page = concat!(
        "<html data-note=\"a > b\"><head><title>t</title></head>",
        "<body><p>x</p></body></html>"
    );
    let html = document(":root{--bg:#fff}", page, Scripts::Inert);
    assert!(
        html.starts_with("<!DOCTYPE html><html><head><meta http-equiv="),
        "only a leading doctype keeps its page: {html}"
    );
    assert!(
        html.find(&policy(Scripts::Inert)).expect("the policy")
            < html.find("<html data-note").expect("the page"),
        "the policy precedes author markup: {html}"
    );
}

#[test]
fn a_fragment_that_quotes_html_is_wrapped() {
    let page = "<p>Use <html> tags</p>";
    let html = document(":root{--bg:#fff}", page, Scripts::Inert);
    assert!(
        html.starts_with("<!DOCTYPE html><html><head><meta http-equiv="),
        "a fragment is not taken for a document: {html}"
    );
    assert!(html.contains("</head><body><p>Use <html> tags</p></body></html>"));
}

#[test]
fn a_fragment_is_wrapped_in_a_document_kagan_builds() {
    let html = document(":root{--bg:#fff}", "<p>hi</p>", Scripts::Inert);
    assert!(html.starts_with("<!DOCTYPE html><html><head><meta http-equiv="));
    assert!(html.contains("</head><body><p>hi</p></body></html>"));
}

#[test]
fn abrupt_comment_closes_never_precede_the_policy() {
    for page in [
        "<!--><script>alert(1)</script>",
        "<!---><script>alert(1)</script>",
        "<!--><!doctype html><script>alert(1)</script>",
        "--!><script>alert(1)</script>",
        "<!doctype \"a>b\"><script>alert(1)</script>",
        "<!--><script>alert(1)</script><!-- foo --><!doctype html><html><head><title>t</title></head><body><p>x</p></body></html>",
        "<!---><script>alert(1)</script><!-- foo --><p>x</p>",
    ] {
        let html = document(":root{--bg:#fff}", page, Scripts::Inert);
        let policy_at = html.find(&policy(Scripts::Inert)).expect("the policy");
        let script = html.find("<script").expect("author markup");
        assert!(
            policy_at < script,
            "the policy precedes author markup for {page:?}: {html}"
        );
        assert!(
            html.starts_with("<!DOCTYPE html><html><head><meta http-equiv=")
                || html.starts_with("<!doctype"),
            "abrupt closes stay inside the wrapped body: {html}"
        );
    }
}

#[test]
fn only_ascii_whitespace_is_skipped_before_the_doctype() {
    for page in [
        "\u{a0}<!doctype html><script>alert(1)</script>",
        "\x0b<!doctype html><script>alert(1)</script>",
        "\u{3000}<!doctype html><script>alert(1)</script>",
        "\u{feff}<!doctype html><script>alert(1)</script>",
    ] {
        let html = document(":root{--bg:#fff}", page, Scripts::Inert);
        assert!(
            html.starts_with("<!DOCTYPE html><html><head><meta http-equiv="),
            "non-ASCII whitespace keeps the fence a fragment for {page:?}: {html}"
        );
        let policy_at = html.find(&policy(Scripts::Inert)).expect("the policy");
        let script = html.find("<script").expect("author markup");
        assert!(
            policy_at < script,
            "the policy precedes author markup for {page:?}: {html}"
        );
    }
    let page = "<!DoCtYpE html><script>alert(1)</script>";
    let html = document(":root{--bg:#fff}", page, Scripts::Inert);
    assert!(
        html.starts_with("<!DoCtYpE html><meta http-equiv="),
        "a mixed-case doctype keeps its page: {html}"
    );
    let policy_at = html.find(&policy(Scripts::Inert)).expect("the policy");
    assert!(
        policy_at < html.find("<script").expect("author markup"),
        "the policy precedes author markup: {html}"
    );
}

#[test]
fn the_page_loads_its_own_document_and_refuses_every_later_navigation() {
    let page = "<p>x</p>";
    assert!(is_own_load("about:blank", page), "WebKit's own load");
    assert!(
        is_own_load(&data_url(page), page),
        "WebView2 names its own load as a data: URL of the same page"
    );
    for target in [
        "https://example.com/".to_owned(),
        "file:///etc/passwd".to_owned(),
        "javascript:alert(1)".to_owned(),
        "kagan-plugin://dev/page.html".to_owned(),
        data_url("<p>another page</p>"),
    ] {
        assert!(!is_own_load(&target, page), "{target} was allowed");
    }
}

#[test]
fn a_page_over_the_cap_stays_a_code_block() {
    let page = "x".repeat(fixed::PROTOTYPE_BYTES + 1);
    let source = format!("```prototype\n{page}\n```");
    let root = parsed(&source);
    let node = claim_node(first_code(&root), &source, 0, &thread(), 7).expect("one prototype");
    let fence = node.data::<Fence>().expect("a fence");
    assert_eq!(fence.bytes, fixed::PROTOTYPE_BYTES + 1);
    assert!(fence.body.is_none());
    assert_eq!(node.as_text(), page, "the page stays as its own text");
    assert_eq!(
        OVER_LIMIT,
        "This prototype is over the 64 KB limit, so it stays as text."
    );
}

#[test]
fn a_frame_that_cannot_open_shows_plain_words() {
    let (view, note) = built(Err("the window is gone".into()));
    assert!(view.is_none());
    let note = note.expect("a note");
    assert!(note.contains("could not open"), "{note}");
    assert!(!note.contains("the window is gone"), "{note}");
}
