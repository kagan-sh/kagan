use std::sync::Arc;

use gpui::prelude::FluentBuilder as _;
use gpui::{
    AnyElement, App, Bounds, Context, Div, ElementId, Font, FontWeight, InteractiveElement as _,
    IntoElement, ObjectFit, ParentElement as _, Pixels, SharedString, Stateful,
    StatefulInteractiveElement as _, Styled, StyledImage as _, Window, canvas, div, img, px,
    relative,
};
use kg_domain::{Attachment, Link, PendingInteraction, QueuedMessage, Role, ThreadId};
use kg_kit::component::input::Input;
use kg_kit::component::message_scroller::MessageScroller;
use kg_kit::component::{ActiveTheme as _, IconName, h_flex, v_flex};
use kg_ui_shared::approval::answers;
use kg_ui_shared::chat::part::model::{Row as ChatRow, RowKind, Staged, ToolRow};
use kg_ui_shared::chat::rail::Step;
use kg_ui_shared::chat::search::status_text;
use kg_ui_shared::client::UiClient as _;
use kg_ui_shared::design::{Button, radius};
use kg_ui_shared::terminal::render::{GridRenderer, TerminalPaint};
use kg_ui_shared::terminal::soft_keys::SoftKey;
use kg_ui_shared::terminal::{cell_size_from, dimensions};
use kg_ui_shared::theme::{TypeScale as _, type_mono};
use kg_ui_shared::ui_observe::UiObserveExt as _;
use kg_ui_shared::ui_registry::{Facts, Observed};

use crate::navigation::ThreadTab;

use super::approvals::{approval_fill_button, render_approvals};
use super::changes::render_changes;
use super::host::PhoneHost;
use super::markdown::{CopyHandler, format_tool_input_cached, render_markdown};
use super::widgets::{
    CTA, PhoneExt, TAP, badge_mark, clear_button, empty_state, icon, icon_action, loading_state,
    one_line_preview, soft_search_field, step_count_label, tab_facts, tool_status_glyph,
    truncate_block,
};

pub(super) fn render_thread<H: PhoneHost>(
    host: &H,
    id: &ThreadId,
    tab: ThreadTab,
    dock_bottom: Pixels,
    cx: &mut Context<H>,
) -> AnyElement {
    let pending = host.model().pending_for(id);
    let link = host
        .model()
        .thread(id)
        .map_or(Link::Acp, |thread| thread.link);
    let available = ThreadTab::tabs_for(link);
    let active_tab = if available.contains(&tab) {
        tab
    } else {
        ThreadTab::default_for(link)
    };
    let tabs = h_flex()
        .id("phone-thread-tabs")
        .flex_none()
        .w_full()
        .px(px(8.0))
        .items_center()
        .hair_b(cx)
        .children(available.iter().copied().map(|item| {
            let badge =
                (item == ThreadTab::Approvals && !pending.is_empty()).then_some(pending.len());
            let tab_id = format!("phone-tab-{}", item.label());
            underline_tab(tab_id, item.label().into(), item == active_tab, badge, cx).on_click(
                cx.listener(move |this, _, _, cx| {
                    this.set_thread_tab(item, cx);
                }),
            )
        }));
    let body = match active_tab {
        ThreadTab::Chat => render_chat(host, id, &pending, dock_bottom, cx),
        ThreadTab::Terminal => render_terminal(host, id, dock_bottom, cx),
        ThreadTab::Changes => render_changes(host, id, cx),
        ThreadTab::Approvals => render_approvals(host, &pending, false, cx),
    };
    v_flex()
        .id("phone-thread")
        .flex_1()
        .min_h_0()
        .child(tabs)
        .child(body)
        .into_any_element()
}

