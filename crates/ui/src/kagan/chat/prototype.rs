//! A `prototype` fence in a reply: a live page, inert, drawn where the fence sits.

use base64::Engine as _;
use gpui_kit::base::text::{MarkdownNode, MarkdownParseContext, markdown_ast};
use gpui_kit::component::ActiveTheme as _;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::{Sizable as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, App, ElementId, Entity, FocusHandle, InteractiveElement as _, IntoElement,
    ParentElement as _, Role, SharedString, Styled as _, Window, div, px,
};
use kg_domain::ThreadId;

use crate::kagan::controls::control;
use crate::theme::{SpaceStep, TypeScale as _, fixed, radius, space, type_mono};
use crate::ui_observe::UiObserveExt as _;
use crate::ui_registry::Facts;
use crate::web;

pub(super) const NAME: &str = "prototype";

const OVER_LIMIT: &str = "This prototype is over the 64 KB limit, so it stays as text.";

// The page is the person's ground: no background of its own, and no network to reach.
const PAGE_CSS: &str = "html,body{background:transparent}body{overflow:auto}";

// A reply's page runs no script; only the Preview tab, after the person's press, lets its own
// inline script run, and nothing else in the policy changes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Scripts {
    Inert,
    Run,
}

fn policy(scripts: Scripts) -> String {
    let scripts = match scripts {
        Scripts::Inert => "'none'",
        Scripts::Run => "'unsafe-inline'",
    };
    format!(
        "default-src 'none'; script-src {scripts}; style-src 'unsafe-inline'; img-src data:; \
         font-src data:; base-uri 'none'; form-action 'none'; frame-src 'none'; object-src 'none'"
    )
}

pub(super) fn claim(
    node: &markdown_ast::Node,
    parse: &MarkdownParseContext<'_>,
    thread: &ThreadId,
    message: u64,
) -> Option<MarkdownNode> {
    claim_node(node, parse.source(), parse.offset(), thread, message)
}

fn claim_node(
    node: &markdown_ast::Node,
    source: &str,
    base: usize,
    thread: &ThreadId,
    message: u64,
) -> Option<MarkdownNode> {
    let markdown_ast::Node::Code(code) = node else {
        return None;
    };
    if code.lang.as_deref() != Some(NAME)
        || code.meta.as_deref().is_some_and(|m| !m.trim().is_empty())
    {
        return None;
    }
    let position = node.position()?;
    let fence = source.get(position.start.offset..position.end.offset)?;
    if !closed(fence) {
        return None;
    }
    let bytes = code.value.len();
    let data = Fence {
        thread: thread.clone(),
        message,
        offset: base + position.start.offset,
        bytes,
        body: (bytes <= fixed::PROTOTYPE_BYTES).then(|| code.value.clone()),
    };
    Some(
        MarkdownNode::new(NAME, data)
            .text(code.value.clone())
            .markdown(fence)
            .accessibility_label("Prototype"),
    )
}

// A fence at the end of a streaming reply has no closing line yet, and mdast still calls it code.
fn closed(fence: &str) -> bool {
    let Some(marker) = fence.trim_start().chars().next() else {
        return false;
    };
    if !matches!(marker, '`' | '~') {
        return false;
    }
    fence
        .lines()
        .rev()
        .find(|line| !line.trim().is_empty())
        .is_some_and(|line| {
            let line = line.trim();
            line.len() >= 3 && line.chars().all(|c| c == marker)
        })
}

