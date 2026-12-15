use gpui_kit::component::ActiveTheme as _;
use gpui_kit::component::input::InputEvent;
use gpui_kit::component::popover::Popover;
use gpui_kit::component::{Icon, IconName, Sizable as _, h_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    Anchor, AnyElement, Context, InteractiveElement as _, IntoElement, KeyDownEvent,
    ParentElement as _, SharedString, Styled as _, Subscription, WeakEntity, Window, div, px,
};
use kg_domain::ProjectId;

use crate::design::{self, popover::PopoverTrigger};
use crate::kagan::controls::reported;
use crate::kagan::project_picker::{self, ProjectPicker};
use crate::kagan::search::CardAction;
use crate::kagan::{Kagan, Shown};
use crate::theme::{SpaceStep, radius, space};
use crate::ui_observe::UiObserveExt as _;
use crate::ui_registry::Facts;

impl Kagan {
    pub(super) fn project_control(&self, name: &str, cx: &mut Context<Self>) -> AnyElement {
        let Some(focus) = self.start.project_focus.clone() else {
            return div().into_any_element();
        };
        let open = self.start.project_picker.is_some();
        let starting = self.start.starting;
        let muted = cx.theme().muted_foreground;
        let ink = cx.theme().foreground;
        let hover = cx.theme().list_hover;
        let ring = cx.theme().ring;
        let shown: SharedString = format!("in {name}").into();
        let label = format!("Project: {name}");
        let opened = cx.weak_entity();
        let closed = cx.weak_entity();
        let content = cx.weak_entity();
        let trigger = h_flex()
            .id("start-project-button")
            .cursor_pointer()
            .min_w_0()
            .items_center()
            .gap(px(space(SpaceStep::Xs, cx)))
            .rounded(px(radius(cx)))
            .px(px(space(SpaceStep::Xs, cx)))
            .border_1()
            .border_color(gpui_kit::transparent_black())
            .track_focus(&focus)
            .focus_visible(move |line| line.border_color(ring))
            .when(open, move |line| line.bg(hover).text_color(ink))
            .when(!open, move |line| {
                line.text_color(muted)
                    .hover(move |line| line.bg(hover).text_color(ink))
            })
            .when(!starting, |line| {
                line.on_key_down(cx.listener(|this, event: &KeyDownEvent, window, cx| {
                    if matches!(event.keystroke.key.as_str(), "enter" | "space") {
                        this.toggle_project_picker(window, cx);
                        cx.stop_propagation();
                    }
                }))
            })
            .child(
                design::display_serif(cx)
                    .min_w_0()
                    .text_ellipsis()
                    .whitespace_nowrap()
                    .child(shown),
            )
            .child(Icon::new(IconName::ChevronDown).xsmall());
        let button = reported(
            "start-project",
            Facts {
                focus: Some(focus),
                disabled: starting,
                value: Some(name.to_owned().into()),
                ..Facts::button(label)
            },
            Popover::new("start-project-popover")
                .anchor(Anchor::TopCenter)
                .appearance(false)
                .open(open)
                .on_open_change(move |open, window, cx| {
                    if *open {
                        _ = opened.update(cx, |this, cx| this.open_project_picker(window, cx));
                    } else {
                        _ = closed.update(cx, |this, cx| this.close_project_picker(window, cx));
                    }
                })
                .trigger(PopoverTrigger(trigger))
                .content(move |_, window, cx| {
                    content
                        .update(cx, |this, cx| {
                            this.start
                                .project_picker
                                .as_ref()
                                .map(|picker| Self::project_card(picker, &content, window, cx))
                        })
                        .ok()
                        .flatten()
                        .unwrap_or_else(|| div().into_any_element())
                }),
        );
        div().min_w_0().child(button).into_any_element()
    }

    fn project_card(
        picker: &ProjectPicker,
        weak: &WeakEntity<Kagan>,
        window: &mut Window,
        cx: &mut Context<Kagan>,
    ) -> AnyElement {
        let rows = project_rows(picker, weak, cx);
        design::popover::card(
            "start-project-popover",
            design::popover::Width::At(design::popover::NARROW),
            cx,
        )
        .ui_container()
        .gap(px(space(SpaceStep::Sm, cx)))
        .capture_key_down(cx.listener(|this, event: &KeyDownEvent, window, cx| {
            match CardAction::from_key(event.keystroke.key.as_str()) {
                Some(CardAction::Step(delta)) => this.project_picker_step(delta, cx),
                Some(CardAction::Pick) => this.project_picker_pick(window, cx),
                Some(CardAction::Close) => {
                    this.close_project_picker(window, cx);
                }
                None => return,
            }
            cx.stop_propagation();
        }))
        .on_mouse_down_out(cx.listener(|this, _, window, cx| {
            this.close_project_picker(window, cx);
        }))
        .child(project_picker::search_field(&picker.card.input, window, cx))
        .child(rows)
        .into_any_element()
    }