fn chat_search_bar<H: PhoneHost>(host: &H, cx: &mut Context<H>) -> AnyElement {
    let total = host.model().search_matches().len();
    let has_text = !host.model().search_query.is_empty();
    let status = status_text(
        host.model().search_query.trim().is_empty(),
        total,
        host.model().search_current(),
        false,
    );
    let none = total == 0;
    let prev = icon_action("phone-search-prev", IconName::ChevronUp, "Previous match")
        .when(none, |button| button.disabled("No matches"))
        .on_click(cx.listener(|this, _, _, cx| this.step_chat_search(Step::Previous, cx)));
    let next = icon_action("phone-search-next", IconName::ChevronDown, "Next match")
        .when(none, |button| button.disabled("No matches"))
        .on_click(cx.listener(|this, _, _, cx| this.step_chat_search(Step::Next, cx)));
    let clear = has_text.then(|| {
        clear_button("phone-chat-search-clear", "Clear search", cx)
            .on_click(cx.listener(|this, _, window, cx| {
                this.clear_chat_search(window, cx);
            }))
            .into_any_element()
    });
    let field = soft_search_field(
        Input::new(host.search_input()).aria_label("Find in thread"),
        clear,
        cx,
    );
    h_flex()
        .id("phone-search-bar")
        .flex_none()
        .w_full()
        .items_center()
        .gap(px(6.0))
        .px(px(16.0))
        .py(px(8.0))
        .hair_b(cx)
        .child(div().grow().child(field))
        .when(!status.is_empty(), |row| {
            row.child(
                div()
                    .id("chat-search-count")
                    .px(px(2.0))
                    .cap_dim(cx)
                    .child(status),
            )
        })
        .child(prev)
        .child(next)
        .into_any_element()
}

fn render_inline_approval<H: PhoneHost>(
    host: &H,
    pending: &[PendingInteraction],
    cx: &mut Context<H>,
) -> Option<AnyElement> {
    let asked = pending.first()?;
    let busy = host.answering().is_some_and(|(id, _)| id == &asked.id);
    let answered = host.answered_approvals().get(&asked.id);
    let warn = cx.theme().warning;
    let extra = pending.len().saturating_sub(1);
    let options: Vec<AnyElement> = answers(&asked.options, asked.is_permission())
        .into_iter()
        .take(3)
        .map(|(option, fill)| {
            let btn_id = format!("phone-inline-answer-{}-{}", asked.id.0, option.id);
            approval_fill_button(btn_id, asked, false, &option, fill, 40.0, cx)
                .when(busy || answered.is_some(), |btn| btn.disabled("Sending…"))
                .into_any_element()
        })
        .collect();
    Some(
        v_flex()
            .id("phone-chat-inline-approval")
            .flex_none()
            .w_full()
            .px(px(16.0))
            .py(px(10.0))
            .gap(px(8.0))
            .hair_t(cx)
            .bg(warn.opacity(0.1))
            .child(
                h_flex()
                    .w_full()
                    .items_center()
                    .gap(px(8.0))
                    .child(icon(IconName::TriangleAlert, 15.0, warn))
                    .child(
                        div()
                            .grow()
                            .type_caption(cx)
                            .strong()
                            .ink(cx)
                            .line()
                            .child(asked.title.clone()),
                    )
                    .when(extra > 0, |row| {
                        row.child(
                            div()
                                .id("phone-inline-approval-more")
                                .px(px(8.0))
                                .py(px(4.0))
                                .rounded_full()
                                .bg(warn.opacity(0.2))
                                .type_caption(cx)
                                .strong()
                                .text_color(warn)
                                .cursor_pointer()
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.set_thread_tab(ThreadTab::Approvals, cx);
                                }))
                                .child(format!("+{extra} more")),
                        )
                    }),
            )
            .when_some(
                asked
                    .detail
                    .as_ref()
                    .and_then(|detail| detail.command.as_deref()),
                |col, cmd| {
                    col.child(
                        div()
                            .px(px(8.0))
                            .py(px(6.0))
                            .rounded(px(8.0))
                            .bg(cx.theme().background)
                            .font_family(cx.theme().mono_font_family.clone())
                            .cap_dim(cx)
                            .ellipsis()
                            .child(one_line_preview(cmd, 88)),
                    )
                },
            )
            .child(h_flex().w_full().gap(px(8.0)).children(options))
            .into_any_element(),
    )
}

