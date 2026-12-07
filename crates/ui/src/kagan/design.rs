//! The design gallery: every token, every control state, on one page for `kg ui design`.

use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::{
    ActiveTheme as _, Disableable as _, IconName, Sizable as _, StyledExt as _, h_flex, v_flex,
};
use gpui_kit::{
    AnyElement, AppContext as _, Context, FocusHandle, FontWeight, InteractiveElement as _,
    IntoElement, KeyBinding, ParentElement as _, Render, ScrollHandle,
    StatefulInteractiveElement as _, Styled as _, Window, actions, div, px,
};
use kg_domain::Color;

use super::Kagan;
use super::screen::{Center, FocusReturn};
use crate::design::{self, FOCUS_WIDTH, SpaceScale as _, TypeScale as _, fixed, space};
use crate::kagan::controls::{control, reported};
use crate::ui_observe::UiObserveExt as _;
use crate::ui_registry::{self, Facts};

actions!(design, [Close, NextControl, PreviousControl]);

const CONTEXT: &str = "DesignPage";
const CLOSE_ID: &str = "design-close";

pub(in crate::kagan) fn bindings() -> Vec<KeyBinding> {
    vec![
        KeyBinding::new("escape", Close, Some(CONTEXT)),
        KeyBinding::new("tab", NextControl, Some(CONTEXT)),
        KeyBinding::new("shift-tab", PreviousControl, Some(CONTEXT)),
    ]
}

/// The kit's button variants kagan uses, in the order the gallery lists them.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Variant {
    Default,
    Primary,
    Outline,
    Ghost,
    Danger,
    Success,
    Link,
    Text,
}

impl Variant {
    const ALL: [Self; 8] = [
        Self::Default,
        Self::Primary,
        Self::Outline,
        Self::Ghost,
        Self::Danger,
        Self::Success,
        Self::Link,
        Self::Text,
    ];

    fn id(self) -> &'static str {
        match self {
            Self::Default => "default",
            Self::Primary => "primary",
            Self::Outline => "outline",
            Self::Ghost => "ghost",
            Self::Danger => "danger",
            Self::Success => "success",
            Self::Link => "link",
            Self::Text => "text",
        }
    }

    // The registered id of the gallery's ready button for this variant, used by the Tab stop too.
    fn normal_id(self) -> String {
        format!("design-button-{}-normal", self.id())
    }

    fn apply(self, button: Button) -> Button {
        match self {
            Self::Default => button,
            Self::Primary => button.primary(),
            Self::Outline => button.outline(),
            Self::Ghost => button.ghost(),
            Self::Danger => button.danger(),
            Self::Success => button.success(),
            Self::Link => button.link(),
            Self::Text => button.text(),
        }
    }
}

pub(in crate::kagan) struct Page {
    // Close first, then each ready button in `Variant::ALL` order: exactly the page's Tab stops.
    stops: Vec<Stop>,
    scroll: ScrollHandle,
    kagan: gpui_kit::WeakEntity<Kagan>,
}

struct Stop {
    focus: FocusHandle,
    // The body control whose bounds design-scroll holds; Close is in the header, so None.
    reveal: Option<String>,
}

impl Page {
    pub(in crate::kagan) fn new(
        kagan: gpui_kit::WeakEntity<Kagan>,
        cx: &mut Context<Self>,
    ) -> Self {
        let mut stops = vec![Stop {
            focus: cx.focus_handle().tab_stop(true),
            reveal: None,
        }];
        stops.extend(Variant::ALL.into_iter().map(|variant| Stop {
            focus: cx.focus_handle().tab_stop(true),
            reveal: Some(variant.normal_id()),
        }));
        Self {
            scroll: ScrollHandle::new(),
            kagan,
            stops,
        }
    }

    pub(in crate::kagan) fn focus(&self) -> FocusHandle {
        self.stops[0].focus.clone()
    }

    fn close(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(kagan) = self.kagan.upgrade() {
            kagan.update(cx, |kagan, cx| kagan.leave_design(window, cx));
        }
    }

