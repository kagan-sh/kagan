#[cfg(test)]
pub(crate) mod tests;

use crate::kagan::dispatch;
use std::collections::BTreeMap;

use gpui::{
    AnyElement, App, AppContext as _, Context, ElementId, InteractiveElement as _, IntoElement,
    KeyDownEvent, ParentElement as _, StatefulInteractiveElement as _, Styled as _, Window,
    WindowId, actions, div, px,
};
use kg_core::Workspace;
use kg_domain::{DiffNote, DiffScope, Link, Op, PluginId, PluginOp, ProjectId, Slot, SlotChoice};
use kg_kit::component::{ActiveTheme as _, Icon, IconName, Sizable as _, h_flex, v_flex};
use kg_plugins::{HostUi, PluginHost, ReviewComment};
use serde_json::json;

use super::{
    Kagan, Shown, ask_card, ask_form, attention, question, right, screen, surface, web_panel,
};
use crate::theme::{SpaceStep, TypeScale as _, space};
use crate::ui_observe::UiObserveExt as _;
use crate::ui_registry::Facts;

actions!(kagan, [UseBuiltInSidebar, UseBuiltInReview, UseBuiltInChat]);

const MAX_COMMENT: usize = 4096;

// Which plugin fills each slot. Only the person's choice fills one; any failure empties it and
// saves the built-in, so a later install, update, enable or reload never brings the plugin back.
#[derive(Default)]
pub(super) struct Replaced {
    chosen: BTreeMap<Slot, PluginId>,
    pub(super) mounted: BTreeMap<Slot, surface::Slot>,
    // A choice made here wins over a saved one still being read.
    epoch: u64,
    delivered: Option<(PluginId, serde_json::Value)>,
}

impl Replaced {
    pub(super) fn chosen(&self, slot: Slot) -> Option<&PluginId> {
        self.chosen.get(&slot)
    }

    // The window drops a plugin's props when the thread leaves the screen, so a review opened
    // again sends them again.
    pub(super) fn forget_review(&mut self) {
        self.delivered = None;
    }
}

fn frame_id(slot: Slot) -> String {
    format!("replaced-{}", slot.id())
}

#[derive(Clone)]
enum PendingFocus {
    Chat(String),
    Drawer(String),
    Panel,
}

struct PendingStrip {
    focus: PendingFocus,
    title: String,
    more: usize,
    ask: bool,
}

impl Kagan {
    fn center_web_panel_shown(&self) -> bool {
        match self.screen.current() {
            screen::Center::Page(_) => true,
            screen::Center::Work(Shown::Chat(_)) => {
                self.slots.replaced.mounted.contains_key(&Slot::Chat)
            }
            screen::Center::Review(_) => self.slots.replaced.mounted.contains_key(&Slot::Review),
            _ => false,
        }
    }

    fn pending_strip(&self, cx: &App) -> Option<PendingStrip> {
        let in_chat = matches!(self.screen.current(), screen::Center::Work(Shown::Chat(_)));
        let thread = self.shown_thread(cx);
        let mut items = Vec::new();
        {
            let workspace = Workspace::global(cx);
            for approval in workspace.read(cx).approvals() {
                let Some(option) = question::opening_option(&approval.options, true) else {
                    continue;
                };
                items.push(PendingStrip {
                    focus: PendingFocus::Drawer(question::answer_focus(&approval.id.0, &option.id)),
                    title: approval.title.clone(),
                    more: 0,
                    ask: false,
                });
            }
        }
        if let Some(thread) = &thread {
            let attention = attention::global(cx);
            let attention = attention.read(cx);
            let collapsed = ask_form::global(cx).read(cx).collapsed.clone();
            for asked in attention
                .questions
                .iter()
                .filter(|asked| &asked.thread_id == thread)
            {
                let ask = !asked.is_permission();
                let focus = match (in_chat, ask) {
                    (true, true) => PendingFocus::Chat(if collapsed.contains(&asked.id) {
                        format!("ask-header-{}", asked.id.0)
                    } else {
                        ask_card::body_id(&asked.id.0)
                    }),
                    (true, false) => question::opening_option(&asked.options, true).map_or(
                        PendingFocus::Panel,
                        |option| {
                            PendingFocus::Chat(question::answer_focus(
                                &format!("chat-{}", asked.id.0),
                                &option.id,
                            ))
                        },
                    ),
                    (false, true) => PendingFocus::Drawer(ask_card::body_id(&asked.id.0)),
                    (false, false) => question::opening_option(&asked.options, true).map_or(
                        PendingFocus::Panel,
                        |option| {
                            PendingFocus::Drawer(question::answer_focus(&asked.id.0, &option.id))
                        },
                    ),
                };
                items.push(PendingStrip {
                    focus,
                    title: asked.title.clone(),
                    more: 0,
                    ask,
                });
            }
        }
        let count = items.len();
        let mut first = items.into_iter().next()?;
        first.more = count - 1;
        Some(first)
    }