fn render_queued_tray<H: PhoneHost>(
    id: &ThreadId,
    queued: &[QueuedMessage],
    cx: &mut Context<H>,
) -> AnyElement {
    v_flex()
        .id("phone-queued-tray")
        .flex_none()
        .w_full()
        .gap(px(8.0))
        .px(px(16.0))
        .py(px(10.0))
        .hair_t(cx)
        .bg(cx.theme().muted.opacity(0.65))
        .child(
            h_flex()
                .px(px(4.0))
                .gap(px(6.0))
                .items_center()
                .child(icon(IconName::Clock, 13.0, cx.theme().warning))
                .child(
                    div()
                        .cap_dim(cx)
                        .strong()
                        .child(format!("Queued ({})", queued.len())),
                ),
        )
        .children(queued.iter().map(|item| {
            let steer_thread = id.clone();
            let unqueue_thread = id.clone();
            let msg_id = item.id;
            let preview = one_line_preview(&item.text, 96);
            h_flex()
                .id(ElementId::Name(format!("phone-queued-{msg_id}").into()))
                .w_full()
                .min_h(px(44.0))
                .pl(px(14.0))
                .pr(px(6.0))
                .py(px(6.0))
                .gap(px(8.0))
                .items_center()
                .rounded(px(16.0))
                .border_1()
                .border_color(cx.theme().border.opacity(0.75))
                .bg(cx.theme().background)
                .child(div().grow().type_caption(cx).ink(cx).line().child(preview))
                .child(
                    h_flex()
                        .id(ElementId::Name(
                            format!("phone-queued-steer-{msg_id}").into(),
                        ))
                        .min_h(px(TAP))
                        .min_w(px(TAP))
                        .items_center()
                        .justify_center()
                        .cursor_pointer()
                        .ui_observe_as(Facts::button("Steer now"))
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.steer_queued_message(steer_thread.clone(), msg_id, cx);
                        }))
                        .child(
                            h_flex()
                                .h(px(32.0))
                                .px(px(12.0))
                                .gap(px(4.0))
                                .items_center()
                                .rounded_full()
                                .bg(cx.theme().action.opacity(0.14))
                                .child(icon(IconName::ArrowUp, 13.0, cx.theme().action))
                                .child(
                                    div()
                                        .type_caption(cx)
                                        .strong()
                                        .text_color(cx.theme().action)
                                        .child("Steer"),
                                ),
                        ),
                )
                .child(
                    h_flex()
                        .id(ElementId::Name(
                            format!("phone-queued-remove-{msg_id}").into(),
                        ))
                        .size(px(TAP))
                        .items_center()
                        .justify_center()
                        .rounded_full()
                        .cursor_pointer()
                        .ui_observe_as(Facts::button("Remove queued message"))
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.unqueue_message(unqueue_thread.clone(), msg_id, cx);
                        }))
                        .child(icon(IconName::X, 15.0, cx.theme().muted_foreground)),
                )
                .into_any_element()
        }))
        .into_any_element()
}

fn archived_banner<H: PhoneHost>(
    id: &ThreadId,
    dock_bottom: Pixels,
    cx: &mut Context<H>,
) -> AnyElement {
    let target = id.clone();
    v_flex()
        .id("phone-archived-banner")
        .flex_none()
        .w_full()
        .gap(px(12.0))
        .px(px(16.0))
        .pt(px(14.0))
        .pb(dock_bottom)
        .hair_t(cx)
        .bg(cx.theme().muted)
        .child(
            h_flex()
                .px(px(2.0))
                .gap(px(8.0))
                .items_center()
                .child(icon(IconName::Archive, 15.0, cx.theme().muted_foreground))
                .child(
                    div()
                        .grow()
                        .type_caption(cx)
                        .ink(cx)
                        .line()
                        .child("This thread is archived. Unarchive it to send messages."),
                ),
        )
        .child(
            Button::primary("phone-archived-unarchive", "Unarchive thread")
                .fill()
                .h(px(CTA))
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.unarchive_thread(target.clone(), cx);
                })),
        )
        .into_any_element()
}

fn ended_banner<H: PhoneHost>(
    id: &ThreadId,
    connected: bool,
    dock_bottom: Pixels,
    cx: &mut Context<H>,
) -> AnyElement {
    let target = id.clone();
    v_flex()
        .id("phone-ended-banner")
        .flex_none()
        .w_full()
        .gap(px(10.0))
        .px(px(16.0))
        .pt(px(12.0))
        .pb(dock_bottom)
        .hair_t(cx)
        .bg(cx.theme().muted)
        .child(
            h_flex()
                .px(px(2.0))
                .gap(px(8.0))
                .items_center()
                .child(icon(
                    IconName::CircleStop,
                    15.0,
                    cx.theme().muted_foreground,
                ))
                .child(
                    div()
                        .grow()
                        .type_caption(cx)
                        .ink(cx)
                        .line()
                        .child("This session has ended. Start it again to continue."),
                ),
        )
        .child(
            Button::primary("phone-thread-start-again", "Start again")
                .icon(IconName::Play)
                .fill()
                .h(px(CTA))
                .when(!connected, |btn| btn.disabled("Reconnect to start again"))
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.start_thread_again(target.clone(), cx);
                })),
        )
        .into_any_element()
}

