use gpui_kit::base::actions::{Cancel, Confirm};
use gpui_kit::component::button::{Button, ButtonVariant, ButtonVariants as _, Toggle};
use gpui_kit::component::dialog::DialogFooter;
use gpui_kit::component::h_flex;
use gpui_kit::component::kbd::Kbd;
use gpui_kit::component::menu::{DropdownMenu as _, PopupMenu, PopupMenuItem};
use gpui_kit::component::tooltip::Tooltip;
use gpui_kit::component::{ActiveTheme as _, Sizable as _};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    Action, AnyElement, App, Bounds, ClickEvent, Context, Element, ElementId, Entity, FocusHandle,
    Font, GlobalElementId, Hsla, InspectorElementId, InteractiveElement, IntoElement, Keystroke,
    LayoutId, ParentElement as _, Pixels, Point, Position, Role, SharedString, Size,
    StatefulInteractiveElement as _, Style, Styled as _, TextRun, Window, deferred, div, point, px,
};
use kg_domain::{PluginId, Program, ProgramSource};

use super::Kagan;
use crate::design::choice::ChoiceExt as _;
use crate::theme::{SpaceStep, TypeScale as _, fixed, space};
use crate::ui_observe::UiObserveExt as _;
use crate::ui_registry::Facts;

// A small muted icon for a state. Its label is the accessible name and the tooltip.
pub(super) fn state_mark(
    id: String,
    icon: gpui_kit::assets::IconName,
    label: &'static str,
    cx: &App,
) -> AnyElement {
    div()
        .id(ElementId::Name(id.into()))
        .w_4()
        .h(px(16.))
        .flex()
        .flex_shrink_0()
        .justify_center()
        .items_center()
        .ui_container()
        .aria_label(label)
        .tooltip(move |window, cx| Tooltip::new(label).build(window, cx))
        .text_color(cx.theme().muted_foreground)
        .child(gpui_kit::component::Icon::new(icon).small())
        .into_any_element()
}

pub(super) fn menu_item(id: &'static str, label: &'static str) -> impl IntoElement {
    control(
        id,
        Facts {
            role: Role::MenuItem,
            ..Facts::button(label)
        },
        label,
    )
}

/// A menu row's key: the chords' display text, drawn once in the shared muted column.
#[derive(Clone)]
pub(super) struct MenuKey {
    text: SharedString,
    size: f32,
    color: Hsla,
}

impl MenuKey {
    pub(super) fn new(keys: &[Keystroke], cx: &App) -> Self {
        Self {
            text: keys_text(keys.iter()).into(),
            size: crate::theme::type_caption(cx),
            color: cx.theme().muted_foreground,
        }
    }

    fn is_empty(&self) -> bool {
        self.text.is_empty()
    }
}

// A menu row at the popover's height, with its key in one right-aligned column.
pub(super) fn menu_item_with_keys(
    id: &'static str,
    label: &'static str,
    key: MenuKey,
    height: f32,
    gap: f32,
) -> impl IntoElement {
    let empty = key.is_empty();
    let key_row = div()
        .id(ElementId::Name(format!("{id}-key").into()))
        .ui_observe_as(Facts::label("Menu key", key.text.clone()))
        .text_size(px(key.size))
        .text_color(key.color)
        .flex_shrink_0()
        .child(key.text);
    control(
        id,
        Facts {
            role: Role::MenuItem,
            ..Facts::button(label)
        },
        h_flex()
            .w_full()
            .h(px(height))
            .items_center()
            .justify_between()
            .gap(px(gap))
            .child(
                div()
                    .id(ElementId::Name(format!("{id}-label").into()))
                    .ui_container()
                    .min_w_0()
                    .text_ellipsis()
                    .child(label),
            )
            .when(!empty, |row| row.child(key_row)),
    )
    .w_full()
}

