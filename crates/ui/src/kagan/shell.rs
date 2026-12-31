use crate::kagan::actions::{TITLE, ToggleRightSidebar, ToggleSidebar};
use crate::kagan::right::state::DOOR_CONTEXT;
use crate::kagan::sidebar::state::{ActivateRow, EnterRow};
pub(super) mod ground;
use crate::kagan::shell::ground::{corner_masks, page_ground};
use gpui::prelude::FluentBuilder as _;
use gpui::{
    AnyElement, App, Context, FontWeight, Hsla, InteractiveElement as _, IntoElement,
    ParentElement as _, Role, SharedString, StatefulInteractiveElement as _, Styled as _, Window,
    div, px,
};
use kg_domain::{Thread, ThreadNotify};
use kg_kit::component::ActiveTheme as _;
use kg_kit::component::{Icon, IconName, Sizable as _, h_flex, v_flex};

use super::Kagan;
use crate::design::geometry::shell::{HEADER_PLACE_MIN_W, HEADER_TITLE_MIN_W};
use crate::design::{self, SpaceScale as _, TypeScale as _, radius, space, text_width};
use crate::kagan::screen::state::Center;
use crate::kagan::screen::state::Shown;
use crate::theme::SpaceStep;
use crate::ui_observe::UiObserveExt as _;
use crate::ui_registry::Facts;

impl Kagan {
    pub(super) fn page_header(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        self.header_first = None;
        let id = match self.screen.current() {
            Center::Work(Shown::Thread(view)) => Some(view.read(cx).thread().clone()),
            Center::Work(Shown::Chat(view)) => Some(view.read(cx).thread().clone()),
            _ => None,
        };
        let thread = id
            .and_then(|id| self.record(&id, cx))
            .filter(|_| self.thread_visible(cx));
        let heading = self.heading(thread.as_ref(), window, cx);
        if let Some(thread) = thread.as_ref() {
            let first = if thread.archived_at.is_some() {
                crate::design::tab_stop(window, cx, "restore-focus")
            } else {
                crate::design::tab_stop(window, cx, "thread-actions-focus")
            };
            self.header_first = Some(first);
        }
        let controls = thread
            .as_ref()
            .map(|thread| self.thread_controls(thread, window, cx));
        let (left, right) = self.header_padding(window, cx);
        h_flex()
            .id("page-header")
            .track_focus(&self.header_group)
            .ui_container()
            .flex_none()
            .w_full()
            .items_center()
            .gap_sm(cx)
            .pl(px(left))
            .pr(px(right))
            .h(px(design::fixed::HEADER_HEIGHT))
            .child(heading)
            .child(
                div()
                    .id("header-actions")
                    .flex()
                    .items_center()
                    .gap(px(space(SpaceStep::Sm, cx)))
                    .children(controls)
                    .ui_observe_as(Facts {
                        role: Role::Group,
                        ..Facts::button("Header actions")
                    }),
            )
            .into_any_element()
    }