fn render_staged_chips(staged: &[Staged], cx: &App) -> Option<AnyElement> {
    if staged.is_empty() {
        return None;
    }
    let chips = staged.iter().enumerate().map(|(index, item)| {
        let glyph = match &item.attachment {
            Attachment::Image { .. } => IconName::Frame,
            Attachment::File { .. } => IconName::FileText,
            Attachment::Mention { .. } => IconName::Folder,
        };
        let thumb = item.image.clone().map(|source| {
            img(source)
                .size(px(24.0))
                .rounded(px(4.0))
                .object_fit(ObjectFit::Cover)
                .into_any_element()
        });
        h_flex()
            .id(ElementId::Name(format!("phone-msg-staged-{index}").into()))
            .flex_none()
            .max_w(px(200.0))
            .px(px(8.0))
            .py(px(4.0))
            .gap(px(6.0))
            .items_center()
            .rounded(px(8.0))
            .border_1()
            .border_color(cx.theme().border)
            .bg(cx.theme().background)
            .when_some(thumb, gpui::ParentElement::child)
            .when(item.image.is_none(), |row| {
                row.child(icon(glyph, 13.0, cx.theme().muted_foreground))
            })
            .child(div().cap_dim(cx).strong().ellipsis().child(item.name()))
            .into_any_element()
    });
    Some(
        h_flex()
            .flex_wrap()
            .gap(px(6.0))
            .children(chips)
            .into_any_element(),
    )
}

fn render_message_row(
    row_id: u64,
    role: Role,
    text: &SharedString,
    staged: &[Staged],
    copied: Option<&str>,
    on_copy: &CopyHandler,
    cx: &App,
) -> AnyElement {
    let chips = render_staged_chips(staged, cx);
    match role {
        Role::User => v_flex()
            .w_full()
            .items_end()
            .child(
                v_flex()
                    .max_w(relative(0.86))
                    .px(px(14.0))
                    .py(px(10.0))
                    .gap(px(8.0))
                    .rounded(px(16.0))
                    .bg(cx.theme().action.opacity(0.14))
                    .when_some(chips, gpui::ParentElement::child)
                    .when(!text.trim().is_empty(), |col| {
                        col.child(div().body_ink(cx).line().child(text.clone()))
                    }),
            )
            .into_any_element(),
        Role::Agent => v_flex()
            .w_full()
            .gap(px(8.0))
            .when_some(chips, gpui::ParentElement::child)
            .child(render_markdown(
                row_id,
                &format!("phone-md-{row_id}"),
                text,
                false,
                copied,
                on_copy,
                cx,
            ))
            .into_any_element(),
    }
}

fn render_chat_row<H: PhoneHost>(
    host: &H,
    row: &ChatRow,
    row_index: usize,
    matched: bool,
    cx: &mut Context<H>,
) -> AnyElement {
    let row_id = row.id;
    let expanded = host.model().is_row_expanded(row_id);
    let copied = host.copied_code_block();
    let weak = cx.entity().downgrade();
    let on_copy: CopyHandler = Arc::new(move |key, cx| {
        if let Some(entity) = weak.upgrade() {
            entity.update(cx, |this, cx| this.mark_code_copied(key, cx));
        }
    });
    let inner: AnyElement = match &row.kind {
        RowKind::Message {
            role, text, staged, ..
        } => render_message_row(row_id, *role, text, staged, copied, &on_copy, cx),
        RowKind::Notice(text) => v_flex()
            .w_full()
            .items_center()
            .child(
                div()
                    .px(px(12.0))
                    .cap_dim(cx)
                    .line()
                    .text_center()
                    .child(text.clone()),
            )
            .into_any_element(),
        RowKind::Thought(thought) => render_thought_row(
            row_id,
            row_index,
            &thought.text,
            expanded,
            copied,
            &on_copy,
            cx,
        ),
        RowKind::Work(tool) => render_work_row(row_id, row_index, tool, expanded, cx),
        RowKind::Bundle(members) => render_group_row(
            host,
            GroupRowProps {
                row_id,
                row_index,
                glyph: IconName::Layers,
                label: step_count_label(members.len()),
                members,
                expanded,
            },
            cx,
        ),
        RowKind::Turn(turn) => render_group_row(
            host,
            GroupRowProps {
                row_id,
                row_index,
                glyph: IconName::CornerDownRight,
                label: step_count_label(turn.members.len()),
                members: &turn.members,
                expanded,
            },
            cx,
        ),
    };
    v_flex()
        .id(ElementId::Name(format!("phone-row-{row_id}").into()))
        .w_full()
        .when(matched, |el| {
            el.p(px(8.0))
                .rounded(px(12.0))
                .bg(cx.theme().action.opacity(0.18))
                .border_1()
                .border_color(cx.theme().action.opacity(0.5))
        })
        .child(inner)
        .into_any_element()
}

