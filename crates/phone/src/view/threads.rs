use std::time::Duration;

use gpui::prelude::FluentBuilder as _;
use gpui::{
    AnyElement, App, Context, Div, ElementId, InteractiveElement as _, IntoElement,
    ParentElement as _, ScrollEvent, SharedString, Stateful, StatefulInteractiveElement as _,
    Styled, Window, div, list, px,
};
use kg_domain::{ProjectId, ThreadId, ThreadIndicator};
use kg_kit::base::motion::{Transition, transition};
use kg_kit::component::input::Input;
use kg_kit::component::{ActiveTheme as _, IconName, h_flex, v_flex};
use kg_ui_shared::design::Button;
use kg_ui_shared::theme::{Tone, TypeScale as _, token_color};
use kg_ui_shared::thread_list::view::indicator_tone;
use kg_ui_shared::thread_list::{Kind as ListKind, Row as ListRow};
use kg_ui_shared::ui_observe::UiObserveExt as _;
use kg_ui_shared::ui_registry::{Facts, Observed};

use crate::client::ConnectionState;
use crate::state::ThreadFilter;
use crate::theme::swipe_destructive_colors;

use super::gestures::SWIPE_ACTION_WIDTH;
use super::host::PhoneHost;
use super::widgets::{
    CTA, PhoneExt as _, TAP, center_panel, clear_button, count_pill, empty_state, filter_chip,
    icon, now_ms, recency, soft_search_field, status_glyph, status_word,
};

const SWIPE_SETTLE: Duration = Duration::from_millis(160);

pub(super) fn render_threads<H: PhoneHost>(host: &H, cx: &mut Context<H>) -> AnyElement {
    if host.model().snapshot.threads.is_empty() && !host.model().connection.is_connected() {
        return render_connection_state(host, cx);
    }
    let has_rows = !host.model().threads_cache().rows.is_empty();
    let body = if has_rows {
        render_threads_list(host, cx)
    } else {
        render_threads_empty(host, cx)
    };
    v_flex()
        .id("phone-threads")
        .flex_1()
        .min_h_0()
        .child(render_search_bar(host, cx))
        .child(render_filter_bar(host, cx))
        .child(body)
        .into_any_element()
}

pub(super) fn threads_list_item_count(model: &crate::state::PhoneModel) -> usize {
    let rows = model.threads_cache().rows.len();
    if rows == 0 {
        return 0;
    }
    let has_footer = has_list_footer(model);
    rows + usize::from(has_footer)
}

fn has_list_footer(model: &crate::state::PhoneModel) -> bool {
    if !model.threads_search_query.trim().is_empty() {
        return false;
    }
    let cache = model.threads_cache();
    if model.thread_filter == ThreadFilter::Archived {
        cache.hidden_archived_count > 0
    } else {
        cache.empty_project_count > 0
    }
}

