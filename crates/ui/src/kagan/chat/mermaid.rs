use std::borrow::Cow;
use std::collections::hash_map::DefaultHasher;
use std::collections::{HashMap, HashSet, VecDeque};
use std::hash::{Hash, Hasher};
use std::sync::Arc;

use gpui::{
    AnyElement, App, ClipboardItem, ElementId, Image, ImageFormat, ImageSource,
    InteractiveElement as _, IntoElement, ObjectFit, ParentElement as _, Role, SharedString,
    Styled as _, StyledImage as _, div, img, px,
};
use kg_domain::{Palette, ThreadId};
use kg_kit::{
    base::text::{MarkdownNode, MarkdownParseContext, markdown_ast},
    component::{ActiveTheme as _, h_flex, v_flex},
};

use crate::{
    design::Button,
    theme::{SpaceStep, TypeScale as _, fixed, radius, space},
    ui_observe::UiObserveExt as _,
    ui_registry::{Facts, Observed},
};

pub(super) const NAME: &str = "mermaid";
const OVER_LIMIT: &str = "This Mermaid diagram is over the 64 KB limit, so it stays as text.";
const FAILED: &str = "Could not render Mermaid diagram";

pub(super) fn claim(
    node: &markdown_ast::Node,
    parse: &MarkdownParseContext<'_>,
    thread: &ThreadId,
    message: u64,
) -> Option<MarkdownNode> {
    Fence::claim(node, parse.source(), parse.offset(), thread, message)
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct Fence {
    thread: ThreadId,
    message: u64,
    offset: usize,
    bytes: usize,
    body: Option<String>,
}

impl Fence {
    fn claim(
        node: &markdown_ast::Node,
        source: &str,
        base: usize,
        thread: &ThreadId,
        message: u64,
    ) -> Option<MarkdownNode> {
        super::fence::claim(
            NAME,
            "Mermaid diagram",
            node,
            source,
            base,
            |lang| lang.eq_ignore_ascii_case(NAME),
            |offset, bytes, body| Fence {
                thread: thread.clone(),
                message,
                offset,
                bytes,
                body,
            },
        )
    }

    fn key(&self) -> Key {
        Key {
            thread: self.thread.clone(),
            message: self.message,
            offset: self.offset,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
struct Key {
    thread: ThreadId,
    message: u64,
    offset: usize,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
struct DiagramKey {
    source: u64,
    theme: u64,
}

impl DiagramKey {
    fn of(source: &str, dark: bool, palette: &Palette, font_family: &str) -> Self {
        let mut source_hasher = DefaultHasher::new();
        source.hash(&mut source_hasher);
        let mut theme_hasher = DefaultHasher::new();
        dark.hash(&mut theme_hasher);
        for color in [
            palette.bg,
            palette.ink,
            palette.muted,
            palette.surface,
            palette.line,
            palette.raised,
        ] {
            color.rgb().hash(&mut theme_hasher);
        }
        font_family.hash(&mut theme_hasher);
        Self {
            source: source_hasher.finish(),
            theme: theme_hasher.finish(),
        }
    }
}

#[derive(Clone, Debug)]
struct Rendered {
    image: Arc<Image>,
    width: f32,
    height: f32,
}

#[derive(Debug, Default)]
pub(crate) struct MermaidCache {
    entries: HashMap<DiagramKey, Result<Rendered, String>>,
    order: VecDeque<DiagramKey>,
    open: HashSet<Key>,
}

impl gpui::Global for MermaidCache {}

impl MermaidCache {
    fn get(&self, key: DiagramKey) -> Option<Result<Rendered, String>> {
        self.entries.get(&key).cloned()
    }

    #[cfg(test)]
    fn lookup(
        &mut self,
        key: DiagramKey,
        render: impl FnOnce() -> Result<Rendered, String>,
    ) -> Result<Rendered, String> {
        if let Some(hit) = self.get(key) {
            return hit;
        }
        let result = render();
        self.insert(key, result.clone());
        result
    }

    fn insert(&mut self, key: DiagramKey, value: Result<Rendered, String>) {
        if self.entries.insert(key, value).is_some() {
            self.order.retain(|queued| *queued != key);
        }
        self.order.push_back(key);
        while self.order.len() > fixed::MERMAID_CACHE {
            if let Some(oldest) = self.order.pop_front() {
                self.entries.remove(&oldest);
            }
        }
    }
}

fn cow_hex(hex: String) -> Cow<'static, str> {
    Cow::Owned(hex)
}

fn theme(dark: bool, cx: &App) -> mermaid_svg::Theme {
    let palette = crate::theme::ThemeState::global(cx)
        .read(cx)
        .palette
        .clone();
    let mut theme = if dark {
        mermaid_svg::Theme::dark()
    } else {
        mermaid_svg::Theme::default_theme()
    };
    theme.bg = cow_hex(palette.bg.hex());
    theme.fg = cow_hex(palette.ink.hex());
    theme.fg_muted = cow_hex(palette.muted.hex());
    theme.actor_fill = cow_hex(palette.surface.hex());
    theme.actor_stroke = cow_hex(palette.line.hex());
    theme.lifeline = cow_hex(palette.line.hex());
    theme.arrow_stroke = cow_hex(palette.muted.hex());
    theme.note_fill = cow_hex(palette.surface.hex());
    theme.note_stroke = cow_hex(palette.line.hex());
    theme.activation_fill = cow_hex(palette.surface.hex());
    theme.activation_stroke = cow_hex(palette.line.hex());
    theme.frame_label_fill = cow_hex(palette.raised.hex());
    theme.flow_node_fill = cow_hex(palette.surface.hex());
    theme.flow_node_stroke = cow_hex(palette.line.hex());
    theme.flow_edge_stroke = cow_hex(palette.muted.hex());
    theme.flow_label_bg = cow_hex(palette.bg.hex());
    theme.flow_cluster_fill = cow_hex(palette.surface.hex());
    theme.flow_cluster_stroke = cow_hex(palette.line.hex());
    theme.with_font(cx.theme().font_family.to_string())
}

fn render_with_theme(source: &str, theme: &mermaid_svg::Theme) -> Result<Rendered, String> {
    let svg = mermaid_svg::render_with(source, theme).map_err(|error| error.to_string())?;
    let (width, height) = svg_size(&svg).unwrap_or((fixed::MERMAID_WIDTH, fixed::MERMAID_HEIGHT));
    let image = Arc::new(Image::from_bytes(ImageFormat::Svg, svg.into_bytes()));
    Ok(Rendered {
        image,
        width,
        height,
    })
}

fn svg_size(svg: &str) -> Option<(f32, f32)> {
    let tag = svg.split('>').next()?;
    if let Some(view_box) = attribute(tag, "viewBox") {
        let mut parts = view_box.split_whitespace();
        parts.next()?;
        parts.next()?;
        let width = parts.next()?.parse::<f32>().ok()?;
        let height = parts.next()?.parse::<f32>().ok()?;
        if width.is_finite() && height.is_finite() && width > 0. && height > 0. {
            return Some((width, height));
        }
    }
    let width = dimension(attribute(tag, "width")?)?;
    let height = dimension(attribute(tag, "height")?)?;
    Some((width, height))
}

fn dimension(value: &str) -> Option<f32> {
    let value = value.trim();
    let number = value
        .strip_suffix("px")
        .unwrap_or(value)
        .parse::<f32>()
        .ok()?;
    (number.is_finite() && number > 0.).then_some(number)
}

fn attribute<'a>(tag: &'a str, name: &str) -> Option<&'a str> {
    let mut rest = tag;
    while let Some(at) = rest.find(name) {
        let after = &rest[at + name.len()..];
        let before = rest[..at].chars().next_back();
        if before.is_none_or(char::is_whitespace)
            && let Some(value) = after.strip_prefix("=\"")
        {
            return value.split('"').next();
        }
        rest = after;
    }
    None
}

pub(super) fn draw(node: &MarkdownNode, column: f32, cx: &mut App) -> AnyElement {
    let Some(fence) = node.data::<Fence>() else {
        return div().into_any_element();
    };
    let Some(source) = fence.body.as_deref() else {
        return notice(fence, node.as_text(), OVER_LIMIT, cx);
    };
    let key = fence.key();
    let open = cx.default_global::<MermaidCache>().open.contains(&key);
    let dark = cx.theme().mode.is_dark();
    let diagram_key = {
        let state = crate::theme::ThemeState::global(cx);
        let state = state.read(cx);
        DiagramKey::of(
            source,
            dark,
            &state.palette,
            cx.theme().font_family.as_ref(),
        )
    };
    let result = if let Some(result) = cx.default_global::<MermaidCache>().get(diagram_key) {
        result
    } else {
        let palette_theme = theme(dark, cx);
        let result = render_with_theme(source, &palette_theme);
        cx.default_global::<MermaidCache>()
            .insert(diagram_key, result.clone());
        result
    };
    match result {
        Ok(rendered) => card(fence, source, &rendered, open, column, cx),
        Err(_) => notice(fence, source, FAILED, cx),
    }
}

fn block(fence: &Fence, cx: &App) -> Observed<gpui::Stateful<gpui::Div>> {
    v_flex()
        .id(element_id(&fence.key(), ""))
        .ui_observe_as(Facts {
            role: Role::Image,
            value: Some(format!("{} bytes", fence.bytes).into()),
            ..Facts::button("Mermaid diagram")
        })
        .w_full()
        .gap(px(space(SpaceStep::Xs, cx)))
}

fn card(
    fence: &Fence,
    source: &str,
    rendered: &Rendered,
    open: bool,
    column: f32,
    cx: &App,
) -> AnyElement {
    let mut block = block(fence, cx).child(
        v_flex()
            .rounded(px(radius(cx)))
            .border_1()
            .border_color(cx.theme().border)
            .bg(cx.theme().background)
            .overflow_hidden()
            .child(toolbar(fence, source, open, cx))
            .child(viewport(fence, rendered, column, cx)),
    );
    if open {
        block = block.child(super::fence::source_block(
            element_id(&fence.key(), "text"),
            "Mermaid source",
            source,
            cx,
        ));
    }
    block.into_any_element()
}

fn toolbar(fence: &Fence, source: &str, open: bool, cx: &App) -> AnyElement {
    let tall = px(crate::theme::control_height(cx));
    let copy = source.to_owned();
    let toggle = fence.key();
    h_flex()
        .flex_none()
        .items_center()
        .justify_between()
        .gap(px(space(SpaceStep::Xs, cx)))
        .h(tall)
        .px(px(space(SpaceStep::Xs, cx)))
        .bg(cx.theme().background)
        .border_b_1()
        .border_color(cx.theme().border)
        .child(
            div()
                .type_caption(cx)
                .text_color(cx.theme().muted_foreground)
                .child("Mermaid"),
        )
        .child(
            h_flex()
                .items_center()
                .gap(px(space(SpaceStep::Xs, cx)))
                .child(
                    Button::quiet(element_name(&fence.key(), "copy"), "Copy").on_click(
                        move |_, _, cx| {
                            cx.write_to_clipboard(ClipboardItem::new_string(copy.clone()));
                        },
                    ),
                )
                .child(
                    Button::quiet(
                        element_name(&fence.key(), "source"),
                        if open { "Hide source" } else { "Show source" },
                    )
                    .on_click(move |_, _, cx| toggle_source(&toggle, cx)),
                ),
        )
        .into_any_element()
}

fn fit_in_column(width: f32, height: f32, column: f32, pad: f32) -> (f32, f32) {
    let inner = (column - 2. * pad).max(1.);
    let fit_width = inner.min(width);
    let height = (fit_width * height / width + 2. * pad)
        .clamp(fixed::MERMAID_MIN_HEIGHT, fixed::MERMAID_MAX_HEIGHT);
    (fit_width, height)
}

fn viewport(fence: &Fence, rendered: &Rendered, column: f32, cx: &App) -> AnyElement {
    let pad = space(SpaceStep::Sm, cx);
    let (fit_width, height) = fit_in_column(rendered.width, rendered.height, column, pad);
    div()
        .id(element_id(&fence.key(), "diagram"))
        .ui_container()
        .w_full()
        .h(px(height))
        .p(px(pad))
        .flex()
        .items_center()
        .justify_center()
        .child(
            img(ImageSource::Image(rendered.image.clone()))
                .w(px(fit_width))
                .h_full()
                .object_fit(ObjectFit::Contain),
        )
        .into_any_element()
}

fn notice(fence: &Fence, source: &str, message: &'static str, cx: &App) -> AnyElement {
    block(fence, cx)
        .child(
            div()
                .id(element_id(&fence.key(), "note"))
                .ui_container()
                .type_caption(cx)
                .text_color(cx.theme().muted_foreground)
                .child(message),
        )
        .child(super::fence::source_block(
            element_id(&fence.key(), "text"),
            "Mermaid source",
            source,
            cx,
        ))
        .into_any_element()
}

fn toggle_source(key: &Key, cx: &mut App) {
    let cache = cx.default_global::<MermaidCache>();
    if !cache.open.insert(key.clone()) {
        cache.open.remove(key);
    }
    cx.refresh_windows();
}

fn element_name(key: &Key, part: &str) -> String {
    let prefix = format!(
        "chat-mermaid-{}-{}-{}",
        key.thread.0, key.message, key.offset
    );
    if part.is_empty() {
        return prefix;
    }
    format!("{prefix}-{part}")
}

fn element_id(key: &Key, part: &str) -> ElementId {
    ElementId::Name(SharedString::from(element_name(key, part)))
}

#[cfg(test)]
mod tests;