    fn heading(
        &self,
        thread: Option<&Thread>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let project = thread
            .and_then(|thread| self.sidebar.read(cx).project(&thread.project_id))
            .map(|project| project.name.clone());
        let renaming = self.title.rename.is_some();
        // A chat names its branch under the box, so the header does not say it a second time.
        let words = if matches!(self.screen.current(), Center::Work(Shown::Chat(_))) {
            None
        } else {
            thread
                .and_then(|thread| super::place::of(thread, cx))
                .map(|place| place.words())
        };
        let place = match (project, words) {
            (Some(project), Some(words)) => Some(format!("{project} · {words}")),
            (project, words) => project.or(words),
        };
        let family = cx.theme().font_family.clone();
        let title_min = thread.map_or(0., |thread| {
            let size = crate::theme::type_body(cx);
            let words = text_width(&thread.title, &family, size, FontWeight::SEMIBOLD, window);
            let bell = if thread.notify == ThreadNotify::Muted {
                space(SpaceStep::Xs, cx) + design::fixed::MARK_SLOT
            } else {
                0.
            };
            words.min(HEADER_TITLE_MIN_W) + bell
        });
        let place_min = place.as_ref().map_or(0., |place| {
            let size = crate::theme::type_caption(cx);
            text_width(place, &family, size, FontWeight::NORMAL, window).min(HEADER_PLACE_MIN_W)
        });
        h_flex()
            .id("thread-heading")
            .ui_container()
            .flex_1()
            .min_w_0()
            .items_center()
            .gap_sm(cx)
            .children(super::remote::host_badge(cx))
            .when_some(thread, |row, thread| {
                // The field takes the row while it is open; otherwise the title and project shrink
                // together, and a minimum wider than a short name would leave a gap beside it.
                row.child(
                    div()
                        .when(renaming, |room| room.flex_1().min_w(px(HEADER_TITLE_MIN_W)))
                        .when(!renaming, |room| {
                            room.flex_initial().min_w(px(title_min)).max_w_full()
                        })
                        .child(self.title_line(thread, cx)),
                )
            })
            .when_some(place, |row, place| {
                row.child(
                    div()
                        .id("thread-place")
                        .ui_observe_as(Facts::label("Place", place.clone()))
                        .flex_initial()
                        .min_w(px(place_min))
                        .max_w(px(crate::design::fixed::HEADER_PROJECT))
                        .text_ellipsis()
                        .type_caption(cx)
                        .text_color(cx.theme().muted_foreground)
                        .child(place),
                )
            })
            .into_any_element()
    }

    fn header_padding(&self, window: &mut Window, cx: &App) -> (f32, f32) {
        let inset = design::fixed::PAGE_INSET + space(SpaceStep::Md, cx);
        let reserved = design::fixed::ICON_SLOT + space(SpaceStep::Sm, cx);
        let spine = design::fixed::PAGE_INSET + space(SpaceStep::Sm, cx);
        let left = if self.panes.left {
            spine
        } else if cfg!(target_os = "macos") {
            crate::theme::TRAFFIC_LIGHT_INSET + reserved
        } else {
            inset + reserved
        };
        let right = if self.panes.right {
            spine
        } else {
            inset + self.header_right_reserved(window, cx)
        };
        (left, right)
    }

    fn header_right_reserved(&self, window: &mut Window, cx: &App) -> f32 {
        let reserved = design::fixed::ICON_SLOT + space(SpaceStep::Sm, cx);
        let counted = Self::drawer_door_count(
            self.changed_files(cx),
            self.right_drawn(),
            self.pane_count(cx),
            cx,
        );
        let Some((line, ..)) = counted else {
            return reserved;
        };
        let family = cx.theme().font_family.clone();
        let size = crate::theme::type_caption(cx);
        design::fixed::ICON_SLOT
            + design::fixed::GAP_ICON
            + text_width(&line, &family, size, FontWeight::NORMAL, window)
            + space(SpaceStep::Sm, cx)
    }

    pub(super) fn window_toggles(&mut self, cx: &mut Context<Self>) -> AnyElement {
        let full = self.full_screen();
        let changed = self.changed_files(cx);
        let inset = px(design::fixed::PAGE_INSET + space(SpaceStep::Md, cx));
        let left = (!full).then(|| self.left_toggle(self.in_settings(), cx));
        div()
            .id("window-toggles")
            .absolute()
            .left_0()
            .right_0()
            .top(px(if full { 0. } else { design::fixed::PAGE_INSET }))
            .h(px(design::fixed::HEADER_HEIGHT))
            .pl(px(if cfg!(target_os = "macos") {
                crate::theme::TRAFFIC_LIGHT_INSET
            } else {
                design::fixed::PAGE_INSET + space(SpaceStep::Md, cx)
            }))
            .pr(inset)
            .flex()
            .items_center()
            .children(left)
            .child(div().flex_1())
            .child(self.drawer_door(changed, cx))
            .into_any_element()
    }