    fn show_questions(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.select_right_tab(right::Tab::Questions, cx);
        if !self.right_drawn() {
            self.open_question_overlay(screen::Activation::Quiet, window, cx);
        }
    }

    fn focus_pending_strip(
        &mut self,
        focus: PendingFocus,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match focus {
            PendingFocus::Chat(key) => self.focus_card_on_paint = Some(key),
            PendingFocus::Drawer(key) => {
                self.show_questions(window, cx);
                self.focus_card_on_paint = Some(key);
            }
            PendingFocus::Panel => {
                self.show_questions(window, cx);
                self.focus_panel_on_paint = Some(());
            }
        }
        cx.notify();
    }

    pub(in crate::kagan) fn focus_pending_over_web_panel(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        if !self.center_web_panel_shown() {
            return false;
        }
        let Some(focus) = self.pending_strip(cx).map(|strip| strip.focus) else {
            return false;
        };
        self.focus_pending_strip(focus, window, cx);
        true
    }

    pub(in crate::kagan) fn approval_strip(
        &self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let pending = self.pending_strip(cx)?;
        let focus = super::tab_stop(window, cx, ElementId::Name("approval-strip-focus".into()));
        let amber = crate::theme::Tone::Needs.color(cx);
        let name = if pending.ask {
            "Question waiting"
        } else {
            "Approval needed"
        };
        let kind = if pending.ask { "Question" } else { "Approval" };
        let title = if pending.more > 0 {
            format!("{} · {} more waiting", pending.title, pending.more)
        } else {
            pending.title
        };
        let click = pending.focus;
        let keyed = click.clone();
        Some(
            h_flex()
                .id("approval-strip")
                .ui_observe_as(Facts {
                    focus: Some(focus.clone()),
                    value: Some(title.clone().into()),
                    ..Facts::button(name)
                })
                .track_focus(&focus)
                .tab_stop(true)
                .flex_none()
                .w_full()
                .min_w_0()
                .h(px(crate::design::fixed::BAR_HEIGHT))
                .px(px(space(SpaceStep::Lg, cx)))
                .gap(px(space(SpaceStep::Sm, cx)))
                .items_center()
                .border_b_1()
                .border_color(amber.alpha(0.35))
                .bg(amber.alpha(0.10))
                .text_color(cx.theme().foreground)
                .focus(|strip| strip.border_color(cx.theme().ring))
                .on_click(cx.listener(move |this, _, window, cx| {
                    this.focus_pending_strip(click.clone(), window, cx);
                }))
                .on_key_down(cx.listener(move |this, event: &KeyDownEvent, window, cx| {
                    if matches!(event.keystroke.key.as_str(), "enter" | "space") {
                        this.focus_pending_strip(keyed.clone(), window, cx);
                    }
                }))
                .child(
                    h_flex()
                        .flex_none()
                        .items_center()
                        .gap(px(space(SpaceStep::Xs, cx)))
                        .child(
                            div()
                                .flex_none()
                                .size(px(crate::design::fixed::MARK_SLOT))
                                .rounded_full()
                                .bg(amber),
                        )
                        .child(
                            div()
                                .flex_none()
                                .type_caption(cx)
                                .text_color(amber)
                                .child(kind),
                        ),
                )
                .child(
                    div()
                        .id("approval-strip-title")
                        .ui_observe_as(Facts::label("Waiting", title.clone()))
                        .w_full()
                        .flex_1()
                        .min_w_0()
                        .text_ellipsis()
                        .type_body(cx)
                        .child(title),
                )
                .child(
                    h_flex()
                        .flex_none()
                        .text_color(cx.theme().muted_foreground)
                        .child(Icon::new(IconName::ChevronRight).small()),
                )
                .into_any_element(),
        )
    }