pub(super) fn choice_item(id: String, label: String, selected: bool) -> PopupMenuItem {
    let whole = label.clone();
    PopupMenuItem::element(move |_, _| {
        let tip = whole.clone();
        control(
            ElementId::Name(id.clone().into()),
            Facts {
                role: Role::MenuItem,
                selected: Some(selected),
                ..Facts::button(label.clone())
            },
            div()
                .id(ElementId::Name(format!("{id}-label").into()))
                .max_w(px(fixed::MENU_LABEL))
                .min_w_0()
                .overflow_hidden()
                .whitespace_nowrap()
                .text_ellipsis()
                .tooltip(move |window, cx| Tooltip::new(tip.clone()).build(window, cx))
                .child(label.clone()),
        )
        .flex_1()
        .min_w_0()
    })
    .checked(selected)
}

pub(super) fn choice_trigger(
    id: &str,
    shown: String,
    menu: impl Fn(PopupMenu, &mut Window, &mut Context<PopupMenu>) -> PopupMenu + 'static,
) -> AnyElement {
    choice(id, shown, None, menu)
}

// A choice the caller tracks: the button keeps its own Tab stop, and the wrapper reports the
// caller's handle, so a page can name the field the keyboard reached.
pub(super) fn focused_choice_trigger(
    id: &str,
    shown: String,
    focus: &FocusHandle,
    menu: impl Fn(PopupMenu, &mut Window, &mut Context<PopupMenu>) -> PopupMenu + 'static,
) -> AnyElement {
    choice(id, shown, Some(focus), menu)
}

fn choice(
    id: &str,
    shown: String,
    focus: Option<&FocusHandle>,
    menu: impl Fn(PopupMenu, &mut Window, &mut Context<PopupMenu>) -> PopupMenu + 'static,
) -> AnyElement {
    control(
        id.to_owned(),
        Facts {
            value: Some(shown.clone().into()),
            focus: focus.cloned(),
            ..Facts::button(shown.clone())
        },
        Button::new(ElementId::Name(format!("button-{id}").into()))
            .small()
            .outline()
            .h(px(CONTROL_HEIGHT))
            .label(shown)
            .dropdown_caret(true)
            .dropdown_menu(menu),
    )
    .into_any_element()
}

// One height for every control in the new-thread form: its search, segments, dropdown and buttons.
pub(super) const CONTROL_HEIGHT: f32 = 32.;
// Both segments of a control are at least this wide, so the pair reads as one bar.
pub(super) const SEGMENT_WIDTH: f32 = 96.;

pub(super) fn control(
    id: impl Into<gpui_kit::ElementId>,
    facts: Facts,
    child: impl IntoElement,
) -> impl gpui_kit::Styled + IntoElement {
    div().id(id).ui_observe_as(facts).child(child)
}

// A named control whose button tracks its own focus handle, so the wrapper reports the focus
// without adding a focusable node of its own, and blocks the window's drag area behind it.
pub(super) fn reported(
    id: impl Into<gpui_kit::ElementId>,
    facts: Facts,
    child: impl IntoElement,
) -> impl gpui_kit::Styled + IntoElement {
    div().id(id).occlude().ui_report_as(facts).child(child)
}