fn render_threads_empty<H: PhoneHost>(host: &H, cx: &mut Context<H>) -> AnyElement {
    let has_search = !host.model().threads_search_query.trim().is_empty();
    if has_search {
        let clear = Button::secondary("phone-threads-clear-search", "Clear search")
            .fill()
            .h(px(TAP))
            .on_click(cx.listener(|this, _, window, cx| {
                this.clear_threads_search(window, cx);
            }))
            .into_any_element();
        return center_panel(
            icon(IconName::Search, 24.0, cx.theme().muted_foreground).into_any_element(),
            "No matching threads",
            "Try a different project or thread title.".to_owned(),
            vec![clear],
            "phone-threads-search-empty",
            cx,
        );
    }
    let archived_filter = host.model().thread_filter == ThreadFilter::Archived;
    let empty_count = host.model().empty_project_count();
    let hidden_archived = host.model().hidden_archived_count();
    let (glyph, title, msg) = match host.model().thread_filter {
        ThreadFilter::All => (
            IconName::MessagesSquare,
            "No threads yet",
            "Tap + to start a new thread on your host.",
        ),
        ThreadFilter::NeedsYou => (
            IconName::CircleCheck,
            "Nothing needs you",
            "Threads waiting for your approval or reply show up here.",
        ),
        ThreadFilter::Working => (
            IconName::Loader,
            "No active threads",
            "Threads currently running work appear here.",
        ),
        ThreadFilter::Archived => (
            IconName::Archive,
            "No archived threads",
            "Archived threads appear here.",
        ),
    };
    let mut actions = Vec::new();
    if archived_filter && hidden_archived > 0 && !host.model().show_internal_archived {
        actions.push(
            Button::secondary(
                "phone-archived-show-internal",
                format!("Show {hidden_archived} system threads"),
            )
            .fill()
            .h(px(TAP))
            .on_click(cx.listener(|this, _, _, cx| this.toggle_internal_archived(cx)))
            .into_any_element(),
        );
    }
    if !archived_filter && empty_count > 0 && host.model().list_options.hide_empty_projects {
        actions.push(
            Button::secondary(
                "phone-threads-show-empty-cta",
                format!("Show {empty_count} empty projects"),
            )
            .fill()
            .h(px(TAP))
            .on_click(cx.listener(|this, _, _, cx| this.toggle_hide_empty_projects(cx)))
            .into_any_element(),
        );
    }
    if actions.is_empty() {
        empty_state("phone-threads-empty", glyph, title, msg, cx)
    } else {
        center_panel(
            icon(glyph, 24.0, cx.theme().muted_foreground).into_any_element(),
            title,
            msg.to_owned(),
            actions,
            "phone-threads-empty",
            cx,
        )
    }
}

fn render_threads_list<H: PhoneHost>(host: &H, cx: &mut Context<H>) -> AnyElement {
    let list_state = host.threads_list_state().clone();
    let weak = cx.entity().downgrade();
    let now = now_ms();
    div()
        .id("phone-threads-scroll")
        .flex_1()
        .min_h_0()
        .w_full()
        .child(
            list(list_state, move |index, window, cx| {
                let Some(entity) = weak.upgrade() else {
                    return div().into_any_element();
                };
                entity.update(cx, |host, cx| {
                    render_virtual_thread_item(host, index, now, window, cx)
                })
            })
            .size_full()
            .pt(px(8.0))
            .pb(px(20.0)),
        )
        .into_any_element()
}

fn render_virtual_thread_item<H: PhoneHost>(
    host: &H,
    index: usize,
    now: i64,
    window: &mut Window,
    cx: &mut Context<H>,
) -> AnyElement {
    let cache = host.model().threads_cache();
    if index >= cache.rows.len() {
        let archived_filter = host.model().thread_filter == ThreadFilter::Archived;
        return render_list_footer(
            archived_filter,
            cache.empty_project_count,
            host.model().list_options.hide_empty_projects,
            cache.hidden_archived_count,
            host.model().show_internal_archived,
            cx,
        )
        .unwrap_or_else(|| div().into_any_element());
    }
    let ListRow { kind, label, .. } = cache.rows[index].clone();
    match kind {
        ListKind::Project { id, open, .. } => {
            let count = cache.project_counts.get(&id).copied().unwrap_or(0);
            let target = id.clone();
            project_row(&id, open, label, count, cx)
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.toggle_project(target.clone(), cx);
                }))
                .into_any_element()
        }
        ListKind::Thread { id, indicator, .. } => {
            let recent = host.model().thread(&id).map_or_else(String::new, |thread| {
                recency(thread.latest_attention_at, now)
            });
            let raw_offset = host.swipe_state().offset_for(&id);
            let dragging = host.swipe_state().is_dragging(&id);
            let swipe_offset = if dragging {
                raw_offset
            } else {
                transition(
                    ("phone-swipe-settle", id.0.clone()),
                    raw_offset,
                    Transition::new(SWIPE_SETTLE),
                    window,
                    cx,
                )
            };
            render_swipeable_thread_row(
                ThreadRowProps {
                    is_archived: host.model().is_thread_archived(&id),
                    swipe_offset,
                    id,
                    label,
                    indicator,
                    tone: indicator_tone(indicator).color(cx),
                    recent,
                },
                cx,
            )
        }
    }
}