    fn left_toggle(&self, disabled: bool, cx: &mut Context<Self>) -> AnyElement {
        let open = self.panes.left;
        let focus = self.sidebar.read(cx).show_list_focus();
        let label = if open { "Hide list" } else { "Show list" };
        let icon = if open {
            IconName::PanelLeft
        } else {
            IconName::PanelLeftOpen
        };
        let tip = if disabled {
            "Settings hides the list. Close Settings to see it.".to_owned()
        } else {
            crate::kagan::controls::tip(label, &ToggleSidebar, cx)
        };
        let mut door = div()
            .id("left-sidebar-toggle")
            .occlude()
            .key_context("SidebarRow")
            .ui_observe_as(Facts {
                value: Some(if open { "shown" } else { "hidden" }.into()),
                disabled,
                selected: Some(open),
                focus: Some(focus.clone()),
                hint: Some(tip.clone().into()),
                ..Facts::button(label)
            });
        if !disabled {
            door = door
                .on_action(cx.listener(|_, _: &ActivateRow, window, cx| {
                    window.dispatch_action(Box::new(ToggleSidebar), cx);
                }))
                .on_action(cx.listener(|_, _: &EnterRow, window, cx| {
                    window.dispatch_action(Box::new(ToggleSidebar), cx);
                }))
                .on_click(cx.listener(|_, _, window, cx| {
                    window.dispatch_action(Box::new(ToggleSidebar), cx);
                }));
        }
        door.child(
            div()
                .when(disabled, |button| button.opacity(crate::design::FAINT))
                .child(
                    design::IconButton::new("left-sidebar-toggle-button", icon, label)
                        .tooltip(tip.clone())
                        .when(open, design::IconButton::selected)
                        .when(disabled, |button| button.disabled(tip))
                        .focus(&focus),
                ),
        )
        .into_any_element()
    }

    pub(in crate::kagan) fn changed_files(&self, cx: &App) -> usize {
        if !self.thread_visible(cx) || self.changes.thread() != self.shown_thread(cx).as_ref() {
            return 0;
        }
        self.changes.total_files()
    }

    fn drawer_door_count(
        changed: usize,
        open: bool,
        waiting: usize,
        cx: &App,
    ) -> Option<(String, Hsla, &'static str, &'static str)> {
        if open {
            None
        } else if waiting > 0 {
            Some((
                format!("{waiting} waiting"),
                crate::theme::Tone::Needs.color(cx),
                "right-sidebar-waiting",
                "Waiting questions",
            ))
        } else if changed > 0 {
            Some((
                format!("{changed} changed"),
                cx.theme().muted_foreground,
                "right-sidebar-changes",
                "Changed files",
            ))
        } else {
            None
        }
    }