    pub(super) fn load_slots(&mut self, cx: &mut Context<Self>) {
        let epoch = self.slots.replaced.epoch;
        let reads = Slot::ALL.map(|slot| {
            (
                slot,
                super::layout::read::<SlotChoice>(slot.preference(), cx),
            )
        });
        let handle = self.window;
        cx.spawn(async move |this, cx| {
            let mut saved = BTreeMap::new();
            for (slot, read) in reads {
                if let Ok(Some(SlotChoice::Plugin(id))) = read.await {
                    saved.insert(slot, id);
                }
            }
            _ = cx.update_window(handle, |_, window, cx| {
                _ = this.update(cx, |this, cx| {
                    if this.slots.replaced.epoch == epoch && this.slots.replaced.chosen != saved {
                        this.slots.replaced.chosen = saved;
                        this.sync_replaced(window, cx);
                        cx.notify();
                    }
                });
            });
        })
        .detach();
    }

    pub(super) fn sync_replaced(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(host) = PluginHost::try_global(cx) else {
            return;
        };
        if !host.read(cx).started() {
            return;
        }
        if host.read(cx).plugins_paused() {
            for slot in Slot::ALL {
                self.take_mounted(slot, cx);
            }
            return;
        }
        for slot in Slot::ALL {
            // A chat's body is replaced only while a chat is the thread on screen.
            let Some(plugin) = self.slots.replaced.chosen.get(&slot).cloned() else {
                self.take_mounted(slot, cx);
                continue;
            };
            if slot == Slot::Chat && !self.chat_shown(cx) {
                self.take_mounted(slot, cx);
                continue;
            }
            if let Err(reason) = self.fill(slot, &plugin, window, cx) {
                self.fall_back(slot, &reason, window, cx);
            }
        }
    }