pub(super) struct Fence {
    thread: ThreadId,
    message: u64,
    offset: usize,
    bytes: usize,
    // `None` past the cap: the fence shows as text, and the node's own text is the page.
    body: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Key {
    Message {
        thread: ThreadId,
        message: u64,
        offset: usize,
    },
    Preview,
}

impl Fence {
    fn key(&self) -> Key {
        Key::Message {
            thread: self.thread.clone(),
            message: self.message,
            offset: self.offset,
        }
    }
}

struct Held {
    key: Key,
    body: String,
    theme: String,
    scripts: Scripts,
    view: Option<Entity<gpui_webview::WebView>>,
    note: Option<String>,
    source: bool,
    open: FocusHandle,
    reveal: FocusHandle,
    seen: u64,
}

#[derive(Default)]
pub(crate) struct Prototypes {
    pages: Vec<Held>,
    frame: u64,
    // The page tokens as of this frame, so a theme change rebuilds a frame and no draw formats it.
    theme: String,
}

impl gpui_kit::Global for Prototypes {}

struct Placed {
    view: Option<Entity<gpui_webview::WebView>>,
    note: Option<String>,
    source: bool,
    open: FocusHandle,
    reveal: FocusHandle,
}

impl Placed {
    fn of(held: &Held) -> Self {
        Self {
            view: held.view.clone(),
            note: held.note.clone(),
            source: held.source,
            open: held.open.clone(),
            reveal: held.reveal.clone(),
        }
    }
}

// Hides a frame whose row left the transcript; a page drawn again is shown by its next render.
pub(crate) fn sync(cx: &mut App) {
    let theme = web::theme_css(cx);
    let stale: Vec<_> = {
        let prototypes = cx.default_global::<Prototypes>();
        prototypes.theme = theme;
        prototypes.frame = prototypes.frame.wrapping_add(1);
        let drawn = prototypes.frame.wrapping_sub(1);
        prototypes
            .pages
            .iter_mut()
            .filter(|page| page.seen != drawn)
            .filter_map(|page| {
                page.seen = drawn;
                page.view.clone()
            })
            .collect()
    };
    for view in stale {
        hide(&view, cx);
    }
}

pub(super) fn draw(node: &MarkdownNode, window: &mut Window, cx: &mut App) -> AnyElement {
    let Some(fence) = node.data::<Fence>() else {
        return div().into_any_element();
    };
    let Some(body) = fence.body.as_deref() else {
        return over_limit(fence, node.as_text(), cx);
    };
    let placed = place(&fence.key(), body, Scripts::Inert, window, cx);
    frame(fence, &placed, cx)
}

pub(crate) fn panel(text: &str, scripts: Scripts, window: &mut Window, cx: &mut App) -> AnyElement {
    let placed = place(&Key::Preview, text, scripts, window, cx);
    let facts = Facts {
        role: Role::Document,
        value: Some(format!("{} bytes", text.len()).into()),
        ..Facts::button("Prototype")
    };
    div()
        .id(ElementId::Name("preview-prototype".into()))
        .ui_observe_as(facts)
        .relative()
        .size_full()
        .min_h_0()
        .when_some(placed.view, gpui_kit::ParentElement::child)
        .when_some(placed.note, |area, note| {
            area.child(sentence(
                ElementId::Name("preview-prototype-note".into()),
                note,
                cx,
            ))
        })
        .into_any_element()
}

fn document(theme: &str, page: &str, scripts: Scripts) -> String {
    let head = format!(
        concat!(
            "<meta http-equiv=\"Content-Security-Policy\" content=\"{csp}\">",
            "<meta charset=\"utf-8\">",
            "<meta name=\"viewport\" content=\"width=device-width, initial-scale=1\">",
            "<style>{theme}{css}</style>"
        ),
        csp = policy(scripts),
        theme = theme,
        css = PAGE_CSS,
    );
    let lower = page.to_ascii_lowercase();
    let Some(at) = head_insertion(&lower) else {
        return format!("<!DOCTYPE html><html><head>{head}</head><body>{page}</body></html>");
    };
    // An agent's full page keeps its own doctype, head and body: kagan's entries go just after
    // its doctype or first tag, where its own CSS follows them and still wins where it is more
    // specific, and text that only looks like a tag can never take them.
    let (before, after) = page.split_at(at);
    format!("{before}{head}{after}")
}

// Each engine names the document kagan gives the view differently: WebKit loads it at
// `about:blank`, and WebView2 at a `data:` URL holding that same HTML. Allow only those two,
// and refuse every later navigation, so a link or a form cannot take the frame elsewhere.
fn is_own_load(target: &str, document: &str) -> bool {
    target == "about:blank" || target == data_url(document)
}

fn data_url(document: &str) -> String {
    format!(
        "data:text/html;charset=utf-8;base64,{}",
        base64::engine::general_purpose::STANDARD.encode(document)
    )
}

// Where kagan's head entries go: past a page's own comments, doctype or `<html>` tag, which
// the parser reads as the head's first. `None` when the fence is a fragment.
fn head_insertion(lower: &str) -> Option<usize> {
    let mut at = 0;
    loop {
        let rest = &lower[at..];
        let trimmed = rest.trim_start();
        at += rest.len() - trimmed.len();
        let rest = &lower[at..];
        if let Some(comment) = rest.strip_prefix("<!--") {
            at += 4 + comment.find("-->")? + 3;
        } else {
            let end = tag_end(rest, "<!doctype").or_else(|| tag_end(rest, "<html"))?;
            return Some(at + end);
        }
    }
}

// The tag's length including its `>`, when `rest` opens with it and a tag boundary follows.
fn tag_end(rest: &str, open: &str) -> Option<usize> {
    let after = rest.strip_prefix(open)?;
    let boundary = after.chars().next()?;
    if !(matches!(boundary, '>' | '/') || boundary.is_ascii_whitespace()) {
        return None;
    }
    let mut quote = None;
    for (at, c) in after.char_indices() {
        if let Some(q) = quote {
            quote = (c != q).then_some(q);
        } else if matches!(c, '"' | '\'') {
            quote = Some(c);
        } else if c == '>' {
            return Some(open.len() + at + 1);
        }
    }
    None
}

fn frame(fence: &Fence, placed: &Placed, cx: &mut App) -> AnyElement {
    let mut block = v_flex()
        .id(element_id(&fence.key(), ""))
        .ui_observe_as(Facts {
            role: Role::Document,
            value: Some(format!("{} bytes", fence.bytes).into()),
            ..Facts::button("Prototype")
        })
        .w_full()
        .gap(px(space(SpaceStep::Xs, cx)))
        .child(
            v_flex()
                .rounded(px(radius(cx)))
                .border_1()
                .border_color(cx.theme().border)
                .overflow_hidden()
                .child(toolbar(fence, placed, cx))
                .child(page_area(fence, placed, cx)),
        );
    if placed.source {
        let text = fence.body.as_deref().unwrap_or_default();
        block = block.child(source_block(element_id(&fence.key(), "text"), text, cx));
    }
    block.into_any_element()
}

fn toolbar(fence: &Fence, placed: &Placed, cx: &App) -> AnyElement {
    let tall = px(crate::theme::control_height(cx));
    let open = fence.body.clone().unwrap_or_default();
    h_flex()
        .flex_none()
        .justify_end()
        .items_center()
        .gap(px(space(SpaceStep::Xs, cx)))
        .h(tall)
        .px(px(space(SpaceStep::Xs, cx)))
        .bg(cx.theme().background)
        .border_b_1()
        .border_color(cx.theme().border)
        .child(control(
            element_id(&fence.key(), "open"),
            Facts {
                focus: Some(placed.open.clone()),
                ..Facts::button("Open in Preview")
            },
            Button::new(SharedString::from(format!(
                "{}-button",
                element_name(&fence.key(), "open")
            )))
            .small()
            .ghost()
            .track_focus(&placed.open)
            .label("Open in Preview")
            .on_click(move |_, window, cx| open_in_preview(open.clone(), window, cx)),
        ))
        .child(control(
            element_id(&fence.key(), "reveal"),
            Facts {
                focus: Some(placed.reveal.clone()),
                ..Facts::button(if placed.source {
                    "Hide source"
                } else {
                    "Show source"
                })
            },
            Button::new(SharedString::from(format!(
                "{}-button",
                element_name(&fence.key(), "reveal")
            )))
            .small()
            .ghost()
            .track_focus(&placed.reveal)
            .label(if placed.source {
                "Hide source"
            } else {
                "Show source"
            })
            .on_click({
                let key = fence.key();
                move |_, _, cx| toggle_source(&key, cx)
            }),
        ))
        .into_any_element()
}

fn page_area(fence: &Fence, placed: &Placed, cx: &App) -> AnyElement {
    div()
        .id(element_id(&fence.key(), "page"))
        .ui_container()
        .relative()
        .w_full()
        .h(px(fixed::PROTOTYPE_HEIGHT))
        .bg(cx.theme().background)
        .when_some(placed.view.clone(), gpui_kit::ParentElement::child)
        .when_some(placed.note.clone(), |area, note| {
            area.child(sentence(element_id(&fence.key(), "note"), note, cx))
        })
        .into_any_element()
}

fn over_limit(fence: &Fence, text: &str, cx: &App) -> AnyElement {
    v_flex()
        .id(element_id(&fence.key(), ""))
        .ui_observe_as(Facts {
            role: Role::Document,
            value: Some(format!("{} bytes", fence.bytes).into()),
            ..Facts::button("Prototype")
        })
        .w_full()
        .gap(px(space(SpaceStep::Xs, cx)))
        .child(
            div()
                .id(element_id(&fence.key(), "note"))
                .ui_container()
                .type_caption(cx)
                .text_color(cx.theme().muted_foreground)
                .child(OVER_LIMIT),
        )
        .child(source_block(element_id(&fence.key(), "text"), text, cx))
        .into_any_element()
}

fn source_block(id: ElementId, text: &str, cx: &App) -> AnyElement {
    div()
        .id(id)
        .ui_observe_as(Facts {
            role: Role::Label,
            ..Facts::button("Prototype source")
        })
        .w_full()
        .min_w_0()
        .p(px(space(SpaceStep::Sm, cx)))
        .rounded(px(radius(cx)))
        .border_1()
        .border_color(cx.theme().border)
        .bg(cx.theme().secondary)
        .font_family(cx.theme().mono_font_family.clone())
        .text_size(px(type_mono(cx)))
        .child(text.to_owned())
        .into_any_element()
}

fn sentence(id: ElementId, text: String, cx: &App) -> AnyElement {
    div()
        .id(id)
        .ui_container()
        .absolute()
        .inset_0()
        .flex()
        .items_center()
        .justify_center()
        .p(px(space(SpaceStep::Md, cx)))
        .type_caption(cx)
        .text_color(cx.theme().muted_foreground)
        .child(text)
        .into_any_element()
}

fn element_name(key: &Key, part: &str) -> String {
    let base = match key {
        Key::Message {
            thread,
            message,
            offset,
        } => format!("chat-prototype-{}-{message}-{offset}", thread.0),
        Key::Preview => "preview-prototype".to_owned(),
    };
    if part.is_empty() {
        base
    } else {
        format!("{base}-{part}")
    }
}

fn element_id(key: &Key, part: &str) -> ElementId {
    ElementId::Name(element_name(key, part).into())
}

fn open_in_preview(text: String, window: &mut Window, cx: &mut App) {
    let Some((_, kagan)) = crate::kagan::window::front(cx) else {
        return;
    };
    kagan.update(cx, |kagan, cx| kagan.show_prototype(text, window, cx));
}

fn toggle_source(key: &Key, cx: &mut App) {
    let Some(page) = cx
        .default_global::<Prototypes>()
        .pages
        .iter_mut()
        .find(|page| page.key == *key)
    else {
        return;
    };
    page.source = !page.source;
    cx.refresh_windows();
}

fn place(key: &Key, body: &str, scripts: Scripts, window: &mut Window, cx: &mut App) -> Placed {
    if cx.default_global::<Prototypes>().theme.is_empty() {
        let theme = web::theme_css(cx);
        cx.default_global::<Prototypes>().theme = theme;
    }
    let stamp = cx.default_global::<Prototypes>().frame;
    let found = cx
        .default_global::<Prototypes>()
        .pages
        .iter()
        .position(|page| page.key == *key);
    let Some(index) = found else {
        let theme = cx.default_global::<Prototypes>().theme.clone();
        let (view, note) = build(&document(&theme, body, scripts), window, cx);
        let placed = Placed {
            view: view.clone(),
            note: note.clone(),
            source: false,
            open: cx.focus_handle(),
            reveal: cx.focus_handle(),
        };
        let dropped = {
            let prototypes = cx.default_global::<Prototypes>();
            let dropped = (prototypes.pages.len() >= fixed::PROTOTYPE_WARM)
                .then(|| prototypes.pages.remove(prototypes.oldest()));
            prototypes.pages.push(Held {
                key: key.clone(),
                body: body.to_owned(),
                theme,
                scripts,
                view,
                note,
                source: false,
                open: placed.open.clone(),
                reveal: placed.reveal.clone(),
                seen: stamp,
            });
            dropped
        };
        if let Some(view) = dropped.and_then(|page| page.view) {
            hide(&view, cx);
        }
        return placed;
    };
    let (rebuild, current) = {
        let prototypes = &mut *cx.default_global::<Prototypes>();
        let theme_changed = prototypes.pages[index].theme != prototypes.theme;
        let page = &mut prototypes.pages[index];
        page.seen = stamp;
        let rebuild = theme_changed || page.body != body || page.scripts != scripts;
        (rebuild, Placed::of(page))
    };
    if !rebuild {
        if let Some(view) = &current.view {
            show(view, cx);
        }
        return current;
    }
    if let Some(view) = &current.view {
        hide(view, cx);
    }
    let theme = cx.default_global::<Prototypes>().theme.clone();
    let (view, note) = build(&document(&theme, body, scripts), window, cx);
    let placed = {
        let page = &mut cx.default_global::<Prototypes>().pages[index];
        body.clone_into(&mut page.body);
        page.theme = theme;
        page.scripts = scripts;
        page.view = view;
        page.note = note;
        Placed::of(page)
    };
    if let Some(view) = &placed.view {
        show(view, cx);
    }
    placed
}

impl Prototypes {
    fn oldest(&self) -> usize {
        self.pages
            .iter()
            .enumerate()
            .min_by_key(|(_, page)| page.seen)
            .map_or(0, |(index, _)| index)
    }
}

#[cfg(test)]
impl Prototypes {
    pub(crate) fn frames(&self) -> Vec<Key> {
        self.pages.iter().map(|page| page.key.clone()).collect()
    }

