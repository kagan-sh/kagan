use std::sync::Arc;

use gpui::prelude::FluentBuilder as _;
use gpui::{
    AnyElement, App, ElementId, InteractiveElement as _, IntoElement, ParentElement as _,
    SharedString, Stateful, StatefulInteractiveElement as _, Styled as _, div, px,
};
use kg_domain::{Link, ProjectKind, ThreadIndicator};
use kg_kit::component::tooltip::Tooltip;
use kg_kit::component::{ActiveTheme as _, Icon, IconName, Sizable as _, h_flex};

use crate::client::UiClient;
use crate::design::{Glyph as SealGlyph, Row as DesignRow, Seal};
use crate::theme::{Tone, TypeScale as _, fixed};
use crate::ui_observe::UiObserveExt as _;

use super::{Kind, Row};

#[must_use]
pub fn indicator_tone(indicator: ThreadIndicator) -> Tone {
    match indicator {
        ThreadIndicator::Needs => Tone::Needs,
        ThreadIndicator::Failed => Tone::Failed,
        ThreadIndicator::Working => Tone::Busy,
        ThreadIndicator::Ended => Tone::Ended,
        ThreadIndicator::Unread => Tone::Done,
        ThreadIndicator::Idle => Tone::Idle,
    }
}

pub fn state_mark(id: String, icon: IconName, label: &'static str, cx: &App) -> AnyElement {
    div()
        .id(ElementId::Name(id.into()))
        .size(px(fixed::MARK_SLOT))
        .flex()
        .flex_shrink_0()
        .justify_center()
        .items_center()
        .ui_container()
        .aria_label(label)
        .tooltip(move |window, cx| Tooltip::new(label).build(window, cx))
        .text_color(cx.theme().muted_foreground)
        .child(Icon::new(icon).small())
        .into_any_element()
}

const MAX_INDENT_LEVELS: u16 = 3;

#[must_use]
pub fn thread_indent(kind: &Kind) -> Option<f32> {
    match kind {
        Kind::Thread { depth, .. } if *depth > 0 => {
            Some(crate::design::fixed::CHILD_INDENT * f32::from((*depth).min(MAX_INDENT_LEVELS)))
        }
        _ => None,
    }
}

const PERSONAL_TIP: &str = "Threads that are not in a project. Each one gets its own folder.";

#[must_use]
pub fn row_tip(row: &Row) -> SharedString {
    match &row.kind {
        Kind::Project {
            kind: ProjectKind::Personal,
            ..
        } => PERSONAL_TIP.into(),
        Kind::Project { name, path, .. } if path.as_os_str().is_empty() => name.clone(),
        Kind::Project { name, path, .. } => format!("{name} · {}", path.display()).into(),
        Kind::Thread { .. } => row.label.clone(),
    }
}

#[must_use]
pub fn project_text_ids(kind: &Kind, detail: bool) -> (Option<String>, Option<String>) {
    match kind {
        Kind::Project { id, .. } if detail => (
            Some(format!("project-name-{id}")),
            Some(format!("project-suffix-{id}")),
        ),
        _ => (None, None),
    }
}

pub fn row_marks(
    kind: &Kind,
    client: &dyn UiClient,
    cx: &mut App,
) -> (Option<SharedString>, Option<AnyElement>, Option<AnyElement>) {
    match kind {
        Kind::Thread {
            id,
            indicator,
            pinned,
            muted,
            agent,
            link,
            provider,
            custom_icon,
            ..
        } => (
            Some(indicator.label().into()),
            Some(seal(
                SealSpec {
                    id: &id.0,
                    tone: indicator_tone(*indicator),
                    agent: *agent,
                    link: *link,
                    provider,
                    custom_icon: custom_icon.clone(),
                },
                client,
                cx,
            )),
            (*pinned || *muted).then(|| {
                h_flex()
                    .flex_shrink_0()
                    .children(pinned.then(|| {
                        state_mark(format!("thread-pinned-{id}"), IconName::Pin, "Pinned", cx)
                    }))
                    .children(muted.then(|| {
                        state_mark(
                            format!("thread-muted-{id}"),
                            IconName::BellMinus,
                            "Notifications muted",
                            cx,
                        )
                    }))
                    .into_any_element()
            }),
        ),
        Kind::Project { .. } => (None, None, None),
    }
}

struct SealSpec<'a> {
    id: &'a str,
    tone: Tone,
    agent: Option<(&'static str, &'static str)>,
    link: Link,
    provider: &'a str,
    custom_icon: Option<Arc<[u8]>>,
}

fn seal(spec: SealSpec<'_>, client: &dyn UiClient, cx: &mut App) -> AnyElement {
    let tone = spec.tone;
    let seal = Seal::new(
        spec.id,
        tone,
        seal_glyph(spec.agent, spec.link, spec.custom_icon),
        seal_name(spec.agent, spec.link, spec.provider, client),
    )
    .build(cx);
    if tone != Tone::Done {
        return seal;
    }
    let mark = fixed::MARK_SLOT / 2.;
    div()
        .relative()
        .size(px(fixed::MARK_SLOT))
        .flex_shrink_0()
        .child(seal)
        .child(
            div()
                .id(ElementId::Name(format!("thread-done-{}", spec.id).into()))
                .absolute()
                .right(px(-fixed::GAP_TIGHT))
                .bottom(px(-fixed::GAP_TIGHT))
                .ui_container()
                .aria_label("done")
                .text_color(tone.color(cx))
                .child(Icon::new(IconName::Check).with_size(px(mark))),
        )
        .into_any_element()
}

