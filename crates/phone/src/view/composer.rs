use std::collections::BTreeSet;
use std::ops::Range;

use gpui::prelude::FluentBuilder as _;
use gpui::{
    AnyElement, App, AppContext as _, Context, ElementId, Entity, EventEmitter, Hsla,
    InteractiveElement as _, IntoElement, ParentElement as _, Pixels, Render,
    StatefulInteractiveElement as _, Styled, Subscription, Window, div, px,
};
use kg_domain::{
    Attachment, MentionOf, ModeRisk, ProjectId, ThreadCommand, ThreadId, ThreadOption,
};
use kg_kit::component::input::{InputEvent, Textarea, TextareaState};
use kg_kit::component::{ActiveTheme as _, IconName, h_flex, v_flex};
use kg_ui_shared::theme::TypeScale as _;
use kg_ui_shared::ui_observe::UiObserveExt as _;
use kg_ui_shared::ui_registry::Facts;

use crate::theme::{PhoneThemeId, disabled_send_colors};

use super::widgets::{PhoneExt as _, TAP, icon};

const MAX_PICKER_ITEMS: usize = 30;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct QueuedModeSwitch {
    pub option: String,
    pub value: String,
    pub name: String,
    pub risky: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PickerTrigger {
    Mention,
    Command,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PickerItemKind {
    Command,
    File,
    Folder,
    Thread,
    Project,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ComposerPickerItem {
    pub kind: PickerItemKind,
    pub label: String,
    pub detail: Option<String>,
    pub insert: String,
    pub attachment: Option<Attachment>,
}

#[derive(Clone, Debug)]
pub enum ComposerEvent {
    DraftChanged {
        thread_id: ThreadId,
        text: String,
    },
    SendPrompt {
        thread_id: ThreadId,
        text: String,
        attachments: Vec<Attachment>,
    },
    StopThread {
        thread_id: ThreadId,
    },
    OpenModeSheet,
    OpenModelEffortSheet,
    OpenAttachSheet,
    RequestWorkspaceFiles {
        thread_id: ThreadId,
    },
}

#[derive(Clone, Debug)]
pub struct ComposerSync {
    pub thread_id: Option<ThreadId>,
    pub connected: bool,
    pub working: bool,
    pub sending: bool,
    pub dock_bottom: Pixels,
    pub theme_id: PhoneThemeId,
    pub options: Vec<ThreadOption>,
    pub commands: Vec<ThreadCommand>,
    pub queued_mode: Option<QueuedModeSwitch>,
    pub threads: Vec<(ThreadId, String, Option<String>)>,
    pub projects: Vec<(ProjectId, String)>,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
struct ComposerFlags {
    connected: bool,
    working: bool,
    sending: bool,
}

pub struct ChatComposerView {
    prompt_input: Entity<TextareaState>,
    thread_id: Option<ThreadId>,
    flags: ComposerFlags,
    dock_bottom: Pixels,
    theme_id: PhoneThemeId,
    prompt_empty: bool,
    options: Vec<ThreadOption>,
    commands: Vec<ThreadCommand>,
    queued_mode: Option<QueuedModeSwitch>,
    workspace_files: Vec<String>,
    files_loaded_for: Option<ThreadId>,
    threads: Vec<(ThreadId, String, Option<String>)>,
    projects: Vec<(ProjectId, String)>,
    staged: Vec<Attachment>,
    active_picker: Option<(PickerTrigger, Range<usize>, String)>,
    picker_items: Vec<ComposerPickerItem>,
    _input_sub: Subscription,
}

impl std::fmt::Debug for ChatComposerView {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("ChatComposerView")
            .field("thread_id", &self.thread_id)
            .field("staged", &self.staged.len())
            .field("prompt_empty", &self.prompt_empty)
            .finish_non_exhaustive()
    }
}

impl EventEmitter<ComposerEvent> for ChatComposerView {}

impl ChatComposerView {
    #[must_use]
    pub fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        let prompt_input = cx.new(|cx| {
            TextareaState::new(window, cx)
                .auto_grow(1, 5)
                .placeholder("Message…")
        });
        let input_sub =
            cx.subscribe_in(
                &prompt_input,
                window,
                |this, _, event, window, cx| match event {
                    InputEvent::Change => {
                        this.on_input_changed(cx);
                    }
                    InputEvent::PressEnter { secondary, .. } if *secondary => {
                        this.emit_send(window, cx);
                    }
                    _ => {}
                },
            );
        Self {
            prompt_input,
            thread_id: None,
            flags: ComposerFlags::default(),
            dock_bottom: px(34.0),
            theme_id: PhoneThemeId::Night,
            prompt_empty: true,
            options: Vec::new(),
            commands: Vec::new(),
            queued_mode: None,
            workspace_files: Vec::new(),
            files_loaded_for: None,
            threads: Vec::new(),
            projects: Vec::new(),
            staged: Vec::new(),
            active_picker: None,
            picker_items: Vec::new(),
            _input_sub: input_sub,
        }
    }

    #[must_use]
    pub fn prompt_input(&self) -> &Entity<TextareaState> {
        &self.prompt_input
    }

    #[must_use]
    pub fn prompt_empty(&self) -> bool {
        self.prompt_empty
    }

    #[must_use]
    pub fn staged_attachments(&self) -> &[Attachment] {
        &self.staged
    }

    pub fn sync_state(&mut self, next: ComposerSync, cx: &mut Context<Self>) {
        let next_flags = ComposerFlags {
            connected: next.connected,
            working: next.working,
            sending: next.sending,
        };
        let changed = self.thread_id != next.thread_id
            || self.flags != next_flags
            || self.dock_bottom != next.dock_bottom
            || self.theme_id != next.theme_id
            || self.options != next.options
            || self.commands != next.commands
            || self.queued_mode != next.queued_mode
            || self.threads.len() != next.threads.len()
            || self.projects.len() != next.projects.len();
        if self.thread_id != next.thread_id {
            self.workspace_files.clear();
            self.files_loaded_for = None;
            self.staged.clear();
            self.active_picker = None;
            self.picker_items.clear();
        }
        self.thread_id = next.thread_id;
        self.flags = next_flags;
        self.dock_bottom = next.dock_bottom;
        self.theme_id = next.theme_id;
        self.options = next.options;
        self.commands = next.commands;
        self.queued_mode = next.queued_mode;
        self.threads = next.threads;
        self.projects = next.projects;
        if self.active_picker.is_some() {
            self.refresh_picker_items();
        }
        if changed {
            cx.notify();
        }
    }

    pub fn set_draft(&mut self, text: String, window: &mut Window, cx: &mut Context<Self>) {
        self.prompt_empty = text.trim().is_empty();
        self.active_picker = None;
        self.picker_items.clear();
        self.prompt_input
            .update(cx, |state, cx| state.set_value(text, window, cx));
        cx.notify();
    }

    pub fn clear_after_send(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.staged.clear();
        self.flags.sending = false;
        self.set_draft(String::new(), window, cx);
    }

    pub fn set_workspace_files(
        &mut self,
        thread_id: &ThreadId,
        files: Vec<String>,
        cx: &mut Context<Self>,
    ) {
        if self.thread_id.as_ref() != Some(thread_id) {
            return;
        }
        self.workspace_files = files;
        self.files_loaded_for = Some(thread_id.clone());
        if self
            .active_picker
            .as_ref()
            .is_some_and(|(trigger, _, _)| *trigger == PickerTrigger::Mention)
        {
            self.refresh_picker_items();
            cx.notify();
        }
    }

    pub fn stage_attachment(&mut self, attachment: Attachment, cx: &mut Context<Self>) {
        if !self.staged.contains(&attachment) {
            self.staged.push(attachment);
            cx.notify();
        }
    }

    pub fn remove_staged(&mut self, index: usize, cx: &mut Context<Self>) {
        if index < self.staged.len() {
            self.staged.remove(index);
            cx.notify();
        }
    }

    fn on_input_changed(&mut self, cx: &mut Context<Self>) {
        let (value, cursor) = {
            let state = self.prompt_input.read(cx);
            (state.value().to_string(), state.cursor())
        };
        self.prompt_empty = value.trim().is_empty();
        if let Some(id) = self.thread_id.clone() {
            cx.emit(ComposerEvent::DraftChanged {
                thread_id: id,
                text: value.clone(),
            });
        }
        self.active_picker = detect_picker_token(&value, cursor);
        if let Some((PickerTrigger::Mention, _, _)) = &self.active_picker
            && let Some(id) = self.thread_id.clone()
            && self.files_loaded_for.as_ref() != Some(&id)
        {
            cx.emit(ComposerEvent::RequestWorkspaceFiles { thread_id: id });
        }
        self.refresh_picker_items();
        cx.notify();
    }

    fn refresh_picker_items(&mut self) {
        let Some((trigger, _, query)) = &self.active_picker else {
            self.picker_items.clear();
            return;
        };
        self.picker_items = match trigger {
            PickerTrigger::Command => filter_command_items(&self.commands, query),
            PickerTrigger::Mention => {
                filter_mention_items(&self.workspace_files, &self.threads, &self.projects, query)
            }
        };
    }

    fn apply_picker_item(&mut self, index: usize, window: &mut Window, cx: &mut Context<Self>) {
        let Some(item) = self.picker_items.get(index).cloned() else {
            return;
        };
        let Some((_, range, _)) = self.active_picker.take() else {
            return;
        };
        self.picker_items.clear();
        let current = self.prompt_input.read(cx).value().to_string();
        let replacement = if let Some(attachment) = item.attachment {
            self.stage_attachment(attachment, cx);
            String::new()
        } else {
            format!("{} ", item.insert)
        };
        let next = replace_token_range(&current, range, &replacement);
        self.prompt_empty = next.trim().is_empty();
        self.prompt_input
            .update(cx, |state, cx| state.set_value(next.clone(), window, cx));
        if let Some(id) = self.thread_id.clone() {
            cx.emit(ComposerEvent::DraftChanged {
                thread_id: id,
                text: next,
            });
        }
        cx.notify();
    }

    fn emit_send(&mut self, _window: &mut Window, cx: &mut Context<Self>) {
        let Some(thread_id) = self.thread_id.clone() else {
            return;
        };
        if self.flags.sending || !self.flags.connected {
            return;
        }
        let text = self.prompt_input.read(cx).value().trim().to_owned();
        if text.is_empty() && self.staged.is_empty() {
            return;
        }
        let attachments = self.staged.clone();
        cx.emit(ComposerEvent::SendPrompt {
            thread_id,
            text,
            attachments,
        });
    }

    fn disabled_send_palette(&self, cx: &App) -> (Hsla, Hsla, Hsla) {
        let palette = self.theme_id.palette(cx.theme().mode);
        let (bg, fg, border) = disabled_send_colors(&palette);
        (
            kg_ui_shared::theme::token_color(bg),
            kg_ui_shared::theme::token_color(fg),
            kg_ui_shared::theme::token_color(border),
        )
    }

    fn render_working_bar(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        if !self.flags.working || !self.flags.connected {
            return None;
        }
        let thread_id = self.thread_id.clone()?;
        let danger = cx.theme().danger;
        Some(
            h_flex()
                .id("phone-working-bar")
                .w_full()
                .pl(px(4.0))
                .pr(px(2.0))
                .items_center()
                .justify_between()
                .gap(px(8.0))
                .child(
                    h_flex()
                        .gap(px(7.0))
                        .items_center()
                        .child(icon(IconName::Loader, 14.0, cx.theme().action))
                        .child(div().cap_dim(cx).strong().child("Working…")),
                )
                .child(
                    h_flex()
                        .id("phone-thread-stop")
                        .min_h(px(TAP))
                        .min_w(px(TAP))
                        .py(px(7.0))
                        .items_center()
                        .justify_end()
                        .cursor_pointer()
                        .ui_observe_as(Facts::button("Stop working thread"))
                        .on_click(cx.listener(move |_, _, _, cx| {
                            cx.emit(ComposerEvent::StopThread {
                                thread_id: thread_id.clone(),
                            });
                        }))
                        .child(
                            h_flex()
                                .h(px(30.0))
                                .px(px(12.0))
                                .gap(px(5.0))
                                .items_center()
                                .justify_center()
                                .rounded_full()
                                .border_1()
                                .border_color(danger.opacity(0.32))
                                .bg(danger.opacity(0.12))
                                .child(icon(IconName::CircleStop, 14.0, danger))
                                .child(
                                    div()
                                        .type_caption(cx)
                                        .strong()
                                        .text_color(danger)
                                        .child("Stop"),
                                ),
                        ),
                )
                .into_any_element(),
        )
    }

    fn render_picker_item(
        &self,
        index: usize,
        item: &ComposerPickerItem,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let _ = self;
        let glyph = match item.kind {
            PickerItemKind::Command => IconName::Command,
            PickerItemKind::File => IconName::FileText,
            PickerItemKind::Folder => IconName::Folder,
            PickerItemKind::Thread => IconName::MessagesSquare,
            PickerItemKind::Project => IconName::Boxes,
        };
        h_flex()
            .id(ElementId::Name(format!("phone-picker-item-{index}").into()))
            .flex_none()
            .w_full()
            .min_h(px(40.0))
            .px(px(12.0))
            .py(px(6.0))
            .gap(px(8.0))
            .items_center()
            .cursor_pointer()
            .hover(|s| s.bg(cx.theme().list_hover))
            .ui_observe_as(Facts::button(item.label.clone()))
            .on_click(cx.listener(move |this, _, window, cx| {
                this.apply_picker_item(index, window, cx);
            }))
            .child(icon(glyph, 14.0, cx.theme().muted_foreground))
            .child(
                v_flex()
                    .grow()
                    .gap(px(1.0))
                    .child(
                        div()
                            .type_caption(cx)
                            .strong()
                            .ink(cx)
                            .ellipsis()
                            .child(item.label.clone()),
                    )
                    .when_some(item.detail.clone(), |col, detail| {
                        col.child(div().cap_dim(cx).ellipsis().child(detail))
                    }),
            )
            .into_any_element()
    }

    fn render_picker_tray(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let (trigger, _, _) = self.active_picker.as_ref()?;
        let heading = match trigger {
            PickerTrigger::Command => "Commands",
            PickerTrigger::Mention => "Mention file, thread, or project",
        };
        let items: Vec<AnyElement> = self
            .picker_items
            .iter()
            .enumerate()
            .map(|(index, item)| self.render_picker_item(index, item, cx))
            .collect();
        let body = if items.is_empty() {
            div()
                .px(px(12.0))
                .py(px(10.0))
                .cap_dim(cx)
                .child(match trigger {
                    PickerTrigger::Command => "No matching commands.",
                    PickerTrigger::Mention => "No matching files or references.",
                })
                .into_any_element()
        } else {
            v_flex()
                .id("phone-picker-scroll")
                .flex_1()
                .min_h_0()
                .overflow_y_scroll()
                .restrict_scroll_to_axis()
                .children(items)
                .into_any_element()
        };
        Some(
            v_flex()
                .id("phone-composer-picker")
                .w_full()
                .max_h(px(180.0))
                .panel(cx)
                .overflow_hidden()
                .child(
                    h_flex()
                        .w_full()
                        .px(px(12.0))
                        .py(px(6.0))
                        .hair_b(cx)
                        .items_center()
                        .justify_between()
                        .child(div().cap_dim(cx).strong().child(heading))
                        .child(
                            div()
                                .id("phone-picker-close")
                                .px(px(6.0))
                                .py(px(2.0))
                                .cursor_pointer()
                                .cap_dim(cx)
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.active_picker = None;
                                    this.picker_items.clear();
                                    cx.notify();
                                }))
                                .child("Dismiss"),
                        ),
                )
                .child(body)
                .into_any_element(),
        )
    }

    fn render_staged_strip(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        if self.staged.is_empty() {
            return None;
        }
        let chips = self.staged.iter().enumerate().map(|(index, attachment)| {
            let glyph = match attachment {
                Attachment::Image { .. } => IconName::Frame,
                Attachment::File { .. } => IconName::FileText,
                Attachment::Mention { .. } => IconName::Folder,
            };
            let name = attachment.name().to_owned();
            h_flex()
                .id(ElementId::Name(format!("phone-staged-{index}").into()))
                .flex_none()
                .h(px(32.0))
                .max_w(px(190.0))
                .pl(px(10.0))
                .pr(px(4.0))
                .gap(px(6.0))
                .items_center()
                .rounded_full()
                .border_1()
                .border_color(cx.theme().border)
                .bg(cx.theme().background)
                .child(icon(glyph, 13.0, cx.theme().action))
                .child(div().grow().cap_dim(cx).strong().ellipsis().child(name))
                .child(
                    h_flex()
                        .id(ElementId::Name(format!("phone-staged-rm-{index}").into()))
                        .size(px(24.0))
                        .items_center()
                        .justify_center()
                        .rounded_full()
                        .cursor_pointer()
                        .ui_observe_as(Facts::button("Remove attachment"))
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.remove_staged(index, cx);
                        }))
                        .child(icon(IconName::X, 12.0, cx.theme().muted_foreground)),
                )
                .into_any_element()
        });
        Some(
            h_flex()
                .id("phone-staged-strip")
                .w_full()
                .overflow_x_scroll()
                .restrict_scroll_to_axis()
                .px(px(10.0))
                .pt(px(8.0))
                .gap(px(6.0))
                .items_center()
                .children(chips)
                .into_any_element(),
        )
    }

    fn render_pill_rail(&self, cx: &mut Context<Self>) -> AnyElement {
        let mode_pill = self.render_mode_pill(cx);
        let effort_pill = self.render_model_effort_pill(cx);
        let send_button = self.render_send_button(cx);
        h_flex()
            .w_full()
            .pl(px(4.0))
            .pr(px(4.0))
            .pb(px(4.0))
            .gap(px(4.0))
            .items_center()
            .child(
                h_flex()
                    .id("phone-composer-attach")
                    .flex_none()
                    .size(px(TAP))
                    .items_center()
                    .justify_center()
                    .cursor_pointer()
                    .ui_observe_as(Facts::button("Attach file or photo"))
                    .on_click(cx.listener(|_, _, _, cx| {
                        cx.emit(ComposerEvent::OpenAttachSheet);
                    }))
                    .child(
                        h_flex()
                            .size(px(34.0))
                            .items_center()
                            .justify_center()
                            .rounded_full()
                            .border_1()
                            .border_color(cx.theme().border)
                            .bg(cx.theme().background)
                            .child(icon(IconName::Plus, 16.0, cx.theme().foreground)),
                    ),
            )
            .child(
                h_flex()
                    .id("phone-composer-pills")
                    .flex_1()
                    .min_w_0()
                    .overflow_x_scroll()
                    .restrict_scroll_to_axis()
                    .gap(px(6.0))
                    .items_center()
                    .when_some(mode_pill, gpui::ParentElement::child)
                    .when_some(effort_pill, gpui::ParentElement::child),
            )
            .child(send_button)
            .into_any_element()
    }

    fn render_mode_pill(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let option = mode_option(&self.options)?;
        let current = option.current()?;
        let queued = self.queued_mode.as_ref().filter(|q| q.option == option.id);
        let risky = ModeRisk::of(&current.value, &current.name) || queued.is_some_and(|q| q.risky);
        let label = queued.map_or_else(
            || current.name.clone(),
            |q| format!("{} → {}", current.name, q.name),
        );
        let warn = cx.theme().warning;
        let (fill, edge, ink) = if risky {
            (warn.opacity(0.16), warn.opacity(0.45), warn)
        } else {
            (
                cx.theme().background,
                cx.theme().border,
                cx.theme().foreground,
            )
        };
        Some(
            h_flex()
                .id("phone-composer-mode-pill")
                .flex_none()
                .min_h(px(TAP))
                .items_center()
                .cursor_pointer()
                .ui_observe_as(Facts::button(format!("Approval mode: {label}")))
                .on_click(cx.listener(|_, _, _, cx| {
                    cx.emit(ComposerEvent::OpenModeSheet);
                }))
                .child(
                    h_flex()
                        .h(px(32.0))
                        .max_w(px(136.0))
                        .px(px(8.0))
                        .gap(px(4.0))
                        .items_center()
                        .rounded_full()
                        .border_1()
                        .border_color(edge)
                        .bg(fill)
                        .when(risky, |row| {
                            row.child(icon(IconName::TriangleAlert, 13.0, warn))
                        })
                        .child(
                            div()
                                .min_w_0()
                                .type_caption(cx)
                                .strong()
                                .text_color(ink)
                                .ellipsis()
                                .child(label),
                        )
                        .child(icon(IconName::ChevronDown, 12.0, ink.opacity(0.75))),
                )
                .into_any_element(),
        )
    }

    fn render_model_effort_pill(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let label = model_effort_pill_label(&self.options)?;
        Some(
            h_flex()
                .id("phone-composer-model-pill")
                .flex_none()
                .min_h(px(TAP))
                .items_center()
                .cursor_pointer()
                .ui_observe_as(Facts::button(format!("Model and effort: {label}")))
                .on_click(cx.listener(|_, _, _, cx| {
                    cx.emit(ComposerEvent::OpenModelEffortSheet);
                }))
                .child(
                    h_flex()
                        .h(px(32.0))
                        .max_w(px(154.0))
                        .px(px(8.0))
                        .gap(px(4.0))
                        .items_center()
                        .rounded_full()
                        .border_1()
                        .border_color(cx.theme().border)
                        .bg(cx.theme().background)
                        .child(
                            div()
                                .min_w_0()
                                .type_caption(cx)
                                .strong()
                                .ink(cx)
                                .ellipsis()
                                .child(label),
                        )
                        .child(icon(
                            IconName::ChevronDown,
                            12.0,
                            cx.theme().muted_foreground,
                        )),
                )
                .into_any_element(),
        )
    }

    fn render_send_button(&self, cx: &mut Context<Self>) -> AnyElement {
        let has_payload = !self.prompt_empty || !self.staged.is_empty();
        let disabled = !has_payload || !self.flags.connected || self.flags.sending;
        let accessible = if self.flags.sending {
            "Sending message"
        } else if self.flags.working {
            "Queue message"
        } else {
            "Send message"
        };
        let (fill, ink, edge) = if disabled {
            self.disabled_send_palette(cx)
        } else {
            (
                cx.theme().action,
                cx.theme().primary_foreground,
                cx.theme().action,
            )
        };
        let glyph = if self.flags.sending {
            IconName::Loader
        } else {
            IconName::ArrowUp
        };
        let working = self.flags.working;
        let sending = self.flags.sending;
        let pill = h_flex()
            .h(px(36.0))
            .when(working, |el| el.px(px(10.0)).gap(px(4.0)))
            .when(!working, |el| el.w(px(36.0)))
            .items_center()
            .justify_center()
            .rounded_full()
            .border_1()
            .border_color(edge)
            .bg(fill)
            .child(icon(glyph, if working { 14.0 } else { 17.0 }, ink))
            .when(working, |el| {
                el.child(
                    div()
                        .type_caption(cx)
                        .strong()
                        .text_color(ink)
                        .child(if sending { "…" } else { "Queue" }),
                )
            });
        let mut button = h_flex()
            .id("phone-chat-send")
            .flex_none()
            .min_h(px(TAP))
            .min_w(px(TAP))
            .items_center()
            .justify_center()
            .ui_observe_as(Facts {
                disabled,
                ..Facts::button(accessible)
            })
            .child(pill);
        if !disabled {
            button = button
                .cursor_pointer()
                .on_click(cx.listener(|this, _, window, cx| {
                    this.emit_send(window, cx);
                }));
        }
        button.into_any_element()
    }
}