struct GroupRowProps<'a> {
    row_id: u64,
    row_index: usize,
    glyph: IconName,
    label: String,
    members: &'a [std::rc::Rc<ChatRow>],
    expanded: bool,
}

fn render_group_row<H: PhoneHost>(
    host: &H,
    props: GroupRowProps<'_>,
    cx: &mut Context<H>,
) -> AnyElement {
    let GroupRowProps {
        row_id,
        row_index,
        glyph,
        label,
        members,
        expanded,
    } = props;
    let chevron = if expanded {
        IconName::ChevronDown
    } else {
        IconName::ChevronRight
    };
    let matched = host.model().current_match().map(|item| item.row_id);
    v_flex()
        .w_full()
        .gap(px(8.0))
        .child(
            h_flex()
                .id(ElementId::Name(format!("phone-group-{row_id}").into()))
                .w_full()
                .tap()
                .items_center()
                .gap(px(8.0))
                .px(px(12.0))
                .rounded(px(12.0))
                .border_1()
                .border_color(cx.theme().border)
                .bg(cx.theme().muted)
                .ui_observe_as(Facts::button(label.clone()))
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.toggle_chat_row(row_id, row_index, cx);
                }))
                .child(icon(glyph, 15.0, cx.theme().muted_foreground))
                .child(div().grow().type_caption(cx).strong().ink(cx).child(label))
                .child(icon(chevron, 14.0, cx.theme().muted_foreground)),
        )
        .when(expanded, |col| {
            col.child(
                v_flex()
                    .w_full()
                    .pl(px(12.0))
                    .gap(px(8.0))
                    .border_l_2()
                    .border_color(cx.theme().border)
                    .children(members.iter().map(|member| {
                        render_chat_row(host, member, row_index, matched == Some(member.id), cx)
                    })),
            )
        })
        .into_any_element()
}

fn render_thought_row<H: PhoneHost>(
    row_id: u64,
    row_index: usize,
    text: &str,
    expanded: bool,
    copied: Option<&str>,
    on_copy: &CopyHandler,
    cx: &mut Context<H>,
) -> AnyElement {
    let preview = one_line_preview(text, 64);
    let has_preview = !expanded && !preview.is_empty();
    let chevron = if expanded {
        IconName::ChevronDown
    } else {
        IconName::ChevronRight
    };
    v_flex()
        .w_full()
        .rounded(px(12.0))
        .border_1()
        .border_color(cx.theme().border)
        .bg(cx.theme().muted)
        .child(
            h_flex()
                .id(ElementId::Name(format!("phone-thought-{row_id}").into()))
                .w_full()
                .tap()
                .px(px(12.0))
                .gap(px(8.0))
                .items_center()
                .ui_observe_as(Facts::button(if expanded {
                    "Collapse thought"
                } else {
                    "Expand thought"
                }))
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.toggle_chat_row(row_id, row_index, cx);
                }))
                .child(icon(IconName::Brain, 15.0, cx.theme().muted_foreground))
                .child(div().cap_dim(cx).strong().child("Thought"))
                .when(has_preview, |row| {
                    row.child(div().grow().cap_dim(cx).ellipsis().child(preview))
                })
                .when(!has_preview, |row| row.child(div().grow()))
                .child(icon(chevron, 14.0, cx.theme().muted_foreground)),
        )
        .when(expanded, |card| {
            card.child(
                div()
                    .px(px(12.0))
                    .pb(px(12.0))
                    .pt(px(8.0))
                    .hair_t(cx)
                    .child(render_markdown(
                        row_id,
                        &format!("phone-thought-md-{row_id}"),
                        text,
                        true,
                        copied,
                        on_copy,
                        cx,
                    )),
            )
        })
        .into_any_element()
}

fn render_tool_input_box(row_id: u64, input: &serde_json::Value, cx: &App) -> Option<AnyElement> {
    let entries = format_tool_input_cached(row_id, input);
    if entries.is_empty() {
        return None;
    }
    let lines = entries.iter().map(|(label, val)| {
        h_flex()
            .w_full()
            .items_start()
            .gap(px(6.0))
            .child(
                div()
                    .flex_none()
                    .font_family(cx.theme().mono_font_family.clone())
                    .type_caption(cx)
                    .strong()
                    .text_color(cx.theme().action)
                    .child(label.clone()),
            )
            .child(
                div()
                    .grow()
                    .font_family(cx.theme().mono_font_family.clone())
                    .type_caption(cx)
                    .ink(cx)
                    .line()
                    .child(val.clone()),
            )
            .into_any_element()
    });
    Some(
        v_flex()
            .p(px(8.0))
            .gap(px(4.0))
            .rounded(px(8.0))
            .bg(cx.theme().background)
            .children(lines)
            .into_any_element(),
    )
}