    // Tab walks the page's own stops and wraps there, so the window behind it is never reached.
    // Only a stop the scroll column holds is revealed; Close is in the header and moves nothing.
    fn step(&mut self, next: bool, window: &mut Window, cx: &mut Context<Self>) {
        let count = self.stops.len();
        let at = window
            .focused(cx)
            .and_then(|focused| self.stops.iter().position(|stop| stop.focus == focused));
        let target = match (at, next) {
            (Some(at), true) => (at + 1) % count,
            (Some(at), false) => (at + count - 1) % count,
            (None, true) => 0,
            (None, false) => count - 1,
        };
        let stop = &self.stops[target];
        window.focus(&stop.focus, cx);
        if let Some(name) = &stop.reveal {
            self.reveal(window, name, cx);
        }
    }

    // The control's bounds came from the frame that drew it, so they are known before it is focused.
    fn reveal(&self, window: &Window, name: &str, cx: &gpui_kit::App) {
        let Some(field) = ui_registry::bounds(window, name) else {
            return;
        };
        let viewport = self.scroll.bounds();
        if viewport.size.height <= px(0.) {
            return;
        }
        let margin = px(space(design::SpaceStep::Xl, cx));
        let current = self.scroll.offset();
        let y = if field.bottom() + margin > viewport.bottom() {
            current.y - (field.bottom() + margin - viewport.bottom())
        } else if field.top() - margin < viewport.top() {
            current.y + (viewport.top() - (field.top() - margin))
        } else {
            return;
        };
        self.scroll.set_offset(gpui_kit::point(current.x, y));
    }

    fn header(&self, cx: &mut Context<Self>) -> AnyElement {
        let muted = cx.theme().muted_foreground;
        let (theme, mode, density) = design::theme_summary(cx);
        h_flex()
            .w_full()
            .justify_between()
            .items_center()
            .child(
                v_flex()
                    .flex_1()
                    .min_w_0()
                    .child(div().type_title(cx).font_semibold().child("Design"))
                    .child(
                        div()
                            .type_small(cx)
                            .text_color(muted)
                            .child(format!("{theme} · {mode} · {density} density")),
                    ),
            )
            .child(reported(
                CLOSE_ID,
                Facts {
                    focus: Some(self.stops[0].focus.clone()),
                    ..Facts::button("Close")
                },
                div()
                    .id("design-close-control")
                    .tab_stop(true)
                    .track_focus(&self.stops[0].focus)
                    .px_sm(cx)
                    .type_body(cx)
                    .rounded(cx.theme().radius)
                    .focus(|close| close.border(px(FOCUS_WIDTH)).border_color(cx.theme().ring))
                    .on_click(cx.listener(|this, _, window, cx| this.close(window, cx)))
                    .child("Close"),
            ))
            .into_any_element()
    }

    fn type_section(cx: &mut Context<Self>) -> AnyElement {
        let rows = [
            ("caption", "Caption", "11 px", FontWeight::NORMAL),
            ("small", "Small", "12 px", FontWeight::NORMAL),
            ("body", "Body", "13 px", FontWeight::NORMAL),
            ("title", "Title", "15 px", FontWeight::SEMIBOLD),
            (
                "semibold",
                "Semibold",
                "13 px semibold",
                FontWeight::SEMIBOLD,
            ),
        ];
        let mut children = Vec::new();
        for (name, label, size, weight) in rows {
            let mut sample = div().font_weight(weight).child(label);
            sample = match name {
                "caption" => sample.type_caption(cx),
                "small" => sample.type_small(cx),
                "title" => sample.type_title(cx),
                _ => sample.type_body(cx),
            };
            children.push(control(
                format!("design-type-{name}"),
                Facts::label(format!("Type {label}"), size),
                h_flex()
                    .min_h_row(cx)
                    .items_center()
                    .gap_sm(cx)
                    .child(sample)
                    .child(
                        div()
                            .type_caption(cx)
                            .text_color(cx.theme().muted_foreground)
                            .child(size),
                    ),
            ));
        }
        section(
            "design-type",
            "Type",
            v_flex().gap_sm(cx).children(children),
            cx,
        )
    }