#[must_use]
pub fn seal_glyph(
    agent: Option<(&'static str, &'static str)>,
    link: Link,
    custom_icon: Option<Arc<[u8]>>,
) -> SealGlyph {
    match agent {
        Some((_, path)) => SealGlyph::Agent(path),
        None => match custom_icon {
            Some(bytes) => SealGlyph::Custom(bytes),
            None if link == Link::Acp => SealGlyph::Chat,
            None => SealGlyph::Terminal,
        },
    }
}

fn seal_name(
    agent: Option<(&'static str, &'static str)>,
    link: Link,
    provider: &str,
    client: &dyn UiClient,
) -> String {
    if let Some((command, _)) = agent {
        kg_domain::program_label(command)
    } else {
        let snapshot = client.snapshot();
        if let Some(name) = saved_program_name(provider, &snapshot) {
            return name;
        }
        if link == Link::Acp {
            "Chat".to_owned()
        } else {
            "Terminal".to_owned()
        }
    }
}

fn saved_program_name(provider: &str, snapshot: &kg_domain::HostProjection) -> Option<String> {
    let mut names = snapshot
        .saved_programs
        .iter()
        .filter(|program| program.line.trim() == provider.trim())
        .map(|program| &program.name);
    match (names.next(), names.next()) {
        (Some(name), None) => Some(name.clone()),
        _ => None,
    }
}

pub fn row_text(
    name: SharedString,
    detail: Option<SharedString>,
    name_id: Option<String>,
    suffix_id: Option<String>,
    cx: &App,
) -> impl IntoElement {
    let suffix = detail.clone();
    let name = div().flex_initial().min_w_0().text_ellipsis().child(name);
    let name = if let Some(id) = name_id {
        name.id(ElementId::Name(id.into()))
            .ui_container()
            .min_w(px(crate::design::geometry::shell::SIDEBAR_ROW_MIN_W))
            .into_any_element()
    } else {
        name.into_any_element()
    };
    h_flex()
        .flex_1()
        .min_w_0()
        .child(name)
        .when_some(detail, |line, detail| {
            let dot = div()
                .flex_none()
                .text_color(cx.theme().muted_foreground)
                .child("· ");
            let hint = div()
                .flex_1()
                .min_w(px(crate::design::geometry::shell::SIDEBAR_ROW_MIN_W))
                .text_ellipsis_start()
                .text_color(cx.theme().muted_foreground)
                .child(detail);
            match suffix_id {
                Some(id) => line.child(dot).child(
                    hint.id(ElementId::Name(id.into()))
                        .ui_container()
                        .aria_label(suffix.unwrap_or_default()),
                ),
                None => line.child(dot).child(hint),
            }
        })
}

pub struct RowFace<'a> {
    pub row: &'a Row,
    pub id: String,
    pub focused: bool,
    pub inset: bool,
    pub trailing: Option<AnyElement>,
    pub client: &'a dyn UiClient,
}

pub fn row_face(face: RowFace<'_>, cx: &mut App) -> (Stateful<gpui::Div>, Option<SharedString>) {
    let RowFace {
        row,
        id,
        focused,
        inset,
        trailing,
        client,
    } = face;
    let kind = &row.kind;
    let project = matches!(kind, Kind::Project { .. });
    let name = match kind {
        Kind::Project { name, .. } => name.clone(),
        Kind::Thread { .. } => row.label.clone(),
    };
    let detail = row.detail.clone();
    let (state, mark, pin) = row_marks(kind, client, cx);
    let (name_id, suffix_id) = project_text_ids(kind, detail.is_some());
    if project {
        let face = div()
            .id(ElementId::Name(id.into()))
            .group("thread-row")
            .h(px(crate::theme::control_height(cx)))
            .w_full()
            .min_h(px(crate::theme::control_height(cx)))
            .max_h(px(crate::theme::control_height(cx)))
            .flex_shrink_0()
            .when(inset, |line| {
                line.px(px(crate::theme::space(crate::theme::SpaceStep::Sm, cx)
                    - crate::theme::FOCUS_WIDTH))
            })
            .gap(px(crate::theme::space(crate::theme::SpaceStep::Sm, cx)
                - if inset { 0. } else { crate::theme::FOCUS_WIDTH }))
            .flex()
            .items_center()
            .rounded(px(crate::theme::radius(cx)))
            .type_caption(cx)
            .text_color(cx.theme().muted_foreground)
            .border(px(crate::theme::FOCUS_WIDTH))
            .border_color(cx.theme().transparent)
            .focus_visible(|line| line.border_color(cx.theme().ring))
            .when(row.selected, |line| line.bg(cx.theme().sidebar_accent))
            .when(mark.is_none() && inset, |line| {
                line.child(div().w(px(fixed::MARK_SLOT)).flex_shrink_0())
            })
            .when_some(mark, gpui::ParentElement::child)
            .child(row_text(name, detail, name_id, suffix_id, cx))
            .when_some(pin, gpui::ParentElement::child);
        return (face, state);
    }
    let title = h_flex()
        .flex_1()
        .min_w_0()
        .child(row_text(name, detail, name_id, suffix_id, cx))
        .when_some(pin, gpui::ParentElement::child);
    let mut line = DesignRow::new(id, title)
        .selected(row.selected)
        .focused(focused);
    if let Some(mark) = mark {
        line = line.leading(mark);
    }
    if let Some(action) = trailing {
        line = line.trailing(action);
    }
    let face = line
        .build(cx)
        .type_body(cx)
        .when(row.selected, kg_kit::component::StyledExt::font_medium);
    (face, state)
}