fn render_search_bar<H: PhoneHost>(host: &H, cx: &mut Context<H>) -> AnyElement {
    let has_text = !host.model().threads_search_query.is_empty();
    let clear = has_text.then(|| {
        clear_button("phone-threads-search-clear", "Clear thread search", cx)
            .on_click(cx.listener(|this, _, window, cx| this.clear_threads_search(window, cx)))
            .into_any_element()
    });
    let field = soft_search_field(
        Input::new(host.threads_search_input()).aria_label("Search projects and threads"),
        clear,
        cx,
    );
    div()
        .id("phone-threads-search")
        .flex_none()
        .w_full()
        .px(px(16.0))
        .pt(px(10.0))
        .pb(px(2.0))
        .child(field)
        .into_any_element()
}

fn render_filter_bar<H: PhoneHost>(host: &H, cx: &mut Context<H>) -> AnyElement {
    let active = host.model().thread_filter;
    let needs_count = host.model().needs_you_count();
    h_flex()
        .id("phone-thread-filters")
        .flex_none()
        .w_full()
        .overflow_x_scroll()
        .restrict_scroll_to_axis()
        .px(px(16.0))
        .py(px(4.0))
        .gap(px(8.0))
        .items_center()
        .hair_b(cx)
        .children(ThreadFilter::ALL.into_iter().map(|filter| {
            let selected = filter == active;
            let label = if filter == ThreadFilter::NeedsYou && needs_count > 0 {
                format!("Needs you · {needs_count}")
            } else {
                filter.label().to_owned()
            };
            filter_chip(
                format!("phone-filter-{}", filter.label()),
                label,
                selected,
                filter == ThreadFilter::NeedsYou && needs_count > 0,
                cx,
            )
            .on_click(cx.listener(move |this, _, _, cx| {
                this.set_thread_filter(filter, cx);
            }))
        }))
        .into_any_element()
}

fn render_list_footer<H: PhoneHost>(
    archived_filter: bool,
    empty_count: usize,
    hide_empty: bool,
    hidden_archived: usize,
    show_internal: bool,
    cx: &mut Context<H>,
) -> Option<AnyElement> {
    let button = if archived_filter && hidden_archived > 0 {
        let label = if show_internal {
            "Hide system threads".to_owned()
        } else {
            format!("Show {hidden_archived} hidden system threads")
        };
        Button::secondary("phone-toggle-internal-archived", label)
            .h(px(TAP))
            .on_click(cx.listener(|this, _, _, cx| this.toggle_internal_archived(cx)))
    } else if !archived_filter && empty_count > 0 {
        let label = if hide_empty {
            let noun = if empty_count == 1 {
                "project"
            } else {
                "projects"
            };
            format!("Show {empty_count} empty {noun}")
        } else {
            "Hide empty projects".to_owned()
        };
        Button::secondary("phone-toggle-empty-projects", label)
            .h(px(TAP))
            .on_click(cx.listener(|this, _, _, cx| this.toggle_hide_empty_projects(cx)))
    } else {
        return None;
    };
    Some(
        h_flex()
            .flex_none()
            .w_full()
            .px(px(16.0))
            .pt(px(12.0))
            .pb(px(16.0))
            .justify_center()
            .child(button)
            .into_any_element(),
    )
}

fn project_row(
    id: &ProjectId,
    open: bool,
    label: SharedString,
    count: usize,
    cx: &App,
) -> Observed<Stateful<Div>> {
    let glyph = if open {
        IconName::ChevronDown
    } else {
        IconName::ChevronRight
    };
    let state_word = if open { "expanded" } else { "collapsed" };
    let count_word = if count == 1 { "1 thread" } else { "threads" };
    let accessible = if count == 1 {
        format!("{label}, {count_word}, {state_word}")
    } else {
        format!("{label}, {count} {count_word}, {state_word}")
    };
    h_flex()
        .id(ElementId::Name(format!("phone-project-{}", id.0).into()))
        .flex_none()
        .w_full()
        .min_h(px(44.0))
        .px(px(16.0))
        .pt(px(10.0))
        .pb(px(6.0))
        .gap(px(8.0))
        .items_center()
        .cursor_pointer()
        .ui_observe_as(Facts {
            selected: Some(open),
            ..Facts::button(accessible)
        })
        .child(icon(glyph, 13.0, cx.theme().muted_foreground))
        .child(
            div()
                .grow()
                .ellipsis()
                .type_caption(cx)
                .strong()
                .dim(cx)
                .child(label),
        )
        .child(count_pill(count, cx))
}