    fn space_section(cx: &mut Context<Self>) -> AnyElement {
        let steps = [
            ("xs", design::SpaceStep::Xs),
            ("sm", design::SpaceStep::Sm),
            ("md", design::SpaceStep::Md),
            ("lg", design::SpaceStep::Lg),
            ("xl", design::SpaceStep::Xl),
        ];
        let mut children = Vec::new();
        for (name, step) in steps {
            let value = space(step, cx);
            children.push(control(
                format!("design-space-{name}"),
                Facts::label(format!("Space {name}"), format!("{value} px")),
                h_flex()
                    .min_h_row(cx)
                    .items_center()
                    .gap_sm(cx)
                    .child(
                        div()
                            .type_caption(cx)
                            .w(px(design::gallery::LABEL))
                            .text_color(cx.theme().muted_foreground)
                            .child(name),
                    )
                    .child(div().w(px(value)).h_control(cx).bg(cx.theme().secondary))
                    .child(div().type_caption(cx).child(format!("{value} px"))),
            ));
        }
        section(
            "design-space",
            "Space",
            v_flex().gap_sm(cx).children(children),
            cx,
        )
    }

    fn palette_section(cx: &mut Context<Self>) -> AnyElement {
        let palette = design::palette_tokens(cx);
        let tokens: [(&str, Color); 15] = [
            ("bg", palette.bg),
            ("surface", palette.surface),
            ("raised", palette.raised),
            ("hover", palette.hover.unwrap_or(palette.raised)),
            ("ink", palette.ink),
            ("muted", palette.muted),
            ("line", palette.line),
            ("accent", palette.accent),
            ("action", palette.action.unwrap_or(palette.ink)),
            ("primaryForeground", palette.primary_foreground),
            ("working", palette.working),
            ("needs", palette.needs),
            ("failed", palette.failed),
            ("idle", palette.idle),
            ("added", palette.added()),
        ];
        let swatches = tokens.into_iter().map(|(name, color)| {
            let hex = color.hex();
            control(
                format!("design-palette-{name}"),
                Facts::label(format!("Palette {name}"), color.hex()),
                v_flex()
                    .w(px(design::gallery::SWATCH))
                    .gap(px(fixed::GAP_TIGHT))
                    .child(
                        div()
                            .w_full()
                            .h(px(fixed::BAR_HEIGHT))
                            .rounded(cx.theme().radius)
                            .border_1()
                            .border_color(cx.theme().border)
                            .bg(design::token_color(color)),
                    )
                    .child(div().type_caption(cx).child(name))
                    .child(
                        div()
                            .type_caption(cx)
                            .text_color(cx.theme().muted_foreground)
                            .child(hex),
                    ),
            )
        });
        section(
            "design-palette",
            "Palette",
            h_flex().flex_wrap().gap_sm(cx).children(swatches),
            cx,
        )
    }

    fn buttons_section(&self, cx: &mut Context<Self>) -> AnyElement {
        let mut rows = Vec::new();
        for (index, variant) in Variant::ALL.into_iter().enumerate() {
            let normal = self.stops[index + 1].focus.clone();
            let label = format!("Button {}", variant.id());
            let ready = variant
                .apply(
                    Button::new(format!("{}-control", variant.normal_id()))
                        .small()
                        .label("Button"),
                )
                .track_focus(&normal)
                .tab_stop(true);
            let off = variant.apply(
                Button::new(format!("design-button-{}-disabled-control", variant.id()))
                    .small()
                    .label("Button")
                    .disabled(true),
            );
            rows.push(
                h_flex()
                    .min_h_row(cx)
                    .items_center()
                    .gap_sm(cx)
                    .child(
                        div()
                            .type_caption(cx)
                            .w(px(design::gallery::LABEL))
                            .text_color(cx.theme().muted_foreground)
                            .child(variant.id()),
                    )
                    .child(control(
                        variant.normal_id(),
                        Facts {
                            focus: Some(normal),
                            ..Facts::button(label.clone())
                        },
                        ready,
                    ))
                    .child(control(
                        format!("design-button-{}-disabled", variant.id()),
                        Facts {
                            disabled: true,
                            ..Facts::button(label)
                        },
                        off,
                    )),
            );
        }
        section(
            "design-buttons",
            "Buttons",
            v_flex().gap_sm(cx).children(rows),
            cx,
        )
    }