    fn fill(
        &mut self,
        slot: Slot,
        plugin: &PluginId,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Result<(), Lost> {
        let panel = kg_plugins::contributions(cx)
            .ok()
            .and_then(|list| list.into_iter().find(|(id, _)| id == plugin))
            .and_then(|(_, ui)| ui.replacement(slot).cloned())
            .ok_or(Lost::Unoffered)?;
        let host = PluginHost::global(cx);
        if let Some(error) = host
            .read(cx)
            .status()
            .into_iter()
            .find(|status| &status.id == plugin)
            .and_then(|status| status.error.clone())
        {
            return Err(Lost::Stopped(error));
        }
        if let Some(mounted) = self.slots.replaced.mounted.get(&slot)
            && mounted.contribution == panel.id
            && !host
                .read(cx)
                .mount_stale(plugin, mounted.generation, mounted.error.as_deref())
        {
            return Ok(());
        }
        let Some(declared) = surface::Declared::from(plugin.clone(), &panel) else {
            return Err(Lost::Unoffered);
        };
        let mounted = surface::mount(&declared, false, window, cx, None);
        if let Some(error) = &mounted.error {
            return Err(Lost::Page(first_line(error).to_owned()));
        }
        self.slots.replaced.mounted.insert(slot, mounted);
        Ok(())
    }

    fn fall_back(
        &mut self,
        slot: Slot,
        reason: &Lost,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(plugin) = self.slots.replaced.chosen.remove(&slot) else {
            return;
        };
        self.empty(slot, window, cx);
        let line = format!("The {} is back to built-in: {reason}", slot.name());
        if let Some(host) = PluginHost::try_global(cx)
            && host
                .read(cx)
                .status()
                .iter()
                .any(|status| status.id == plugin)
        {
            host.read(cx).report(&plugin, &line, cx);
        }
        self.note = Some(format!("{line} ({plugin})").into());
    }

    fn take_mounted(&mut self, slot: Slot, cx: &mut App) -> Option<surface::Slot> {
        let mounted = self.slots.replaced.mounted.remove(&slot)?;
        if mounted.web.is_some() {
            web_panel::forget(&mounted.id, cx);
        }
        Some(mounted)
    }

    fn empty(&mut self, slot: Slot, window: &mut Window, cx: &mut Context<Self>) {
        let held = self
            .take_mounted(slot, cx)
            .is_some_and(|mounted| mounted.focus.contains_focused(window, cx));
        self.slots.replaced.epoch += 1;
        let op = Op::Plugin(PluginOp::Use {
            slot,
            id: SlotChoice::Kagan,
            thread_id: None,
        });
        dispatch::logged(op, cx);
        if held {
            match self.screen.review() {
                Some(_) if slot == Slot::Review => self.focus_review(window, cx),
                _ => self.focus_work(window, cx),
            }
        }
        cx.notify();
    }

    pub(super) fn open_new_thread(
        &mut self,
        project: Option<ProjectId>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Result<(), String> {
        let project = match project {
            Some(project) => {
                let listed = self
                    .sidebar
                    .read(cx)
                    .listing
                    .projects
                    .iter()
                    .any(|item| item.id == project);
                if !listed {
                    return Err(format!("project {project} does not exist"));
                }
                project
            }
            None => self
                .default_new_thread_project(cx)
                .ok_or("Add a project first.")?,
        };
        self.start.clear_ask();
        self.show_start(project, window, cx);
        Ok(())
    }

    fn default_new_thread_project(&self, cx: &App) -> Option<ProjectId> {
        self.sidebar
            .read(cx)
            .chosen()
            .cloned()
            .or_else(|| {
                self.shown_thread(cx)
                    .and_then(|id| self.record(&id, cx).map(|thread| thread.project_id.clone()))
            })
            .or_else(|| {
                self.sidebar
                    .read(cx)
                    .listing
                    .projects
                    .first()
                    .map(|project| project.id.clone())
            })
    }

    pub(super) fn use_built_in_sidebar(
        &mut self,
        _: &UseBuiltInSidebar,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.slots.replaced.chosen.remove(&Slot::Threads);
        self.empty(Slot::Threads, window, cx);
    }

    pub(super) fn use_built_in_chat(
        &mut self,
        _: &UseBuiltInChat,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.slots.replaced.chosen.remove(&Slot::Chat);
        self.empty(Slot::Chat, window, cx);
    }

    fn chat_shown(&self, cx: &App) -> bool {
        self.shown_thread(cx).is_some_and(|id| {
            self.record(&id, cx)
                .is_some_and(|thread| thread.link == Link::Acp)
        })
    }

    pub(super) fn wake_chat_plugin(&self, cx: &mut App) {
        // A chat plugin wakes only while its view is mounted, which a terminal thread takes away.
        if !self.slots.replaced.mounted.contains_key(&Slot::Chat) {
            return;
        }
        if let (Some(plugin), Some(host)) = (
            self.slots.replaced.chosen.get(&Slot::Chat),
            HostUi::global(cx),
        ) {
            let plugin = plugin.clone();
            host.update(cx, |host, _| host.wake(&plugin));
        }
    }

    pub(super) fn use_built_in_review(
        &mut self,
        _: &UseBuiltInReview,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.slots.replaced.chosen.remove(&Slot::Review);
        self.empty(Slot::Review, window, cx);
    }

    // After a rebuild, a deferred check puts the built-in back when the page failed to load.
    pub(super) fn replaced_body(
        &self,
        slot: Slot,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let mounted = self
            .slots
            .replaced
            .mounted
            .get(&slot)
            .filter(|mounted| mounted.web.is_some())?;
        let content = web_panel::body(mounted, window, cx);
        if web_panel::failed(&mounted.id, cx).is_some() {
            let kagan = cx.entity().downgrade();
            window.defer(cx, move |window, cx| {
                _ = kagan.update(cx, |this, cx| this.check_page(slot, window, cx));
            });
        }
        let strip = matches!(slot, Slot::Chat | Slot::Review)
            .then(|| self.approval_strip(window, cx))
            .flatten();
        Some(
            v_flex()
                .id(ElementId::Name(frame_id(slot).into()))
                .ui_container()
                .flex_1()
                .size_full()
                .min_h_0()
                .min_w_0()
                .overflow_hidden()
                .children(strip)
                .child(
                    div()
                        .flex_1()
                        .min_h_0()
                        .min_w_0()
                        .track_focus(&mounted.focus)
                        .child(content),
                )
                .into_any_element(),
        )
    }

    fn check_page(&mut self, slot: Slot, window: &mut Window, cx: &mut Context<Self>) {
        let Some(id) = self
            .slots
            .replaced
            .mounted
            .get(&slot)
            .filter(|mounted| mounted.web.is_some())
            .map(|mounted| mounted.id.clone())
        else {
            return;
        };
        if let Some(reason) = web_panel::failed(&id, cx) {
            self.fall_back(
                slot,
                &Lost::Page(first_line(&reason).to_owned()),
                window,
                cx,
            );
        }
    }

    pub(super) fn deliver_review(&mut self, cx: &mut App) {
        let (Some(plugin), Some(review)) = (
            self.slots.replaced.chosen.get(&Slot::Review),
            self.screen.review(),
        ) else {
            return;
        };
        let props = json!({
            "threadId": review.thread,
            "scope": review.scope,
            "path": review.path,
        });
        let next = Some((plugin.clone(), props.clone()));
        if self.slots.replaced.delivered == next {
            return;
        }
        self.slots.replaced.delivered = next;
        if let Some(host) = HostUi::global(cx) {
            let (plugin, window) = (plugin.clone(), self.window.window_id());
            host.update(cx, |host, _| host.deliver(window, &plugin, props));
        }
    }

    pub(super) fn wake_threads_plugin(&self, cx: &mut App) {
        if let (Some(plugin), Some(host)) = (
            self.slots.replaced.chosen.get(&Slot::Threads),
            HostUi::global(cx),
        ) {
            let plugin = plugin.clone();
            host.update(cx, |host, _| host.wake(&plugin));
        }
    }

    pub(super) fn plugin_comment(
        &mut self,
        plugin: &PluginId,
        comment: &ReviewComment,
        window: WindowId,
        cx: &mut Context<Self>,
    ) -> Option<Result<(), String>> {
        if !HostUi::global(cx).is_some_and(|host| host.read(cx).targets(window)) {
            return None;
        }
        Some(self.save_comment(plugin, comment, cx))
    }

    fn save_comment(
        &mut self,
        plugin: &PluginId,
        comment: &ReviewComment,
        cx: &mut Context<Self>,
    ) -> Result<(), String> {
        let review = self
            .screen
            .review()
            .filter(|_| {
                self.slots.replaced.chosen.get(&Slot::Review) == Some(plugin)
                    && self.slots.replaced.mounted.contains_key(&Slot::Review)
            })
            .ok_or_else(|| format!("{plugin} does not draw the review on screen"))?;
        if comment.text.len() > MAX_COMMENT {
            return Err(format!("a comment holds at most {MAX_COMMENT} bytes"));
        }
        if !self
            .changes
            .files(review.repo.as_deref())
            .iter()
            .any(|file| file.path == comment.path)
        {
            return Err(format!(
                "{} is not a changed file in this review",
                comment.path
            ));
        }
        let note = DiffNote {
            scope: review.scope,
            rev: (review.scope == DiffScope::Commit).then(|| "HEAD".to_owned()),
            path: comment.path.clone(),
            side: comment.side,
            start: comment.start,
            end: comment.end,
            text: comment.text.trim().to_owned(),
        };
        let thread = review.thread.clone();
        self.review_drafts.save(&thread, note);
        cx.notify();
        Ok(())
    }
}

// Why a slot went back to the built-in. The text goes to the plugin log and the window.
enum Lost {
    Unoffered,
    Stopped(String),
    Page(String),
}

impl std::fmt::Display for Lost {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Unoffered => write!(f, "the plugin is off, removed, or no longer offers it"),
            Self::Stopped(error) => write!(f, "the plugin stopped: {error}"),
            Self::Page(error) => write!(f, "its page did not load: {error}"),
        }
    }
}

fn first_line(text: &str) -> &str {
    text.lines().next().unwrap_or_default()
}
