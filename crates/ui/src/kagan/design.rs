use crate::kagan::design::state::{Page, Stop};
use gpui::prelude::FluentBuilder as _;
use gpui::{
    AnyElement, App, AppContext as _, Context, DismissEvent, FocusHandle, InteractiveElement as _,
    IntoElement, KeyBinding, ParentElement as _, Render, ScrollHandle,
    StatefulInteractiveElement as _, Styled as _, Window, actions, div, px,
};
use kg_kit::component::input::InputState;
use kg_kit::component::{ActiveTheme as _, IconName, h_flex, v_flex};
use specimens::{IconKind, Kind};

use super::Kagan;
use super::controls::control;
use super::focus_ring;
use super::screen::FocusReturn;
use crate::design::{self, Glyph as SealGlyph, SpaceScale as _, SpaceStep, TypeScale as _};
use crate::kagan::screen::state::Center;
use crate::theme::Tone;
use crate::ui_observe::UiObserveExt as _;
use crate::ui_registry::Facts;

mod controls;
mod gallery;
mod meridian;
mod specimens;
pub(super) mod state;

actions!(design, [Close, NextControl, PreviousControl]);

const CONTEXT: &str = "DesignPage";
const CLOSE_ID: &str = "design-close";
const DISABLED_REASON: &str = "Unavailable until a thread is chosen.";
const FORM_STOP: usize = 5;
const MENU_STOP: usize = 6;
const ICON_STOP: usize = 7;

pub(in crate::kagan) fn bindings() -> Vec<KeyBinding> {
    vec![
        KeyBinding::new("escape", Close, Some(CONTEXT)),
        KeyBinding::new("tab", NextControl, Some(CONTEXT)),
        KeyBinding::new("shift-tab", PreviousControl, Some(CONTEXT)),
    ]
}

impl Page {
    pub(in crate::kagan) fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        let mut stops = vec![Stop {
            focus: cx.focus_handle().tab_stop(true),
            reveal: None,
        }];
        stops.extend(Kind::ALL.into_iter().map(|kind| Stop {
            focus: cx.focus_handle().tab_stop(true),
            reveal: Some(kind.normal_id()),
        }));
        for id in ["design-button-form", "design-button-menu"] {
            stops.push(Stop {
                focus: cx.focus_handle().tab_stop(true),
                reveal: Some(id.to_owned()),
            });
        }
        stops.extend(IconKind::ALL.into_iter().map(|kind| Stop {
            focus: cx.focus_handle().tab_stop(true),
            reveal: Some(kind.normal_id()),
        }));
        Self {
            scroll: ScrollHandle::new(),
            field: cx
                .new(|cx| InputState::new(window, cx).placeholder("Name this thread (optional)")),
            error_field: cx.new(|cx| InputState::new(window, cx).placeholder("claude")),
            search: cx.new(|cx| InputState::new(window, cx).placeholder("Search settings")),
            stops,
        }
    }

    pub(in crate::kagan) fn focus(&self) -> FocusHandle {
        self.stops[0].focus.clone()
    }

    fn step(&mut self, next: bool, window: &mut Window, cx: &mut Context<Self>) {
        let handles: Vec<FocusHandle> = self.stops.iter().map(|stop| stop.focus.clone()).collect();
        if let Some(target) = focus_ring::step(&handles, !next, window, cx)
            && let Some(name) = &self.stops[target].reveal
        {
            focus_ring::reveal_id(&self.scroll, name, window, SpaceStep::Xl, cx);
        }
    }

    fn header(&self, cx: &mut Context<Self>) -> AnyElement {
        let (theme, mode, density) = design::theme_summary(cx);
        design::PageHeader::new("design-title", "Design")
            .subtitle(format!("{theme} · {mode} · {density} density"))
            .close(design::PageClose::action(
                CLOSE_ID,
                self.stops[0].focus.clone(),
                Close,
            ))
            .into_any_element()
    }
}

fn specimen_rows(
    id: &'static str,
    title: &'static str,
    rows: impl IntoIterator<Item = (String, Facts, AnyElement)>,
    cx: &App,
) -> AnyElement {
    let children = rows
        .into_iter()
        .map(|(row_id, facts, body)| control(row_id, facts, body).into_any_element());
    section(id, title, v_flex().gap_sm(cx).children(children), cx)
}

fn swatch_grid(
    id: &'static str,
    title: &'static str,
    wide_gap: bool,
    items: impl IntoIterator<Item = AnyElement>,
    cx: &App,
) -> AnyElement {
    let grid = h_flex().flex_wrap();
    let grid = if wide_gap {
        grid.gap_xl(cx)
    } else {
        grid.gap_sm(cx)
    };
    section(id, title, grid.children(items), cx)
}

fn state_matrix(
    id: &'static str,
    title: &'static str,
    rows: impl IntoIterator<Item = (String, Vec<AnyElement>)>,
    cx: &App,
) -> AnyElement {
    let children = rows.into_iter().map(|(label, controls)| {
        h_flex()
            .min_h_row(cx)
            .items_center()
            .gap_sm(cx)
            .child(sample_label(cx, &label))
            .children(controls)
    });
    section(id, title, v_flex().gap_sm(cx).children(children), cx)
}

fn labeled_row(
    label: &str,
    width: f32,
    sample: impl IntoElement,
    value: Option<String>,
    cx: &App,
) -> AnyElement {
    h_flex()
        .min_h_row(cx)
        .items_center()
        .gap_sm(cx)
        .child(sample_label_at(cx, label, width))
        .child(sample)
        .when_some(value, |row, value| {
            row.child(div().type_caption(cx).child(value))
        })
        .into_any_element()
}