pub(super) fn segments(cx: &App) -> gpui_kit::Div {
    h_flex()
        .self_start()
        .h(px(crate::theme::control_height(cx)))
        .p_0p5()
        .border_1()
        .border_color(cx.theme().border)
        .rounded(cx.theme().radius)
        .bg(cx.theme().tab_bar_segmented)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Selected {
    No,
    Yes,
}

pub(super) fn segment(id: impl Into<gpui_kit::ElementId>, selected: Selected, cx: &App) -> Toggle {
    let selected = matches!(selected, Selected::Yes);
    Toggle::new(id)
        .checked(selected)
        .h_5()
        .px(px(space(SpaceStep::Sm, cx)))
        .type_caption(cx)
        .font_weight(gpui_kit::FontWeight::MEDIUM)
        .rounded(cx.theme().radius / 2.)
        .text_color(if selected {
            cx.theme().foreground
        } else {
            cx.theme().muted_foreground
        })
        // Both halves carry the border, so the selected one's edge never changes its width.
        .border_1()
        .border_color(cx.theme().transparent)
        .when(selected, |button| {
            button
                .chosen(cx)
                .font_weight(gpui_kit::FontWeight::SEMIBOLD)
        })
}

pub(super) fn note(
    id: &'static str,
    text: impl Into<SharedString>,
    color: Hsla,
    cx: &App,
) -> AnyElement {
    let text = text.into();
    div()
        .id(id)
        .ui_container()
        .aria_label(text.clone())
        .type_caption(cx)
        .text_color(color)
        .child(text)
        .into_any_element()
}

// A helper line under a form control: caption size, as look.md sets hints.
pub(super) fn hint(
    id: &'static str,
    text: impl Into<SharedString>,
    color: Hsla,
    cx: &App,
) -> AnyElement {
    let text = text.into();
    div()
        .id(id)
        .ui_container()
        .aria_label(text.clone())
        .type_caption(cx)
        .text_color(color)
        .child(text)
        .into_any_element()
}

// The menu, under the button it is wrapped in.
pub(super) fn menu_popup(
    menu: &Entity<PopupMenu>,
    layer: &'static str,
    id: &'static str,
    label: &'static str,
) -> impl IntoElement {
    menu_popup_at(menu, layer, id, label, Side::Below)
}

// The menu over the button, for a row near the bottom of its card.
pub(super) fn menu_popup_above(
    menu: &Entity<PopupMenu>,
    layer: &'static str,
    id: &'static str,
    label: &'static str,
) -> impl IntoElement {
    menu_popup_at(menu, layer, id, label, Side::Above)
}

fn menu_popup_at(
    menu: &Entity<PopupMenu>,
    layer: &'static str,
    id: &'static str,
    label: &'static str,
    side: Side,
) -> impl IntoElement {
    div().absolute().inset_0().child(deferred(MenuPlacement {
        side,
        child: div()
            .id(layer)
            .absolute()
            .on_click(|_, _, cx| cx.stop_propagation())
            .child(control(
                id,
                Facts {
                    role: Role::Menu,
                    ..Facts::button(label)
                },
                menu.clone(),
            ))
            .into_any_element(),
    }))
}

// The side of its button a menu opens on when there is room for it there.
#[derive(Clone, Copy)]
enum Side {
    Below,
    Above,
}

// A menu beside the button whose box it fills: its right edge on the button's right edge, under
// the button or over it. Horizontally it stays inside the window by moving to its left edge, never
// by moving beside the button: a row's `...` sits near the list's left edge, and off macOS the
// menu's key column spells its chords in words ("Ctrl+Shift+C" where macOS draws "⇧⌘C"), which
// makes the menu wider than the room to its left. A button with no room on its preferred side gets
// the other side, so the menu does not cover the button the pointer is on, where a click would run
// a row. A window shorter than the menu plus the button leaves neither side room; the menu is then
// clamped inside the window and covers the button, because an item past the window cannot be read
// or clicked.
struct MenuPlacement {
    side: Side,
    child: AnyElement,
}

// The vertical room a menu has on one side of its button, and whether the menu fits there.
#[derive(Clone, Copy)]
struct Room {
    y: Pixels,
    fits: bool,
}

impl MenuPlacement {
    fn origin(
        &self,
        button: Bounds<Pixels>,
        size: Size<Pixels>,
        viewport: Size<Pixels>,
    ) -> Point<Pixels> {
        let below = Room {
            y: button.bottom(),
            fits: button.bottom() + size.height <= viewport.height,
        };
        let above = Room {
            y: button.top() - size.height,
            fits: button.top() >= size.height,
        };
        let (preferred, other) = match self.side {
            Side::Below => (below, above),
            Side::Above => (above, below),
        };
        let y = if !preferred.fits && other.fits {
            other.y
        } else {
            preferred.y
        };
        point(
            (button.right() - size.width).max(px(0.)).round(),
            y.max(px(0.))
                .min((viewport.height - size.height).max(px(0.)))
                .round(),
        )
    }
}

impl Element for MenuPlacement {
    type RequestLayoutState = LayoutId;
    type PrepaintState = ();

    fn id(&self) -> Option<ElementId> {
        None
    }

    fn source_location(&self) -> Option<&'static std::panic::Location<'static>> {
        None
    }

    fn request_layout(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        window: &mut Window,
        cx: &mut App,
    ) -> (LayoutId, LayoutId) {
        let child = self.child.request_layout(window, cx);
        // The node fills the button, so `bounds` in `prepaint` is the button's box while the
        // child keeps its own size at the node's origin.
        let style = Style {
            position: Position::Absolute,
            size: Size::full(),
            ..Style::default()
        };
        (window.request_layout(style, [child], cx), child)
    }

    fn prepaint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        button: Bounds<Pixels>,
        layout: &mut LayoutId,
        window: &mut Window,
        cx: &mut App,
    ) {
        let size = window.layout_bounds(*layout).size;
        let origin = self.origin(button, size, window.viewport_size());
        let offset = point(origin.x - button.origin.x, origin.y - button.origin.y);
        window.with_element_offset(offset, |window| self.child.prepaint(window, cx));
    }

    fn paint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        _: Bounds<Pixels>,
        _: &mut LayoutId,
        (): &mut (),
        window: &mut Window,
        cx: &mut App,
    ) {
        self.child.paint(window, cx);
    }
}