    fn tokens_section(cx: &mut Context<Self>) -> AnyElement {
        let sizes = [
            ("gap-tight", fixed::GAP_TIGHT),
            ("gap-icon", fixed::GAP_ICON),
            ("segment-item", fixed::SEGMENT_ITEM),
            ("child-indent", fixed::CHILD_INDENT),
            ("bar-height", fixed::BAR_HEIGHT),
            ("traffic-light-inset", fixed::TRAFFIC_LIGHT_INSET),
            ("form-control-height", fixed::FORM_CONTROL_HEIGHT),
        ];
        let mut children: Vec<AnyElement> = sizes
            .into_iter()
            .map(|(name, value)| {
                control(
                    format!("design-fixed-{name}"),
                    Facts::label(format!("Fixed {name}"), format!("{value} px")),
                    h_flex()
                        .min_h_row(cx)
                        .items_center()
                        .gap_sm(cx)
                        .child(
                            div()
                                .type_caption(cx)
                                .w(px(design::gallery::SWATCH))
                                .text_color(cx.theme().muted_foreground)
                                .child(name),
                        )
                        .child(div().type_caption(cx).child(format!("{value} px"))),
                )
                .into_any_element()
            })
            .collect();
        children.push(
            control(
                "design-focus-width",
                Facts::label("Focus width", format!("{FOCUS_WIDTH} px")),
                h_flex()
                    .min_h_row(cx)
                    .items_center()
                    .gap_sm(cx)
                    .child(
                        div()
                            .type_caption(cx)
                            .w(px(design::gallery::SWATCH))
                            .text_color(cx.theme().muted_foreground)
                            .child("focus-width"),
                    )
                    .child(div().type_caption(cx).child(format!("{FOCUS_WIDTH} px"))),
            )
            .into_any_element(),
        );
        children.push(
            control(
                "design-disabled-ink",
                Facts::label("Disabled ink", "Text of a disabled control"),
                div()
                    .type_body(cx)
                    .text_color(design::disabled_ink(cx))
                    .child("Disabled ink"),
            )
            .into_any_element(),
        );
        children.push(
            control(
                "design-scrim",
                Facts::label("Scrim", "Wash under a sheet"),
                div()
                    .w(px(design::gallery::LABEL + fixed::GAP_TIGHT * 2.))
                    .p(px(fixed::GAP_TIGHT))
                    .rounded(cx.theme().radius)
                    .bg(cx.theme().secondary)
                    .child(
                        div()
                            .w(px(design::gallery::LABEL))
                            .h(px(fixed::BAR_HEIGHT))
                            .rounded(cx.theme().radius)
                            .bg(design::scrim(cx)),
                    ),
            )
            .into_any_element(),
        );
        section(
            "design-tokens",
            "Fixed sizes and the new tokens",
            v_flex().gap_sm(cx).children(children),
            cx,
        )
    }

    fn rows_section(cx: &mut Context<Self>) -> AnyElement {
        let long = "A title long enough that the row has to end it with an ellipsis, not a jump";
        let rows = [
            ("rest", "A thread at rest", false, false, false),
            ("hover", "A hovered thread", false, false, true),
            ("selected", "The chosen thread", true, false, false),
            ("focused", "A focused thread", false, true, false),
            ("long", long, false, false, false),
        ];
        let children: Vec<AnyElement> = rows
            .into_iter()
            .map(|(name, title, selected, focused, hovered)| {
                let row = sample_row(name, title, selected, focused, hovered, cx);
                let row = if focused {
                    div()
                        .rounded(px(crate::theme::radius_sm(cx)))
                        .border_1()
                        .border_color(cx.theme().ring)
                        .child(row)
                        .into_any_element()
                } else {
                    row
                };
                control(
                    format!("design-row-{name}"),
                    Facts::label(format!("Row {name}"), title),
                    h_flex()
                        .min_h_row(cx)
                        .items_center()
                        .gap_sm(cx)
                        .child(
                            div()
                                .type_caption(cx)
                                .w(px(design::gallery::LABEL))
                                .text_color(cx.theme().muted_foreground)
                                .child(name),
                        )
                        .child(div().flex_1().min_w_0().child(row)),
                )
                .into_any_element()
            })
            .collect();
        section(
            "design-rows",
            "Rows",
            v_flex().gap_sm(cx).children(children),
            cx,
        )
    }