    pub(in crate::kagan) fn drawer_door(
        &self,
        changed: usize,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let open = self.right_drawn();
        let waiting = self.pane_count(cx);
        // The door is on every page, so a page with nothing behind it says why in its tooltip
        // rather than hiding the control the person looks for.
        let nothing = !open && !self.has_right_content(cx);
        let disabled = self.in_settings() || nothing;
        let counted = Self::drawer_door_count(changed, open, waiting, cx);
        let name: SharedString = if open {
            "Hide panels".into()
        } else {
            "Show panels".into()
        };
        let value: SharedString = match (&counted, open) {
            (_, true) => "shown".into(),
            (Some((line, ..)), false) => format!("hidden, {line}").into(),
            (None, false) => "hidden".into(),
        };
        let tip: String = if self.in_settings() {
            "Settings hides the panels. Close Settings to see them.".into()
        } else if nothing {
            "Panels belong to a thread. Open one to see its changes and questions.".into()
        } else if open {
            crate::kagan::controls::tip("Hide panels", &ToggleRightSidebar, cx)
        } else if waiting > 0 {
            format!(
                "A question waits for you. {}.",
                crate::kagan::controls::tip("Show panels", &ToggleRightSidebar, cx)
            )
        } else if changed > 0 {
            format!(
                "This thread has changed files. {}.",
                crate::kagan::controls::tip("Show panels", &ToggleRightSidebar, cx)
            )
        } else {
            crate::kagan::controls::tip("Panels", &ToggleRightSidebar, cx)
        };
        let facts = Facts {
            role: Role::Button,
            name,
            value: Some(value),
            disabled,
            selected: Some(open),
            focus: Some(self.right.toggle_focus.clone()),
            hint: Some(tip.clone().into()),
        };
        let toggle = cx.listener(|this, _: &gpui::ClickEvent, window, cx| {
            this.toggle_right(&ToggleRightSidebar, window, cx);
        });
        let button = design::IconButton::new(
            "right-sidebar-toggle-button",
            IconName::PanelRight,
            "Panels",
        )
        .tooltip(tip.clone())
        .focus(&self.right.toggle_focus)
        .when(open, design::IconButton::selected)
        .when(disabled, |button| button.disabled(tip))
        .on_click(toggle);
        let button = div()
            .when(disabled, |door| door.opacity(crate::design::FAINT))
            .child(button)
            .into_any_element();
        let content = match counted {
            Some((line, tone, id, label)) => h_flex()
                .gap(px(design::fixed::GAP_ICON))
                .items_center()
                .child(button)
                .child(
                    div()
                        .id(id)
                        .ui_observe_as(Facts::label(label, line.clone()))
                        .type_caption(cx)
                        .text_color(tone)
                        .when(!disabled, |el| {
                            el.on_mouse_down(gpui::MouseButton::Left, |_, window, _| {
                                window.prevent_default();
                            })
                            .on_click(cx.listener(
                                |this, _: &gpui::ClickEvent, window, cx| {
                                    this.toggle_right(&ToggleRightSidebar, window, cx);
                                },
                            ))
                        })
                        .child(line),
                )
                .into_any_element(),
            None => button,
        };
        div()
            .id("right-sidebar-toggle")
            .occlude()
            .ui_observe_as(facts)
            .flex_shrink_0()
            .key_context(DOOR_CONTEXT)
            .on_action(cx.listener(|this, _: &ToggleRightSidebar, window, cx| {
                cx.stop_propagation();
                this.toggle_right(&ToggleRightSidebar, window, cx);
            }))
            .child(content)
            .into_any_element()
    }

    pub(super) fn sync_window_title(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let thread = self
            .thread_visible(cx)
            .then(|| self.shown_thread(cx))
            .flatten()
            .and_then(|id| self.record(&id, cx));
        let project = thread
            .as_ref()
            .and_then(|thread| self.sidebar.read(cx).project(&thread.project_id))
            .map(|project| project.name.clone());
        let title = thread.as_ref().map_or_else(
            || TITLE.to_owned(),
            |thread| {
                project.as_ref().map_or_else(
                    || thread.title.clone(),
                    |project| format!("{} — {project}", thread.title),
                )
            },
        );
        let title = match crate::HostClient::global(cx).remote_alias() {
            Some(alias) => format!("{title} — {alias} (remote)"),
            None => title,
        };
        if self.window_title != title {
            window.set_window_title(&title);
            self.window_title = title;
        }
    }