    pub(in crate::kagan) fn project_picker_tab(cx: &mut Context<Self>) -> Subscription {
        let view = cx.entity().downgrade();
        cx.intercept_keystrokes(move |event, _, cx| {
            if event.keystroke.key.as_str() != "tab" {
                return;
            }
            let stepped = view
                .update(cx, |this, cx| {
                    if this.start.project_picker.is_none() {
                        return false;
                    }
                    let delta = if event.keystroke.modifiers.shift {
                        -1
                    } else {
                        1
                    };
                    this.project_picker_step(delta, cx);
                    true
                })
                .unwrap_or(false);
            if stepped {
                cx.stop_propagation();
            }
        })
    }

    pub(super) fn toggle_project_picker(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.start.starting {
            return;
        }
        if !self.close_project_picker(window, cx) {
            self.open_project_picker(window, cx);
        }
    }

    pub(super) fn open_project_picker(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.start.starting || self.start.project_picker.is_some() {
            return;
        }
        let Shown::Start(project) = self.screen.shown() else {
            return;
        };
        let current = project.clone();
        self.close_branch_menu(window, cx);
        if self.picker.read(cx).card_open() {
            self.picker
                .update(cx, |picker, cx| picker.close_list(window, cx));
        }
        let projects = self.sidebar.read(cx).listing.projects.clone();
        let picker = ProjectPicker::new(
            projects,
            current,
            window,
            cx,
            |this, event, window, cx| match event {
                InputEvent::Change => this.project_picker_search(cx),
                InputEvent::PressEnter { .. } => this.project_picker_pick(window, cx),
                InputEvent::Focus | InputEvent::Blur => {}
            },
        );
        picker.card.focus(window, cx);
        self.start.project_picker = Some(picker);
        cx.notify();
    }

    pub(super) fn close_project_picker(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        if self.start.project_picker.take().is_none() {
            return false;
        }
        if let Some(focus) = self.start.project_focus.clone() {
            window.focus(&focus, cx);
        }
        cx.notify();
        true
    }

    fn project_picker_search(&mut self, cx: &mut Context<Self>) {
        if let Some(picker) = &mut self.start.project_picker {
            picker.apply_query(cx);
        }
        cx.notify();
    }

    fn project_picker_step(&mut self, delta: isize, cx: &mut Context<Self>) {
        if let Some(picker) = &mut self.start.project_picker {
            picker.card.step(delta);
        }
        cx.notify();
    }

    fn project_picker_pick_at(
        &mut self,
        index: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Some(picker) = &mut self.start.project_picker {
            let last = picker.card.search.matches.len().saturating_sub(1);
            picker.card.search.cursor = index.min(last);
        }
        self.project_picker_pick(window, cx);
    }

    fn project_picker_pick(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(picker) = self.start.project_picker.as_ref() else {
            return;
        };
        let Some(project) = picker.selected() else {
            return;
        };
        let same = project == picker.current;
        self.start.project_picker = None;
        if !same {
            self.switch_start_project(project, window, cx);
        }
        if let Some(focus) = self.start.project_focus.clone() {
            window.focus(&focus, cx);
        }
        cx.notify();
    }

    fn switch_start_project(
        &mut self,
        project: ProjectId,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.start.follow_project();
        self.show_work(Shown::Start(project.clone()), window, cx);
        self.sidebar
            .update(cx, |sidebar, _| sidebar.choose(Some(project.clone())));
        self.picker.update(cx, |picker, cx| {
            picker.load(Some(project.clone()), window, cx);
        });
        self.load_branches(project, cx);
        self.tell_host(window, cx);
        cx.notify();
    }
}

fn project_rows(
    picker: &ProjectPicker,
    weak: &WeakEntity<Kagan>,
    cx: &mut Context<Kagan>,
) -> AnyElement {
    let cursor = picker.card.search.cursor;
    let mut rows: Vec<AnyElement> = picker
        .card
        .search
        .matches
        .iter()
        .enumerate()
        .map(|(index, _)| {
            let row_weak = weak.clone();
            project_picker::project_row(
                "start-project-pick",
                index,
                picker,
                index == cursor,
                cx,
                move |_, window, cx| {
                    _ = row_weak.update(cx, |this, cx| {
                        this.project_picker_pick_at(index, window, cx);
                    });
                },
            )
        })
        .collect();
    if rows.is_empty() {
        rows = vec![design::popover::empty_row(
            "start-project-empty",
            "Projects",
            project_picker::empty_text(&picker.card.search.query),
            cx,
        )];
    }
    project_picker::scrolled_list("start-project-rows", picker, rows, cx)
}