struct ThreadRowProps {
    id: ThreadId,
    label: SharedString,
    indicator: ThreadIndicator,
    tone: gpui::Hsla,
    recent: String,
    is_archived: bool,
    swipe_offset: f32,
}

fn render_swipeable_thread_row<H: PhoneHost>(
    props: ThreadRowProps,
    cx: &mut Context<H>,
) -> AnyElement {
    let ThreadRowProps {
        id,
        label,
        indicator,
        tone,
        recent,
        is_archived,
        swipe_offset,
    } = props;
    let status = status_word(indicator);
    let meta = if recent.is_empty() {
        status.to_owned()
    } else {
        format!("{status} · {recent}")
    };
    let accessible = if recent.is_empty() {
        format!("{label}, {status}")
    } else {
        format!("{label}, {status}, {recent}")
    };
    let meta_color = match indicator {
        ThreadIndicator::Needs => cx.theme().warning,
        ThreadIndicator::Failed => cx.theme().danger,
        _ => cx.theme().muted_foreground,
    };
    let hover = cx.theme().list_hover;
    let revealed = swipe_offset.clamp(0.0, SWIPE_ACTION_WIDTH);
    let is_open = revealed > 0.5;
    let open_id = id.clone();
    let swipe_id = id.clone();

    let foreground_row = h_flex()
        .id(ElementId::Name(format!("phone-thread-{}", id.0).into()))
        .flex_1()
        .min_w_0()
        .min_h(px(64.0))
        .px(px(16.0))
        .py(px(12.0))
        .gap(px(12.0))
        .items_center()
        .bg(cx.theme().background)
        .cursor_pointer()
        .hover(move |style| style.bg(hover))
        .ui_observe_as(Facts::button(accessible))
        .on_click(cx.listener(move |this, _, window, cx| {
            if this.swipe_state().open_row().is_some() {
                this.close_swipe_row(cx);
            } else {
                this.open_thread(open_id.clone(), window, cx);
            }
        }))
        .child(status_glyph(indicator, tone, cx))
        .child(
            v_flex()
                .grow()
                .gap(px(3.0))
                .child(div().type_body(cx).strong().ink(cx).ellipsis().child(label))
                .child(div().type_caption(cx).text_color(meta_color).child(meta)),
        )
        .when(!is_open, |row| {
            row.child(icon(
                IconName::ChevronRight,
                14.0,
                cx.theme().muted_foreground.opacity(0.55),
            ))
        });

    let trailing = is_open.then(|| render_swipe_actions_tray(&id, is_archived, revealed, cx));
    v_flex()
        .id(ElementId::Name(
            format!("phone-thread-wrap-{}", id.0).into(),
        ))
        .flex_none()
        .w_full()
        .overflow_hidden()
        .on_scroll(cx.listener(move |this, event: &ScrollEvent, window, cx| {
            let delta = event.delta.pixel_delta(window.line_height());
            let dx = f32::from(delta.x);
            let dy = f32::from(delta.y);
            if this.swipe_row_scroll(swipe_id.clone(), dx, dy, event.touch_phase, cx) {
                cx.stop_propagation();
            }
        }))
        .child(
            h_flex()
                .w_full()
                .items_stretch()
                .child(foreground_row)
                .when_some(trailing, gpui::ParentElement::child),
        )
        .child(
            div()
                .ml(px(48.0))
                .h(px(1.0))
                .bg(cx.theme().border.opacity(0.65)),
        )
        .into_any_element()
}