fn work_row_details<H: PhoneHost>(
    row_id: u64,
    tool: &ToolRow,
    title: &str,
    cx: &mut Context<H>,
) -> Vec<AnyElement> {
    let mut details: Vec<AnyElement> = Vec::new();
    if let Some(name) = tool.call.name.as_deref().filter(|name| *name != title) {
        details.push(
            div()
                .font_family(cx.theme().mono_font_family.clone())
                .cap_dim(cx)
                .child(name.to_owned())
                .into_any_element(),
        );
    }
    if !tool.call.locations.is_empty() {
        let paths = tool
            .call
            .locations
            .iter()
            .map(|loc| loc.path.clone())
            .collect::<Vec<_>>()
            .join(", ");
        details.push(div().cap_dim(cx).line().child(paths).into_any_element());
    }
    if let Some(input) = &tool.call.input
        && let Some(box_el) = render_tool_input_box(row_id, input, cx)
    {
        details.push(box_el);
    }
    if let Some(output) = tool.call.output.as_deref().filter(|s| !s.trim().is_empty()) {
        details.push(
            div()
                .p(px(8.0))
                .rounded(px(8.0))
                .bg(cx.theme().background)
                .font_family(cx.theme().mono_font_family.clone())
                .type_caption(cx)
                .ink(cx)
                .line()
                .child(truncate_block(output, 480))
                .into_any_element(),
        );
    }
    if !tool.call.diff.is_empty() {
        details.push(
            h_flex()
                .id(ElementId::Name(format!("phone-work-diff-{row_id}").into()))
                .min_h(px(TAP))
                .px(px(10.0))
                .gap(px(6.0))
                .items_center()
                .rounded(px(8.0))
                .border_1()
                .border_color(cx.theme().border)
                .bg(cx.theme().background)
                .cursor_pointer()
                .ui_observe_as(Facts::button("View changes"))
                .on_click(cx.listener(|this, _, _, cx| {
                    this.set_thread_tab(ThreadTab::Changes, cx);
                }))
                .child(icon(IconName::FileDiff, 14.0, cx.theme().action))
                .child(
                    div()
                        .type_caption(cx)
                        .strong()
                        .text_color(cx.theme().action)
                        .child("Open in Changes tab"),
                )
                .into_any_element(),
        );
    }
    if details.is_empty() {
        details.push(
            div()
                .cap_dim(cx)
                .child("No additional output recorded.")
                .into_any_element(),
        );
    }
    details
}

fn render_work_row<H: PhoneHost>(
    row_id: u64,
    row_index: usize,
    tool: &ToolRow,
    expanded: bool,
    cx: &mut Context<H>,
) -> AnyElement {
    let title = tool
        .call
        .title
        .clone()
        .or_else(|| tool.call.name.clone())
        .unwrap_or_else(|| "Tool call".into());
    let chevron = if expanded {
        IconName::ChevronDown
    } else {
        IconName::ChevronRight
    };
    let status_mark = tool_status_glyph(tool.call.status, cx);
    let details = expanded.then(|| work_row_details(row_id, tool, &title, cx));
    let label = if expanded {
        title.clone()
    } else {
        one_line_preview(&title, 96)
    };
    v_flex()
        .w_full()
        .rounded(px(12.0))
        .border_1()
        .border_color(cx.theme().border)
        .bg(cx.theme().muted)
        .child(
            h_flex()
                .id(ElementId::Name(format!("phone-work-{row_id}").into()))
                .w_full()
                .tap()
                .px(px(12.0))
                .py(px(8.0))
                .gap(px(8.0))
                .items_center()
                .ui_observe_as(Facts::button(title))
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.toggle_chat_row(row_id, row_index, cx);
                }))
                .child(status_mark)
                .child(
                    div()
                        .grow()
                        .type_caption(cx)
                        .ink(cx)
                        .when(expanded, PhoneExt::line)
                        .when(!expanded, PhoneExt::ellipsis)
                        .child(label),
                )
                .child(icon(chevron, 14.0, cx.theme().muted_foreground)),
        )
        .when_some(details, |card, items| {
            card.child(
                v_flex()
                    .gap(px(8.0))
                    .px(px(12.0))
                    .pb(px(12.0))
                    .pt(px(8.0))
                    .hair_t(cx)
                    .children(items),
            )
        })
        .into_any_element()
}