impl Render for ChatComposerView {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let working_bar = self.render_working_bar(cx);
        let picker_tray = self.render_picker_tray(cx);
        let staged_strip = self.render_staged_strip(cx);
        let pill_rail = self.render_pill_rail(cx);

        v_flex()
            .id("phone-chat-composer")
            .flex_none()
            .w_full()
            .gap(px(8.0))
            .px(px(14.0))
            .pt(px(8.0))
            .pb(self.dock_bottom)
            .hair_t(cx)
            .bg(cx.theme().background)
            .when_some(picker_tray, gpui::ParentElement::child)
            .when_some(working_bar, gpui::ParentElement::child)
            .when(!self.flags.connected, |col| {
                col.child(
                    h_flex()
                        .px(px(6.0))
                        .gap(px(6.0))
                        .items_center()
                        .child(icon(
                            IconName::CircleAlert,
                            14.0,
                            cx.theme().muted_foreground,
                        ))
                        .child(div().cap_dim(cx).child("Reconnect to send messages")),
                )
            })
            .child(
                v_flex()
                    .w_full()
                    .rounded(px(22.0))
                    .bg(cx.theme().muted)
                    .border_1()
                    .border_color(cx.theme().border)
                    .when_some(staged_strip, gpui::ParentElement::child)
                    .child(
                        div().w_full().px(px(10.0)).pt(px(6.0)).child(
                            Textarea::new(&self.prompt_input)
                                .appearance(false)
                                .bordered(false)
                                .body_ink(cx)
                                .aria_label("Message"),
                        ),
                    )
                    .child(pill_rail),
            )
    }
}