// The id part of a program's row or menu item. A saved program is keyed by its name, which is
// unique, because one line can be saved under several names and a known command can equal a line.
pub(crate) fn program_key(program: &Program) -> String {
    match program.source {
        ProgramSource::Saved => format!("saved-{}", program.label),
        _ => program.command.clone(),
    }
}

pub(super) fn dispatch(
    action: impl Action,
) -> impl Fn(&ClickEvent, &mut Window, &mut App) + 'static {
    move |_, window, cx| window.dispatch_action(action.boxed_clone(), cx)
}

pub(super) fn bound_strokes(action: &dyn Action, cx: &App) -> Vec<Keystroke> {
    cx.key_bindings()
        .borrow()
        .bindings()
        .find(|binding| binding.action().partial_eq(action))
        .map_or_default(|binding| {
            binding
                .keystrokes()
                .iter()
                .map(|stroke| stroke.inner().clone())
                .collect()
        })
}

pub(super) fn bound_keys(action: &dyn Action, cx: &App) -> String {
    keys_text(&bound_strokes(action, cx))
}

pub(super) fn keys_text<'a>(strokes: impl IntoIterator<Item = &'a Keystroke>) -> String {
    strokes
        .into_iter()
        .map(Kbd::format)
        .collect::<Vec<_>>()
        .join(" ")
}

// The same keys as a person might type them into a search box: the displayed caps, and each
// chord spelled with words, joined by a dash or a space.
pub(super) fn search_words(strokes: &[Keystroke]) -> String {
    let mut words = String::new();
    for key in strokes {
        let mut parts: Vec<&str> = Vec::new();
        if key.modifiers.platform {
            parts.push(if cfg!(target_os = "macos") {
                "cmd"
            } else {
                "win"
            });
        }
        if key.modifiers.control {
            parts.push("ctrl");
        }
        if key.modifiers.alt {
            parts.push("alt");
        }
        if key.modifiers.shift {
            parts.push("shift");
        }
        parts.push(&key.key);
        words.push_str(&parts.join("-"));
        words.push(' ');
        words.push_str(&parts.join(" "));
        words.push(' ');
    }
    words.push_str(&keys_text(strokes));
    words
}

pub(super) fn tip(label: &str, action: &dyn Action, cx: &App) -> String {
    let keys = bound_keys(action, cx);
    if keys.is_empty() {
        label.to_owned()
    } else {
        format!("{label} ({keys})")
    }
}

pub(super) fn act<A: Action + Clone>(
    name: impl Into<String>,
    label: &'static str,
    focus: FocusHandle,
    action: A,
) -> AnyElement {
    let name = name.into();
    control(
        name.clone(),
        Facts::button(label),
        Button::new(ElementId::Name(format!("button-{name}").into()))
            .small()
            .outline()
            .label(label)
            .on_click(move |_, window, cx| {
                window.focus(&focus, cx);
                window.dispatch_action(Box::new(action.clone()), cx);
            }),
    )
    .into_any_element()
}