fn render_chat<H: PhoneHost>(
    host: &H,
    id: &ThreadId,
    pending: &[PendingInteraction],
    dock_bottom: Pixels,
    cx: &mut Context<H>,
) -> AnyElement {
    let search = host.model().search_open.then(|| chat_search_bar(host, cx));
    let archived = host.model().is_thread_archived(id);
    let ended = host.model().is_thread_ended(id);
    let connected = host.model().connection.is_connected();
    let queued = host.model().queued_for(id);
    let inline_approval = (!archived)
        .then(|| render_inline_approval(host, pending, cx))
        .flatten();
    let body = render_chat_body(host, id, archived, cx);
    let footer = if archived {
        archived_banner(id, dock_bottom, cx)
    } else if ended {
        ended_banner(id, connected, dock_bottom, cx)
    } else {
        host.composer().clone().into_any_element()
    };
    v_flex()
        .id("phone-chat")
        .flex_1()
        .min_h_0()
        .when_some(search, gpui::ParentElement::child)
        .child(body)
        .when_some(inline_approval, gpui::ParentElement::child)
        .when(!archived && !queued.is_empty(), |col| {
            col.child(render_queued_tray(id, queued, cx))
        })
        .child(footer)
        .into_any_element()
}

fn render_chat_body<H: PhoneHost>(
    host: &H,
    id: &ThreadId,
    archived: bool,
    cx: &mut Context<H>,
) -> AnyElement {
    let matched = host.model().current_match().map(|item| item.row_id);
    let scrolled_up = host.chat_scrolled_up();
    match host.model().transcript(id) {
        None if host.model().connection.is_connected() => loading_state(
            "phone-chat-loading",
            "Loading conversation…",
            "Fetching messages from this thread.",
            cx,
        ),
        None => empty_state(
            "phone-chat-empty",
            IconName::CircleAlert,
            "Not connected",
            "Messages load when the host reconnects.",
            cx,
        ),
        Some(transcript) if transcript.rows.is_empty() => empty_state(
            "phone-chat-empty",
            IconName::MessagesSquare,
            "No messages yet",
            if archived {
                "This archived thread has no messages."
            } else {
                "Send a message below to start the conversation."
            },
            cx,
        ),
        Some(_) => render_chat_scroller(host, id, matched, scrolled_up, cx),
    }
}

fn render_chat_scroller<H: PhoneHost>(
    host: &H,
    id: &ThreadId,
    matched: Option<u64>,
    scrolled_up: bool,
    cx: &mut Context<H>,
) -> AnyElement {
    let thread_id = id.clone();
    let weak = cx.entity().downgrade();
    let scroller = MessageScroller::new(
        "phone-chat-rows",
        host.chat_scroller().clone(),
        move |index, _window, cx| {
            let Some(entity) = weak.upgrade() else {
                return div().into_any_element();
            };
            entity.update(cx, |host, cx| {
                let Some(row) = host
                    .model()
                    .transcript(&thread_id)
                    .and_then(|transcript| transcript.rows.get(index))
                    .cloned()
                else {
                    return div().into_any_element();
                };
                render_chat_row(host, &row, index, matched == Some(row.id), cx)
            })
        },
    )
    .scrollbar(false)
    .with_list_style(gpui::StyleRefinement {
        padding: gpui::EdgesRefinement {
            top: Some(px(12.0).into()),
            bottom: Some(px(64.0).into()),
            left: Some(px(16.0).into()),
            right: Some(px(16.0).into()),
        },
        ..Default::default()
    })
    .with_row_style(gpui::StyleRefinement {
        padding: gpui::EdgesRefinement {
            bottom: Some(px(12.0).into()),
            ..Default::default()
        },
        ..Default::default()
    });
    div()
        .relative()
        .flex_1()
        .min_h_0()
        .w_full()
        .child(scroller)
        .when(scrolled_up, |container| {
            container.child(
                h_flex()
                    .id("phone-chat-jump-bottom")
                    .absolute()
                    .right(px(16.0))
                    .bottom(px(12.0))
                    .size(px(TAP))
                    .items_center()
                    .justify_center()
                    .rounded_full()
                    .border_1()
                    .border_color(cx.theme().border)
                    .bg(cx.theme().background)
                    .shadow_md()
                    .cursor_pointer()
                    .ui_observe_as(Facts::button("Jump to latest message"))
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.scroll_chat_to_bottom(cx);
                    }))
                    .child(icon(IconName::ArrowDown, 18.0, cx.theme().foreground)),
            )
        })
        .into_any_element()
}