#[must_use]
pub fn mode_option(options: &[ThreadOption]) -> Option<&ThreadOption> {
    options
        .iter()
        .find(|opt| opt.is_mode() && opt.current().is_some())
}

#[must_use]
pub fn model_option(options: &[ThreadOption]) -> Option<&ThreadOption> {
    options
        .iter()
        .find(|opt| opt.is("model") && opt.current().is_some())
}

#[must_use]
pub fn effort_option(options: &[ThreadOption]) -> Option<&ThreadOption> {
    options.iter().find(|opt| {
        (opt.is("thought_level") || opt.is("effort") || opt.is("reasoning_effort"))
            && opt.current().is_some()
    })
}

#[must_use]
pub fn toggle_options(options: &[ThreadOption]) -> Vec<&ThreadOption> {
    options
        .iter()
        .filter(|opt| {
            !opt.is_mode()
                && !opt.is("model")
                && !opt.is("thought_level")
                && !opt.is("effort")
                && !opt.is("reasoning_effort")
                && opt.current().is_some()
        })
        .collect()
}

#[must_use]
pub fn model_effort_pill_label(options: &[ThreadOption]) -> Option<String> {
    let model = model_option(options).and_then(|opt| opt.current().map(|v| v.name.as_str()));
    let effort = effort_option(options).and_then(|opt| opt.current().map(|v| v.name.as_str()));
    match (model, effort) {
        (Some(m), Some(e)) => Some(format!("{m} · {e}")),
        (Some(m), None) => Some(m.to_owned()),
        (None, Some(e)) => Some(e.to_owned()),
        (None, None) => toggle_options(options)
            .first()
            .and_then(|opt| opt.current().map(|v| format!("{}: {}", opt.name, v.name))),
    }
}