    pub(super) fn needs_banner(&self, cx: &App) -> Option<AnyElement> {
        let shown = self.shown_thread(cx);
        let questions = self.questions.read(cx);
        let mut threads: Vec<_> = self
            .listed(cx)
            .filter(|thread| Some(&thread.id) != shown.as_ref())
            .filter(|thread| questions.needs_you(thread))
            .collect();
        threads.sort_by(|left, right| {
            (left.latest_attention_at, &left.id).cmp(&(right.latest_attention_at, &right.id))
        });
        let count = threads.len();
        let next = threads.first()?.title.clone();
        // One waiting thread that is already in view is its own banner; only a row scrolled out
        // of sight, or two or more waiting, needs the line.
        if count == 1 {
            let row = crate::kagan::sidebar::state::thread_row(&threads[0].id);
            if self.sidebar.read(cx).row_in_view(&row, cx) == Some(true) {
                return None;
            }
        }
        let line = if count == 1 {
            next
        } else {
            format!("{count} need you")
        };
        let keys = super::controls::bound_keys(&super::navigation::NextThreadNeedingYou, cx);
        let hint = (!keys.is_empty())
            .then(|| format!("Go to the next thread that needs you ({keys})").into());
        let amber = crate::theme::Tone::Needs.color(cx);
        Some(
            h_flex()
                .id("activity-needs")
                .w_full()
                .flex_none()
                .mb(px(space(SpaceStep::Sm, cx)))
                .px(px(space(SpaceStep::Sm, cx)))
                .h(px(crate::theme::row_height(cx)))
                .gap(px(space(SpaceStep::Sm, cx)))
                .items_center()
                .rounded(px(radius(cx)))
                .border_1()
                .border_color(amber.alpha(0.35))
                .bg(amber.alpha(0.10))
                .text_color(cx.theme().foreground)
                .on_click(|_, window, cx| {
                    window.dispatch_action(Box::new(super::navigation::NextThreadNeedingYou), cx);
                })
                .ui_observe_as(Facts {
                    role: Role::Button,
                    name: "Needs you".into(),
                    value: Some(count.to_string().into()),
                    disabled: false,
                    selected: None,
                    focus: None,
                    hint,
                })
                .child(
                    div()
                        .flex_none()
                        .size(px(crate::design::fixed::MARK_SLOT))
                        .rounded_full()
                        .border_1()
                        .border_color(amber),
                )
                .child(
                    div()
                        .id("needs-banner-line")
                        .ui_observe_as(Facts::label(line.clone(), line.clone()))
                        .flex_1()
                        .min_w_0()
                        .text_ellipsis()
                        .type_body(cx)
                        .child(line),
                )
                .when(!keys.is_empty(), |row| {
                    let hint = format!("Next {keys}");
                    row.child(
                        div()
                            .id("needs-key")
                            .ui_observe_as(Facts::label("Next thread", hint.clone()))
                            .flex_none()
                            .type_caption(cx)
                            .text_color(cx.theme().muted_foreground)
                            .child(hint),
                    )
                })
                .child(
                    div()
                        .flex_none()
                        .text_color(cx.theme().muted_foreground)
                        .child(Icon::new(IconName::ChevronRight).small()),
                )
                .into_any_element(),
        )
    }

    pub(super) fn drawer(&mut self, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        self.drawer_column("RightDrawer", window, cx)
    }

    pub(in crate::kagan) fn drawer_column(
        &mut self,
        context: &'static str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let inset = space(SpaceStep::Sm, cx);
        div()
            .id("page-drawer")
            .ui_container()
            .key_context(context)
            .w_full()
            .h_full()
            .min_h_0()
            .pt(px(inset + crate::design::fixed::HEADER_HEIGHT))
            .pr(px(inset))
            .pb(px(inset))
            .child(
                div()
                    .id("page-drawer-column")
                    .ui_container()
                    .w_full()
                    .h_full()
                    .min_h_0()
                    .child(super::right::render(self, window, cx)),
            )
            .into_any_element()
    }

    pub(super) fn drag_strip(_cx: &mut Context<Self>) -> impl IntoElement {
        div()
            .id("window-drag")
            .absolute()
            .top_0()
            .left_0()
            .right_0()
            .h(px(crate::design::fixed::HEADER_HEIGHT))
            .window_control_area(gpui::WindowControlArea::Drag)
            .ui_container()
    }
}

pub(super) fn page_frame(header: AnyElement, work: AnyElement, cx: &App) -> AnyElement {
    let inset = px(space(SpaceStep::Sm, cx));
    let surface = div()
        .id("page-surface")
        .ui_container()
        .size_full()
        .min_h_0()
        .bg(page_ground(cx))
        .rounded(px(radius(cx)))
        .border_1()
        .border_color(cx.theme().border)
        .child(work)
        // A rounded clip hides the scene's quads from a screenshot; four masks carve
        // the corners instead, so the work never paints past the page's radius.
        .child(corner_masks("page-corners", cx));
    v_flex()
        .id("page")
        .ui_container()
        .flex_1()
        .min_w_0()
        .h_full()
        .min_h_0()
        .pt(inset)
        .child(
            div()
                .id("page-strip")
                .ui_container()
                .flex_none()
                .w_full()
                .h(px(crate::design::fixed::HEADER_HEIGHT))
                .child(header),
        )
        .child(div().flex_1().min_h_0().px(inset).pb(inset).child(surface))
        .into_any_element()
}