fn render_terminal<H: PhoneHost>(
    host: &H,
    id: &ThreadId,
    dock_bottom: Pixels,
    cx: &mut Context<H>,
) -> AnyElement {
    let grid = host.session().and_then(|session| session.grid(id, None));
    let archived = host.model().is_thread_archived(id);
    let view = match grid {
        Some(grid) => {
            let font_size = px(type_mono(cx));
            let family = cx.theme().mono_font_family.clone();
            canvas(
                |_, _, _| {},
                move |bounds: Bounds<Pixels>, (), window: &mut Window, cx: &mut App| {
                    let font = Font {
                        family: family.clone(),
                        weight: FontWeight::NORMAL,
                        ..Default::default()
                    };
                    let cell = cell_size_from(None, font_size);
                    let _ = dimensions(bounds.size, cell);
                    GridRenderer::default().paint(
                        &TerminalPaint {
                            grid: &grid,
                            bounds,
                            cell,
                            font: &font,
                            font_size,
                            live: true,
                            focused: true,
                            window_active: true,
                        },
                        window,
                        cx,
                    );
                },
            )
            .size_full()
            .into_any_element()
        }
        None => empty_state(
            "phone-terminal-empty",
            IconName::SquareTerminal,
            "No terminal screen",
            "Start a terminal thread to use the live shell here.",
            cx,
        ),
    };
    let ctrl = host.model().ctrl_active;
    let footer = if archived {
        archived_banner(id, dock_bottom, cx)
    } else {
        v_flex()
            .id("phone-keybar")
            .flex_none()
            .w_full()
            .gap(px(8.0))
            .px(px(12.0))
            .pt(px(8.0))
            .pb(dock_bottom)
            .hair_t(cx)
            .bg(cx.theme().background)
            .children(
                [
                    vec![SoftKey::Esc, SoftKey::Tab, SoftKey::Ctrl],
                    vec![SoftKey::Left, SoftKey::Up, SoftKey::Down, SoftKey::Right],
                ]
                .into_iter()
                .map(|keys| {
                    h_flex()
                        .w_full()
                        .gap(px(8.0))
                        .children(keys.into_iter().map(|key| {
                            let id = id.clone();
                            touch_key(key, ctrl && key == SoftKey::Ctrl, cx).on_click(cx.listener(
                                move |this, _, _, cx| this.send_soft_key(id.clone(), key, cx),
                            ))
                        }))
                }),
            )
            .into_any_element()
    };
    v_flex()
        .id("phone-terminal")
        .flex_1()
        .min_h_0()
        .child(div().flex_1().min_h_0().overflow_hidden().child(view))
        .child(footer)
        .into_any_element()
}

fn underline_tab(
    id: String,
    label: SharedString,
    active: bool,
    badge: Option<usize>,
    cx: &App,
) -> Observed<Stateful<Div>> {
    let accessible = badge.map_or_else(
        || label.to_string(),
        |count| format!("{label}, {count} pending"),
    );
    let ink = if active {
        cx.theme().foreground
    } else {
        cx.theme().muted_foreground
    };
    v_flex()
        .id(ElementId::Name(id.into()))
        .relative()
        .flex_1()
        .tap()
        .items_center()
        .justify_center()
        .ui_observe_as(tab_facts(accessible, active))
        .child(
            h_flex()
                .items_center()
                .gap(px(6.0))
                .child(
                    div()
                        .type_body(cx)
                        .when(active, PhoneExt::strong)
                        .text_color(ink)
                        .child(label),
                )
                .when_some(badge, |row, count| row.child(badge_mark(count, cx))),
        )
        .when(active, |tab| {
            tab.child(
                div()
                    .absolute()
                    .left_0()
                    .right_0()
                    .bottom_0()
                    .h(px(2.0))
                    .bg(cx.theme().action),
            )
        })
}

fn touch_key(key: SoftKey, selected: bool, cx: &App) -> Observed<Stateful<Div>> {
    let label = key.label();
    let (fill, edge, ink) = if selected {
        (
            cx.theme().action,
            cx.theme().action,
            cx.theme().primary_foreground,
        )
    } else {
        (cx.theme().muted, cx.theme().border, cx.theme().foreground)
    };
    h_flex()
        .id(ElementId::Name(SharedString::from(key.id())))
        .flex_1()
        .tap()
        .items_center()
        .justify_center()
        .rounded(px(radius(cx)))
        .border_1()
        .border_color(edge)
        .bg(fill)
        .ui_observe_as(tab_facts(label.to_owned(), selected))
        .child(div().type_caption(cx).strong().text_color(ink).child(label))
}