fn sample_row(
    name: &str,
    title: &str,
    selected: bool,
    focused: bool,
    hovered: bool,
    cx: &mut App,
) -> AnyElement {
    let id = format!("design-row-{name}");
    design::Row::new(
        id.clone(),
        div().min_w_0().text_ellipsis().child(title.to_owned()),
    )
    .leading(
        design::Seal::new(
            name,
            Tone::Idle,
            SealGlyph::Agent("agents/claude.svg"),
            "Claude Code",
        )
        .build(cx),
    )
    .trailing(
        design::IconButton::new(format!("{id}-action"), IconName::Ellipsis, "Thread actions")
            .skip_tab(),
    )
    .selected(selected)
    .focused(focused)
    .hovered(hovered)
    .build(cx)
    .into_any_element()
}

fn sample_label(cx: &App, name: &str) -> AnyElement {
    sample_label_at(cx, name, design::FORM_LABEL)
}

fn sample_label_at(cx: &App, name: &str, width: f32) -> AnyElement {
    div()
        .type_caption(cx)
        .w(px(width))
        .text_color(cx.theme().muted_foreground)
        .child(name.to_owned())
        .into_any_element()
}

fn section(id: &'static str, title: &'static str, body: impl IntoElement, cx: &App) -> AnyElement {
    v_flex()
        .id(id)
        .gap_sm(cx)
        .child(
            div()
                .type_caption(cx)
                .text_color(cx.theme().muted_foreground)
                .child(title),
        )
        .child(body)
        .into_any_element()
}

impl Render for Page {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let body = v_flex()
            .gap_xl(cx)
            .child(Self::type_section(cx))
            .child(Self::prose_section(cx))
            .child(Self::space_section(cx))
            .child(Self::radius_section(cx))
            .child(Self::palette_section(cx))
            .child(Self::alpha_section(cx))
            .child(self.buttons_section(cx))
            .child(Self::rows_section(cx))
            .child(self.field_section(window, cx))
            .child(self.icon_buttons_section(cx))
            .child(Self::marks_section(cx))
            .child(Self::keycaps_section(cx))
            .child(Self::diamonds_section(cx))
            .child(Self::meridian_section(cx))
            .child(Self::choice_section(window, cx))
            .child(Self::components_section(cx))
            .child(Self::overlays_section(cx))
            .child(Self::activity_section(window, cx))
            .child(Self::note_section(cx))
            .child(Self::tokens_section(cx));
        v_flex()
            .id("design-page")
            .ui_container()
            .key_context(CONTEXT)
            .on_action(cx.listener(|_, _: &Close, _, cx| cx.emit(DismissEvent)))
            .on_action(cx.listener(|this, _: &NextControl, window, cx| {
                this.step(true, window, cx);
            }))
            .on_action(cx.listener(|this, _: &PreviousControl, window, cx| {
                this.step(false, window, cx);
            }))
            .size_full()
            .min_h_0()
            .p_xl(cx)
            .gap_xl(cx)
            .child(self.header(cx))
            .child(self.scroll_region(body.into_any_element(), cx))
    }
}

impl Page {
    fn scroll_region(&self, body: AnyElement, cx: &mut Context<Self>) -> AnyElement {
        let offset = self.scroll.offset().y;
        let above = offset < px(0.);
        let below = offset > -self.scroll.max_offset().y + px(crate::design::fixed::SCROLL_EDGE);
        let fade = |edge: design::popover::Edge, id: &'static str| {
            let fill = cx.theme().background;
            let layer = div()
                .id(id)
                .ui_container()
                .absolute()
                .left_0()
                .right_0()
                .child(design::popover::fade_on(edge, fill, cx));
            match edge {
                design::popover::Edge::Top => layer.top_0(),
                design::popover::Edge::Bottom => layer.bottom_0(),
            }
            .into_any_element()
        };
        div()
            .relative()
            .flex_1()
            .min_h_0()
            .child(
                div()
                    .id("design-scroll")
                    .ui_container()
                    .size_full()
                    .overflow_y_scroll()
                    .track_scroll(&self.scroll)
                    .child(body),
            )
            .when(above, |region| {
                region.child(fade(design::popover::Edge::Top, "design-scroll-top-fade"))
            })
            .when(below, |region| {
                region.child(fade(
                    design::popover::Edge::Bottom,
                    "design-scroll-bottom-fade",
                ))
            })
            .into_any_element()
    }
}

impl Kagan {
    pub(super) fn open_design(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !matches!(self.screen.current(), Center::Design { .. }) {
            self.screen.remember_center(window, cx);
        }
        self.cancel_build_start();
        self.dismiss_thread_menus(cx);
        self.close_rename();
        // A window opened by this command would otherwise paint the first thread row over Close.
        self.focus_row_on_paint = None;
        let page = cx.new(|cx| Page::new(window, cx));
        let leave = cx.subscribe_in(&page, window, |this, _, _: &DismissEvent, window, cx| {
            this.leave_design(window, cx);
        });
        let focus = page.read(cx).focus();
        self.open_center(
            Center::Design {
                page,
                _leave: leave,
            },
            window,
            cx,
        );
        window.focus(&focus, cx);
        cx.notify();
    }

    fn leave_design(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.close_center(cx);
        self.return_focus(FocusReturn::Center, window, cx);
        cx.notify();
    }
}