#[must_use]
pub fn attachment_from_workspace_file(path: &str) -> Attachment {
    let name = path
        .rsplit('/')
        .next()
        .filter(|part| !part.is_empty())
        .unwrap_or(path)
        .to_owned();
    Attachment::File {
        name,
        uri: path.to_owned(),
        mime_type: None,
        size: 0,
    }
}

#[must_use]
pub fn detect_picker_token(
    text: &str,
    cursor: usize,
) -> Option<(PickerTrigger, Range<usize>, String)> {
    let cursor = cursor.min(text.len());
    if !text.is_char_boundary(cursor) {
        return None;
    }
    let start = text[..cursor]
        .char_indices()
        .rev()
        .find(|(_, ch)| ch.is_whitespace())
        .map_or(0, |(index, ch)| index + ch.len_utf8());
    let first = text[start..].chars().next()?;
    let trigger = match first {
        '@' => PickerTrigger::Mention,
        '/' if start == 0 => PickerTrigger::Command,
        _ => return None,
    };
    let end = text[start..]
        .char_indices()
        .find(|(_, ch)| ch.is_whitespace())
        .map_or(text.len(), |(index, _)| start + index);
    let query = text.get(start + 1..cursor)?.to_owned();
    Some((trigger, start..end, query))
}

#[must_use]
pub fn replace_token_range(text: &str, range: Range<usize>, replacement: &str) -> String {
    let start = range.start.min(text.len());
    let end = range.end.min(text.len()).max(start);
    let mut out = String::with_capacity(text.len() + replacement.len());
    out.push_str(&text[..start]);
    out.push_str(replacement);
    let rest = &text[end..];
    if replacement.is_empty() {
        out.push_str(rest.trim_start_matches(' '));
    } else {
        out.push_str(rest);
    }
    out
}