// A key press keeps focus on the button; a mouse press moves focus to `focus`, because a press
// does not focus a button.
pub(super) fn send<A: Action + Clone>(
    name: impl Into<String>,
    label: &'static str,
    focus: &FocusHandle,
    action: A,
) -> AnyElement {
    let name = name.into();
    let focus = focus.clone();
    control(
        name.clone(),
        Facts::button(label),
        Button::new(ElementId::Name(format!("button-{name}").into()))
            .small()
            .outline()
            .label(label)
            .on_click(move |event, window, cx| {
                if matches!(event, ClickEvent::Mouse(_)) {
                    window.focus(&focus, cx);
                }
                window.dispatch_action(Box::new(action.clone()), cx);
            }),
    )
    .into_any_element()
}

pub(super) fn answer<A: Action, E: InteractiveElement>(
    row: E,
    id: &PluginId,
    cx: &mut Context<Kagan>,
    run: fn(&mut Kagan, &PluginId, &mut Context<Kagan>),
) -> E {
    let id = id.clone();
    row.on_action(cx.listener(move |this, _: &A, _, cx| run(this, &id, cx)))
}

// The width `text` takes in `family` at `size`, so a row can cut a title, or keep a tab whole,
// to the room it really has.
pub(super) fn text_width(
    text: &str,
    family: &SharedString,
    size: f32,
    weight: gpui_kit::FontWeight,
    window: &mut Window,
) -> f32 {
    let run = TextRun {
        len: text.len(),
        font: Font {
            family: family.clone(),
            weight,
            ..Default::default()
        },
        color: Hsla::default(),
        background_color: None,
        underline: None,
        strikethrough: None,
    };
    window
        .text_system()
        .shape_line(SharedString::from(text), px(size), &[run], None)
        .width()
        .as_f32()
}

// A chosen choice among a short fixed set draws the "Run as" segment look, never the action fill,
// so a choice cannot be mistaken for the one commit button. A check has no room in a segment, so
// the semibold label carries the choice.
pub(super) fn chosen(button: Button, cx: &App) -> Button {
    button
        .with_variant(ButtonVariant::Secondary)
        .font_weight(gpui_kit::FontWeight::SEMIBOLD)
        .chosen(cx)
}

// The footer a confirm dialog opens on. The filled commit holds the keyboard, so its focus ring is
// drawn two points inside the fill in the label's colour; at the element's edge the ring would be
// the dialog's own surface, which is that colour, and the focused button would look unfocused.
pub(super) fn confirm_footer(
    prefix: &'static str,
    label: &'static str,
    focus: &FocusHandle,
    fill: Hsla,
    foreground: Hsla,
    cx: &App,
) -> DialogFooter {
    let confirm = div()
        .id(ElementId::Name(format!("{prefix}-confirm").into()))
        .ui_observe_as(Facts {
            focus: Some(focus.clone()),
            ..Facts::button(label)
        })
        .track_focus(focus)
        .tab_stop(true)
        .h_6()
        .min_w(px(80.))
        .px_2()
        .flex()
        .items_center()
        .justify_center()
        .rounded(cx.theme().radius)
        .bg(fill)
        .text_color(foreground)
        .type_body(cx)
        .child(
            div()
                .absolute()
                .top(px(2.))
                .left(px(2.))
                .right(px(2.))
                .bottom(px(2.))
                .track_focus(focus)
                .rounded(cx.theme().radius)
                .border_2()
                .in_focus(|ring| ring.border_color(foreground)),
        )
        .child(label)
        .on_click(|_, window, cx| {
            window.dispatch_action(Box::new(Confirm { secondary: false }), cx);
        });
    let cancel = div()
        .id(ElementId::Name(format!("{prefix}-cancel").into()))
        .ui_observe_as(Facts::button("Cancel"))
        .child(
            Button::new(ElementId::Name(format!("button-{prefix}-cancel").into()))
                .small()
                .outline()
                .label("Cancel")
                .on_click(|_, window, cx| {
                    window.dispatch_action(Box::new(Cancel), cx);
                }),
        );
    DialogFooter::new().child(cancel).child(confirm)
}
