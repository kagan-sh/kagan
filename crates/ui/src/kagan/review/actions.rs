use super::super::controls::{bound_keys, bound_strokes, control};
use super::{
    FindInDiff, Kagan, NextChange, NextFile, PrevChange, PrevFile, Review, ToggleSplit, ToggleWrap,
};

use crate::ui_registry::Facts;
use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::checkbox::Checkbox;
use gpui_kit::component::kbd::Kbd;
use gpui_kit::component::menu::{DropdownMenu as _, PopupMenuItem};
use gpui_kit::component::{
    ActiveTheme as _, Disableable as _, Selectable as _, Sizable as _, h_flex,
};
use gpui_kit::{
    Action, AnyElement, App, ClickEvent, Context, ElementId, FocusHandle, IntoElement, Keystroke,
    ParentElement as _, Role, Styled as _, Window, div, px,
};

use crate::theme::{SpaceStep, space};

impl Kagan {
    pub(super) fn review_actions(&self, review: &Review, cx: &mut Context<Self>) -> AnyElement {
        let viewed = self.is_viewed(&review.path, cx);
        let focus = &review.focus;
        h_flex()
            .flex_none()
            .items_center()
            .gap_2()
            .child(control(
                "review-viewed",
                Facts {
                    selected: Some(viewed),
                    ..Facts::button("Viewed")
                },
                Checkbox::new("checkbox-review-viewed")
                    .label("Viewed")
                    .checked(viewed)
                    .disabled(self.changes.viewed_checking.is_none())
                    .on_click(cx.listener(|this, _, window, cx| {
                        this.toggle_viewed(cx);
                        this.focus_review(window, cx);
                    })),
            ))
            .child(preview_button(cx))
            .child(div().w_px().h_4().bg(cx.theme().border))
            .child(
                h_flex()
                    .child(tool(
                        "review-prev-file",
                        IconName::ChevronLeft,
                        "Previous file",
                        focus,
                        PrevFile,
                        cx,
                    ))
                    .child(tool(
                        "review-next-file",
                        IconName::ChevronRight,
                        "Next file",
                        focus,
                        NextFile,
                        cx,
                    )),
            )
            .child(
                h_flex()
                    .child(tool(
                        "review-previous",
                        IconName::ChevronUp,
                        "Previous change",
                        focus,
                        PrevChange,
                        cx,
                    ))
                    .child(tool(
                        "review-next",
                        IconName::ChevronDown,
                        "Next change",
                        focus,
                        NextChange,
                        cx,
                    )),
            )
            .children((!self.review_narrow()).then(|| split_control(self, focus, cx)))
            .child(more_menu(self, review, cx))
            .into_any_element()
    }
}

// The file bar's one `…`: Find, wrap lines and the file list, which a narrow window reaches as a
// pane of its own.
fn more_menu(kagan: &Kagan, review: &Review, cx: &mut Context<Kagan>) -> AnyElement {
    let focus = review.focus.clone();
    let wrap = kagan.layout.review.wrap;
    let tree = review.tree_shown;
    let find_keys = bound_strokes(&FindInDiff, cx);
    let wrap_keys = bound_strokes(&ToggleWrap, cx);
    let owner = cx.entity().downgrade();
    let find_focus = focus.clone();
    let wrap_focus = focus.clone();
    let tree_focus = focus.clone();
    control(
        "review-more",
        Facts::button("More review options"),
        Button::new("button-review-more")
            .ghost()
            .small()
            .icon(IconName::Ellipsis)
            .accessibility_label("More review options")
            .tooltip("Find, wrap lines, files")
            .dropdown_menu(move |menu, _, _| {
                let find = {
                    let focus = find_focus.clone();
                    move |_: &ClickEvent, window: &mut Window, cx: &mut App| {
                        window.focus(&focus, cx);
                        window.dispatch_action(Box::new(FindInDiff), cx);
                    }
                };
                let wrap_lines = {
                    let focus = wrap_focus.clone();
                    move |_: &ClickEvent, window: &mut Window, cx: &mut App| {
                        window.focus(&focus, cx);
                        window.dispatch_action(Box::new(ToggleWrap), cx);
                    }
                };
                let open_files = {
                    let owner = owner.clone();
                    let focus = tree_focus.clone();
                    move |_: &ClickEvent, window: &mut Window, cx: &mut App| {
                        _ = owner.update(cx, |this, cx| {
                            if let Some(review) = this.screen.review_mut() {
                                review.tree_shown = !review.tree_shown;
                            }
                            window.focus(&focus, cx);
                            cx.notify();
                        });
                    }
                };
                menu.item(more_item(
                    "review-find",
                    "Find",
                    find_keys.clone(),
                    None,
                    find,
                ))
                .item(more_item(
                    "review-wrap-action",
                    "Wrap lines",
                    wrap_keys.clone(),
                    Some(wrap),
                    wrap_lines,
                ))
                .item(more_item(
                    "review-files-action",
                    "Files",
                    Vec::new(),
                    Some(tree),
                    open_files,
                ))
            }),
    )
    .into_any_element()
}