#[must_use]
pub fn filter_command_items(commands: &[ThreadCommand], query: &str) -> Vec<ComposerPickerItem> {
    let needle = query.trim().to_ascii_lowercase();
    commands
        .iter()
        .filter(|cmd| {
            needle.is_empty()
                || cmd.name.to_ascii_lowercase().contains(&needle)
                || cmd.description.to_ascii_lowercase().contains(&needle)
        })
        .take(MAX_PICKER_ITEMS)
        .map(|cmd| ComposerPickerItem {
            kind: PickerItemKind::Command,
            label: format!("/{}", cmd.name),
            detail: (!cmd.description.trim().is_empty()).then(|| cmd.description.clone()),
            insert: format!("/{}", cmd.name),
            attachment: None,
        })
        .collect()
}

#[must_use]
pub fn filter_mention_items(
    files: &[String],
    threads: &[(ThreadId, String, Option<String>)],
    projects: &[(ProjectId, String)],
    query: &str,
) -> Vec<ComposerPickerItem> {
    let needle = query.trim().to_ascii_lowercase();
    let mut out = Vec::new();
    for file in files {
        if out.len() >= MAX_PICKER_ITEMS {
            break;
        }
        if needle.is_empty() || file.to_ascii_lowercase().contains(&needle) {
            let name = file.rsplit('/').next().unwrap_or(file).to_owned();
            let dir = file.rsplit_once('/').map(|(d, _)| d.to_owned());
            out.push(ComposerPickerItem {
                kind: PickerItemKind::File,
                label: name,
                detail: dir,
                insert: format!("@{file}"),
                attachment: Some(attachment_from_workspace_file(file)),
            });
        }
    }
    let mut folders = BTreeSet::new();
    for file in files {
        if let Some((dir, _)) = file.rsplit_once('/') {
            folders.insert(dir.to_owned());
        }
    }
    for folder in folders {
        if out.len() >= MAX_PICKER_ITEMS {
            break;
        }
        if needle.is_empty() || folder.to_ascii_lowercase().contains(&needle) {
            out.push(ComposerPickerItem {
                kind: PickerItemKind::Folder,
                label: folder.clone(),
                detail: Some("Folder".to_owned()),
                insert: format!("@{folder}"),
                attachment: Some(Attachment::Mention {
                    of: MentionOf::Folder,
                    name: folder.clone(),
                    uri: folder,
                }),
            });
        }
    }
    for (id, title, project) in threads {
        if out.len() >= MAX_PICKER_ITEMS {
            break;
        }
        if needle.is_empty() || title.to_ascii_lowercase().contains(&needle) {
            out.push(ComposerPickerItem {
                kind: PickerItemKind::Thread,
                label: title.clone(),
                detail: project.clone(),
                insert: format!("@thread:{}", id.0),
                attachment: Some(Attachment::Mention {
                    of: MentionOf::Thread,
                    name: title.clone(),
                    uri: format!("thread:{}", id.0),
                }),
            });
        }
    }
    for (id, name) in projects {
        if out.len() >= MAX_PICKER_ITEMS {
            break;
        }
        if needle.is_empty() || name.to_ascii_lowercase().contains(&needle) {
            out.push(ComposerPickerItem {
                kind: PickerItemKind::Project,
                label: name.clone(),
                detail: Some("Project".to_owned()),
                insert: format!("@project:{}", id.0),
                attachment: Some(Attachment::Mention {
                    of: MentionOf::Project,
                    name: name.clone(),
                    uri: format!("project:{}", id.0),
                }),
            });
        }
    }
    out
}
