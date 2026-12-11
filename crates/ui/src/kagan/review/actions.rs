use super::super::controls::{bound_keys, bound_strokes, control};
use super::{
    FindInDiff, Kagan, NextChange, NextFile, PrevChange, PrevFile, Review, ToggleSplit, ToggleWrap,
};

use crate::design::{IconButton, SpaceScale as _, SpaceStep, fixed, space};
use crate::ui_registry::Facts;
use gpui_kit::assets::IconName;
use gpui_kit::component::checkbox::Checkbox;
use gpui_kit::component::kbd::Kbd;
use gpui_kit::component::menu::PopupMenuItem;
use gpui_kit::component::{ActiveTheme as _, Disableable as _, h_flex};
use gpui_kit::{
    Action, AnyElement, App, ClickEvent, Context, ElementId, FocusHandle, IntoElement, Keystroke,
    ParentElement as _, Role, Styled as _, Window, div, px,
};

impl Kagan {
    pub(super) fn review_actions(&self, review: &Review, cx: &mut Context<Self>) -> AnyElement {
        let viewed = self.is_viewed(&review.path, cx);
        let focus = &review.focus;
        h_flex()
            .flex_none()
            .items_center()
            .gap_sm(cx)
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
            .child(div().w_px().h(px(fixed::RULE_HEIGHT)).bg(cx.theme().border))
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
        IconButton::new(
            "button-review-more",
            IconName::Ellipsis,
            "More review options",
        )
        .tooltip("Find, wrap lines, files")
        .menu(move |menu, _, _| {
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
    let mut button = IconButton::new("button-review-split", IconName::Columns2, label)
        .tooltip(tooltip)
        .on_click({
            let focus = focus.clone();
            move |_, window, cx| {
                window.focus(&focus, cx);
                window.dispatch_action(Box::new(ToggleSplit), cx);
            }
        });
    if kagan.layout.review.split {
        button = button.selected();
    }
    control(
        "review-split",
        Facts {
            selected: Some(kagan.layout.review.split),
            ..Facts::button(label)
        },
        button,
    )
    .into_any_element()
}

fn preview_button(cx: &mut Context<Kagan>) -> AnyElement {
    control(
        "review-preview",
        Facts::button("Preview"),
        IconButton::new("button-review-preview", IconName::Eye, "Preview").on_click(cx.listener(
            |this, _, window, cx| {
                this.preview_review(window, cx);
            },
        )),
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
        IconButton::new(format!("button-{id}"), icon, label)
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