    fn icon_buttons_section(cx: &mut Context<Self>) -> AnyElement {
        let samples = [
            ("normal", false, false),
            ("selected", true, false),
            ("disabled", false, true),
        ];
        let buttons = samples.into_iter().map(|(name, selected, disabled)| {
            let id = format!("design-icon-button-{name}");
            control(
                id.clone(),
                Facts::label(format!("IconButton {name}"), "Thread actions"),
                h_flex()
                    .min_h_row(cx)
                    .items_center()
                    .gap_sm(cx)
                    .child(
                        div()
                            .type_caption(cx)
                            .w(px(design::gallery::LABEL))
                            .text_color(cx.theme().muted_foreground)
                            .child(name),
                    )
                    .child(
                        design::IconButton::new(id.clone(), IconName::Ellipsis, "Thread actions")
                            .tab_stop(false)
                            .selected(selected)
                            .disabled(disabled),
                    ),
            )
        });
        section(
            "design-icon-buttons",
            "IconButton",
            h_flex().flex_wrap().gap_sm(cx).children(buttons),
            cx,
        )
    }

    fn marks_section(cx: &mut Context<Self>) -> AnyElement {
        let marks = [
            ("busy", crate::theme::Tone::Busy),
            ("waiting", crate::theme::Tone::Waiting),
            ("needs", crate::theme::Tone::Needs),
            ("failed", crate::theme::Tone::Failed),
            ("done", crate::theme::Tone::Done),
            ("idle", crate::theme::Tone::Idle),
            ("ended", crate::theme::Tone::Ended),
        ];
        let samples = marks.into_iter().map(|(name, tone)| {
            control(
                format!("design-mark-{name}"),
                Facts::label(format!("Mark {name}"), tone.word()),
                h_flex()
                    .min_h_row(cx)
                    .items_center()
                    .gap_sm(cx)
                    .child(
                        div()
                            .type_caption(cx)
                            .w(px(design::gallery::SWATCH))
                            .text_color(cx.theme().muted_foreground)
                            .child(name),
                    )
                    .child(design::Mark::new(name, tone).build(cx)),
            )
        });
        section(
            "design-marks",
            "Marks",
            h_flex().flex_wrap().gap_sm(cx).children(samples),
            cx,
        )
    }
}

fn sample_row(
    name: &str,
    title: &str,
    selected: bool,
    focused: bool,
    hovered: bool,
    cx: &mut Context<Page>,
) -> AnyElement {
    let id = format!("design-row-{name}");
    design::Row::new(
        id.clone(),
        div().min_w_0().text_ellipsis().child(title.to_owned()),
    )
    .leading(design::Mark::new(name, crate::theme::Tone::Idle).build(cx))
    .trailing(
        design::IconButton::new(format!("{id}-action"), IconName::Ellipsis, "Thread actions")
            .tab_stop(false),
    )
    .selected(selected)
    .focused(focused)
    .hovered(hovered)
    .build(cx)
    .into_any_element()
}

fn section(
    id: &'static str,
    title: &'static str,
    body: impl IntoElement,
    cx: &mut Context<Page>,
) -> AnyElement {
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
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let body = v_flex()
            .gap_xl(cx)
            .child(Self::type_section(cx))
            .child(Self::space_section(cx))
            .child(Self::palette_section(cx))
            .child(self.buttons_section(cx))
            .child(Self::rows_section(cx))
            .child(Self::icon_buttons_section(cx))
            .child(Self::marks_section(cx))
            .child(Self::tokens_section(cx));
        v_flex()
            .id("design-page")
            .ui_container()
            .key_context(CONTEXT)
            .on_action(cx.listener(|this, _: &Close, window, cx| this.close(window, cx)))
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
            .child(
                div()
                    .id("design-scroll")
                    .ui_container()
                    .flex_1()
                    .min_h_0()
                    .overflow_y_scroll()
                    .track_scroll(&self.scroll)
                    .child(body),
            )
    }
}

impl Kagan {
    pub(super) fn open_design(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !matches!(self.screen.current(), Center::Design(_)) {
            self.screen.remember_center(window, cx);
        }
        self.cancel_build_start();
        self.dismiss_thread_menus(cx);
        self.close_rename();
        // A window opened by this command would otherwise paint the first thread row over Close.
        self.focus_row_on_paint = None;
        let kagan = cx.entity().downgrade();
        let page = cx.new(|cx| Page::new(kagan, cx));
        let focus = page.read(cx).focus();
        self.open_center(Center::Design(page), window, cx);
        window.focus(&focus, cx);
        cx.notify();
    }

    pub(in crate::kagan) fn leave_design(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.screen.close();
        self.return_focus(FocusReturn::Center, window, cx);
        cx.notify();
    }
}