fn render_swipe_actions_tray<H: PhoneHost>(
    id: &ThreadId,
    is_archived: bool,
    width: f32,
    cx: &mut Context<H>,
) -> AnyElement {
    let archive_id = id.clone();
    let delete_id = id.clone();
    let archive_label = if is_archived { "Unarchive" } else { "Archive" };
    let (crimson_fill, crimson_ink) = swipe_destructive_colors(cx.theme().mode);
    let destructive_fill = token_color(crimson_fill);
    let destructive_ink = token_color(crimson_ink);
    h_flex()
        .flex_none()
        .w(px(width))
        .overflow_hidden()
        .items_stretch()
        .child(
            v_flex()
                .id(ElementId::Name(
                    format!("phone-swipe-archive-{}", id.0).into(),
                ))
                .flex_1()
                .min_w_0()
                .min_h(px(TAP))
                .items_center()
                .justify_center()
                .gap(px(4.0))
                .bg(cx.theme().secondary)
                .border_l_1()
                .border_color(cx.theme().border)
                .cursor_pointer()
                .ui_observe_as(Facts::button(archive_label))
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.close_swipe_row(cx);
                    if is_archived {
                        this.unarchive_thread(archive_id.clone(), cx);
                    } else {
                        this.archive_thread(archive_id.clone(), cx);
                    }
                }))
                .child(icon(IconName::Archive, 16.0, cx.theme().foreground))
                .child(
                    div()
                        .type_caption(cx)
                        .strong()
                        .ink(cx)
                        .ellipsis()
                        .child(archive_label),
                ),
        )
        .child(
            v_flex()
                .id(ElementId::Name(
                    format!("phone-swipe-delete-{}", id.0).into(),
                ))
                .flex_1()
                .min_w_0()
                .min_h(px(TAP))
                .items_center()
                .justify_center()
                .gap(px(4.0))
                .bg(destructive_fill)
                .cursor_pointer()
                .ui_observe_as(Facts::button("Delete thread"))
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.close_swipe_row(cx);
                    this.request_delete_thread(delete_id.clone(), cx);
                }))
                .child(icon(IconName::Trash, 16.0, destructive_ink))
                .child(
                    div()
                        .type_caption(cx)
                        .strong()
                        .text_color(destructive_ink)
                        .ellipsis()
                        .child("Delete"),
                ),
        )
        .into_any_element()
}

fn render_connection_state<H: PhoneHost>(host: &H, cx: &mut Context<H>) -> AnyElement {
    let (mark, title, message) = match &host.model().connection {
        ConnectionState::Connecting => (
            Some(Tone::Busy),
            "Connecting to host…",
            "Opening an encrypted direct connection to your host.".to_owned(),
        ),
        ConnectionState::Reconnecting { reason } => {
            (Some(Tone::Busy), "Reconnecting…", reason.clone())
        }
        ConnectionState::Failed(reason) => (Some(Tone::Failed), "Can't reach host", reason.clone()),
        ConnectionState::Disconnected => (
            None,
            "Not connected",
            "Pair with Kagan Desktop or a Linux host to see your threads.".to_owned(),
        ),
        ConnectionState::Connected { .. } => (None, "Connected", String::new()),
    };
    let can_retry = host.credentials().is_some()
        && matches!(
            host.model().connection,
            ConnectionState::Reconnecting { .. } | ConnectionState::Failed(_)
        );
    let label = if matches!(host.model().connection, ConnectionState::Disconnected) {
        "Pair a host"
    } else {
        "Pair another host"
    };
    let pair = if can_retry {
        Button::secondary("phone-pair-open", label)
    } else {
        Button::primary("phone-pair-open", label)
    };
    let mut actions = Vec::new();
    if can_retry {
        actions.push(
            Button::primary("phone-retry", "Retry connection")
                .fill()
                .h(px(CTA))
                .on_click(cx.listener(|this, _, _, cx| this.retry_connection(cx)))
                .into_any_element(),
        );
    }
    actions.push(
        pair.fill()
            .h(px(CTA))
            .on_click(cx.listener(|this, _, _, cx| this.open_pair(cx)))
            .into_any_element(),
    );
    let inner = match mark {
        Some(tone) => tone.mark(cx),
        None => icon(IconName::Cpu, 24.0, cx.theme().muted_foreground).into_any_element(),
    };
    center_panel(inner, title, message, actions, "phone-connection", cx)
}