fn more_item(
    id: &'static str,
    label: &'static str,
    keys: Vec<Keystroke>,
    checked: Option<bool>,
    run: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
) -> PopupMenuItem {
    let item = PopupMenuItem::element(move |_, cx| {
        control(
            ElementId::Name(id.into()),
            Facts {
                role: Role::MenuItem,
                ..Facts::button(label)
            },
            h_flex()
                .w_full()
                .min_w_0()
                .justify_between()
                .gap(px(space(SpaceStep::Md, cx)))
                .child(label)
                .children(keys.iter().cloned().map(Kbd::new)),
        )
    })
    .on_click(move |event, window, cx| run(event, window, cx));
    match checked {
        Some(checked) => item.checked(checked),
        None => item,
    }
}
fn split_control(kagan: &Kagan, focus: &FocusHandle, cx: &mut Context<Kagan>) -> AnyElement {
    let keys = bound_keys(&ToggleSplit, cx);
    let (label, tooltip) = if !kagan.layout.review.split {
        ("Side by side", format!("Side by side ({keys})"))
    } else if kagan.review_side_by_side(cx) {
        ("Inline", format!("Inline ({keys})"))
    } else {
        (
            "Inline",
            format!("Too narrow for side by side, showing inline ({keys})"),
        )
    };
    control(
        "review-split",
        Facts {
            selected: Some(kagan.layout.review.split),
            ..Facts::button(label)
        },
        Button::new("button-review-split")
            .ghost()
            .small()
            .icon(IconName::Columns2)
            .selected(kagan.layout.review.split)
            .accessibility_label(label)
            .tooltip(tooltip)
            .on_click({
                let focus = focus.clone();
                move |_, window, cx| {
                    window.focus(&focus, cx);
                    window.dispatch_action(Box::new(ToggleSplit), cx);
                }
            }),
    )
    .into_any_element()
}

fn preview_button(cx: &mut Context<Kagan>) -> AnyElement {
    control(
        "review-preview",
        Facts::button("Preview"),
        Button::new("button-review-preview")
            .ghost()
            .small()
            .icon(IconName::Eye)
            .accessibility_label("Preview")
            .tooltip("Preview")
            .on_click(cx.listener(|this, _, window, cx| {
                this.preview_review(window, cx);
            })),
    )
    .into_any_element()
}

pub(super) fn tool<A: Action + Clone>(
    id: &'static str,
    icon: IconName,
    label: &'static str,
    focus: &FocusHandle,
    action: A,
    cx: &App,
) -> AnyElement {
    let keys = bound_keys(&action, cx);
    let tooltip = if keys.is_empty() {
        label.to_owned()
    } else {
        format!("{label} ({keys})")
    };
    let focus = focus.clone();
    control(
        id,
        Facts::button(label),
        Button::new(ElementId::Name(format!("button-{id}").into()))
            .ghost()
            .small()
            .icon(icon)
            .accessibility_label(label)
            .tooltip(tooltip)
            .on_click(move |event, window, cx| {
                if matches!(event, ClickEvent::Mouse(_)) {
                    window.focus(&focus, cx);
                }
                window.dispatch_action(action.boxed_clone(), cx);
            }),
    )
    .into_any_element()
}