    pub(crate) fn scripts(&self, key: &Key) -> Option<Scripts> {
        self.pages
            .iter()
            .find(|page| page.key == *key)
            .map(|page| page.scripts)
    }
}

fn show(view: &Entity<gpui_webview::WebView>, cx: &mut App) {
    if !view.read(cx).visible() {
        view.update(cx, |view, _| view.show());
    }
}

fn hide(view: &Entity<gpui_webview::WebView>, cx: &mut App) {
    if view.read(cx).visible() {
        view.update(cx, |view, _| view.hide());
    }
}

// Tests record the frame's state and build no native page, as the Browser tab does.
#[cfg(test)]
fn build(
    _: &str,
    _: &mut Window,
    _: &mut App,
) -> (Option<Entity<gpui_webview::WebView>>, Option<String>) {
    (None, None)
}

#[cfg(not(test))]
fn build(
    document: &str,
    window: &mut Window,
    cx: &mut App,
) -> (Option<Entity<gpui_webview::WebView>>, Option<String>) {
    let html = document.to_owned();
    let own = html.clone();
    match crate::web_page::open_view(window, cx, move |builder| {
        builder
            .with_transparent(true)
            .with_html(html)
            .with_navigation_handler(move |target| is_own_load(&target, &own))
            .with_file_dialog(false)
            .with_drag_drop_handler(|_| true)
    }) {
        Ok(view) => (Some(view), None),
        Err(error) => (None, Some(crate::web_page::failure(&error))),
    }
}

#[cfg(test)]
mod tests;
