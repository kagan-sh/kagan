use gpui::prelude::FluentBuilder as _;
use gpui::{
    AnyElement, App, Context, ElementId, InteractiveElement as _, IntoElement, ParentElement as _,
    StatefulInteractiveElement as _, Styled, Window, div, px,
};
use kg_domain::{ModeRisk, ThreadOption, ThreadOptionValue, is_approve_all_mode};
use kg_kit::component::input::Input;
use kg_kit::component::{ActiveTheme as _, IconName, h_flex, v_flex};
use kg_ui_shared::design::{Button, radius};
use kg_ui_shared::theme::TypeScale as _;
use kg_ui_shared::ui_observe::UiObserveExt as _;
use kg_ui_shared::ui_registry::Facts;

use super::composer::{
    attachment_from_workspace_file, effort_option, mode_option, model_option, toggle_options,
};
use super::host::{ComposerSheet, PendingModeConfirm, PhoneHost};
use super::widgets::{CTA, PhoneExt as _, TAP, grouped, icon, soft_search_field, stacked};

pub(super) fn render_composer_sheet<H: PhoneHost>(
    host: &H,
    sheet: &ComposerSheet,
    window: &mut Window,
    cx: &mut Context<H>,
) -> AnyElement {
    let options = host
        .model()
        .active_transcript()
        .map_or(&[][..], |t| t.options.as_slice());
    let working = host
        .model()
        .active_thread_id()
        .is_some_and(|id| host.model().is_thread_working(id));
    match sheet {
        ComposerSheet::Mode { pending } => {
            render_mode_sheet(options, working, pending.as_ref(), cx)
        }
        ComposerSheet::ModelEffort => render_model_effort_sheet(options, window, cx),
        ComposerSheet::Attach => render_attach_menu_sheet(cx),
        ComposerSheet::WorkspaceFiles => render_workspace_files_sheet(host, cx),
    }
}

fn render_mode_sheet<H: PhoneHost>(
    options: &[ThreadOption],
    working: bool,
    pending: Option<&PendingModeConfirm>,
    cx: &mut Context<H>,
) -> AnyElement {
    if let Some(confirm) = pending {
        return render_mode_confirm_step(confirm, working, cx);
    }
    let Some(option) = mode_option(options) else {
        return v_flex()
            .gap(px(12.0))
            .child(div().title_ink(cx).child("Approval mode"))
            .child(
                div()
                    .cap_dim(cx)
                    .child("This agent does not expose approval modes."),
            )
            .into_any_element();
    };
    let (standard, risky): (Vec<&ThreadOptionValue>, Vec<&ThreadOptionValue>) =
        option.values.iter().partition(|val| !is_risky_value(val));
    let rows: Vec<AnyElement> = standard
        .into_iter()
        .map(|val| mode_option_row(option, val, false, cx))
        .collect();
    let risky_rows: Vec<AnyElement> = risky
        .into_iter()
        .map(|val| mode_option_row(option, val, true, cx))
        .collect();
    let mut body = v_flex()
        .gap(px(12.0))
        .child(div().title_ink(cx).child("Approval mode"))
        .child(grouped("phone-mode-list", stacked(rows, cx), cx));
    if !risky_rows.is_empty() {
        let warn = cx.theme().warning;
        body = body
            .child(
                h_flex()
                    .w_full()
                    .items_center()
                    .gap(px(8.0))
                    .child(div().grow().h(px(1.0)).bg(cx.theme().border))
                    .child(
                        h_flex()
                            .gap(px(4.0))
                            .px(px(8.0))
                            .py(px(2.0))
                            .rounded_full()
                            .bg(warn.opacity(0.16))
                            .items_center()
                            .child(icon(IconName::TriangleAlert, 12.0, warn))
                            .child(
                                div()
                                    .type_caption(cx)
                                    .strong()
                                    .text_color(warn)
                                    .child("No prompts"),
                            ),
                    )
                    .child(div().grow().h(px(1.0)).bg(cx.theme().border)),
            )
            .child(grouped(
                "phone-mode-risky-list",
                stacked(risky_rows, cx),
                cx,
            ));
    }
    body.child(
        Button::secondary("phone-mode-cancel", "Cancel")
            .fill()
            .h(px(TAP))
            .on_click(cx.listener(|this, _, _, cx| this.close_composer_sheet(cx))),
    )
    .into_any_element()
}

fn is_risky_value(val: &ThreadOptionValue) -> bool {
    ModeRisk::of(&val.value, &val.name) || is_approve_all_mode(&val.value)
}

fn option_choice_shell(
    id: String,
    val: &ThreadOptionValue,
    selected: bool,
    risky: bool,
    cx: &App,
) -> kg_ui_shared::ui_registry::Observed<gpui::Stateful<gpui::Div>> {
    let warn = cx.theme().warning;
    h_flex()
        .id(ElementId::Name(id.into()))
        .flex_none()
        .w_full()
        .min_h(px(50.0))
        .px(px(14.0))
        .py(px(10.0))
        .gap(px(10.0))
        .items_center()
        .cursor_pointer()
        .ui_observe_as(Facts {
            selected: Some(selected),
            ..Facts::button(val.name.clone())
        })
        .when(risky, |row| {
            row.child(icon(IconName::TriangleAlert, 16.0, warn))
        })
        .child(
            v_flex()
                .grow()
                .gap(px(2.0))
                .child(
                    div()
                        .type_body(cx)
                        .strong()
                        .text_color(if risky { warn } else { cx.theme().foreground })
                        .ellipsis()
                        .child(val.name.clone()),
                )
                .when_some(val.description.clone(), |col, desc| {
                    col.child(div().cap_dim(cx).line().child(desc))
                }),
        )
        .when(selected, |row| {
            row.child(icon(IconName::Check, 17.0, cx.theme().action))
        })
}

fn mode_option_row<H: PhoneHost>(
    option: &ThreadOption,
    val: &ThreadOptionValue,
    risky: bool,
    cx: &mut Context<H>,
) -> AnyElement {
    let selected = option.value == val.value;
    let opt_id = option.id.clone();
    let val_id = val.value.clone();
    let val_name = val.name.clone();
    option_choice_shell(
        format!("phone-mode-opt-{}", val.value),
        val,
        selected,
        risky,
        cx,
    )
    .on_click(cx.listener(move |this, _, _, cx| {
        this.pick_mode_option(opt_id.clone(), val_id.clone(), val_name.clone(), risky, cx);
    }))
    .into_any_element()
}

fn render_mode_confirm_step<H: PhoneHost>(
    confirm: &PendingModeConfirm,
    working: bool,
    cx: &mut Context<H>,
) -> AnyElement {
    let warn = cx.theme().warning;
    let title = if confirm.risky {
        format!("Turn on {}?", confirm.name)
    } else {
        format!("Switch to {}?", confirm.name)
    };
    let description = if confirm.risky {
        format!(
            "{} lets the agent run commands and edit files without asking first. Remote host approval may be requested.",
            confirm.name
        )
    } else {
        "Apply now switches immediately for this turn. Next message keeps the current turn uninterrupted."
            .to_owned()
    };
    let opt_now = confirm.option.clone();
    let val_now = confirm.value.clone();
    let opt_next = confirm.option.clone();
    let val_next = confirm.value.clone();
    let name_next = confirm.name.clone();
    let risky = confirm.risky;
    v_flex()
        .gap(px(12.0))
        .child(
            h_flex()
                .gap(px(8.0))
                .items_center()
                .when(risky, |row| {
                    row.child(icon(IconName::TriangleAlert, 18.0, warn))
                })
                .child(div().title_ink(cx).child(title)),
        )
        .child(div().body_ink(cx).dim(cx).line().child(description))
        .child(
            Button::primary(
                "phone-mode-apply-now",
                if working { "Apply now" } else { "Confirm" },
            )
            .fill()
            .h(px(CTA))
            .on_click(cx.listener(move |this, _, _, cx| {
                this.apply_thread_option(opt_now.clone(), val_now.clone(), cx);
            })),
        )
        .when(working, |col| {
            col.child(
                Button::secondary("phone-mode-apply-next", "Next message")
                    .fill()
                    .h(px(CTA))
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.queue_mode_switch(
                            opt_next.clone(),
                            val_next.clone(),
                            name_next.clone(),
                            risky,
                            cx,
                        );
                    })),
            )
        })
        .child(
            Button::secondary("phone-mode-confirm-cancel", "Cancel")
                .fill()
                .h(px(TAP))
                .on_click(cx.listener(|this, _, _, cx| this.close_composer_sheet(cx))),
        )
        .into_any_element()
}

fn render_effort_segmented<H: PhoneHost>(eff: &ThreadOption, cx: &mut Context<H>) -> AnyElement {
    let scroll = eff.values.len() > 4;
    let segments: Vec<AnyElement> = eff
        .values
        .iter()
        .map(|val| {
            let selected = eff.value == val.value;
            let opt_id = eff.id.clone();
            let val_id = val.value.clone();
            h_flex()
                .id(ElementId::Name(
                    format!("phone-effort-{}", val.value).into(),
                ))
                .when(scroll, |el| el.flex_none().px(px(12.0)))
                .when(!scroll, |el| el.flex_1().min_w_0().px(px(6.0)))
                .h(px(36.0))
                .items_center()
                .justify_center()
                .rounded(px(radius(cx) - 2.0))
                .cursor_pointer()
                .when(selected, |el| {
                    el.bg(cx.theme().background)
                        .border_1()
                        .border_color(cx.theme().border)
                })
                .ui_observe_as(Facts {
                    selected: Some(selected),
                    ..Facts::button(val.name.clone())
                })
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.apply_thread_option(opt_id.clone(), val_id.clone(), cx);
                }))
                .child(
                    div()
                        .type_caption(cx)
                        .strong()
                        .text_color(if selected {
                            cx.theme().foreground
                        } else {
                            cx.theme().muted_foreground
                        })
                        .whitespace_nowrap()
                        .child(val.name.clone()),
                )
                .into_any_element()
        })
        .collect();
    v_flex()
        .gap(px(6.0))
        .child(div().cap_dim(cx).strong().child(eff.name.clone()))
        .child(
            h_flex()
                .id("phone-effort-segmented")
                .w_full()
                .min_h(px(TAP))
                .p(px(4.0))
                .gap(px(4.0))
                .items_center()
                .rounded(px(radius(cx)))
                .border_1()
                .border_color(cx.theme().border)
                .bg(cx.theme().muted)
                .when(scroll, |el| {
                    el.overflow_x_scroll().restrict_scroll_to_axis()
                })
                .children(segments),
        )
        .into_any_element()
}

fn render_model_effort_sheet<H: PhoneHost>(
    options: &[ThreadOption],
    _window: &mut Window,
    cx: &mut Context<H>,
) -> AnyElement {
    let effort = effort_option(options);
    let model = model_option(options);
    let toggles = toggle_options(options);
    let mut col = v_flex()
        .gap(px(14.0))
        .child(div().title_ink(cx).child("Model & effort"));

    if let Some(eff) = effort
        && !eff.values.is_empty()
    {
        col = col.child(render_effort_segmented(eff, cx));
    }

    if let Some(model_opt) = model {
        col = col.child(render_model_list_section(model_opt, cx));
    }

    if !toggles.is_empty() {
        let rows: Vec<AnyElement> = toggles
            .into_iter()
            .filter_map(|opt| render_toggle_option_row(opt, cx))
            .collect();
        if !rows.is_empty() {
            col = col.child(grouped("phone-option-toggles", stacked(rows, cx), cx));
        }
    }

    col.child(
        Button::secondary("phone-model-done", "Done")
            .fill()
            .h(px(TAP))
            .on_click(cx.listener(|this, _, _, cx| this.close_composer_sheet(cx))),
    )
    .into_any_element()
}

fn render_model_list_section<H: PhoneHost>(
    model_opt: &ThreadOption,
    cx: &mut Context<H>,
) -> AnyElement {
    let rows: Vec<AnyElement> = model_opt
        .values
        .iter()
        .map(|val| {
            let selected = model_opt.value == val.value;
            let opt_id = model_opt.id.clone();
            let val_id = val.value.clone();
            option_choice_shell(
                format!("phone-model-opt-{}", val.value),
                val,
                selected,
                false,
                cx,
            )
            .on_click(cx.listener(move |this, _, _, cx| {
                this.apply_thread_option(opt_id.clone(), val_id.clone(), cx);
            }))
            .into_any_element()
        })
        .collect();
    v_flex()
        .gap(px(6.0))
        .child(div().cap_dim(cx).strong().child(model_opt.name.clone()))
        .child(
            v_flex()
                .id("phone-model-scroll")
                .max_h(px(260.0))
                .overflow_y_scroll()
                .restrict_scroll_to_axis()
                .child(grouped("phone-model-list", stacked(rows, cx), cx)),
        )
        .into_any_element()
}

fn render_toggle_option_row<H: PhoneHost>(
    opt: &ThreadOption,
    cx: &mut Context<H>,
) -> Option<AnyElement> {
    let current = opt.current()?;
    let next = opt
        .values
        .iter()
        .find(|val| val.value != opt.value)
        .unwrap_or(current);
    let opt_id = opt.id.clone();
    let next_val = next.value.clone();
    Some(
        h_flex()
            .id(ElementId::Name(
                format!("phone-opt-toggle-{}", opt.id).into(),
            ))
            .w_full()
            .min_h(px(TAP))
            .px(px(14.0))
            .gap(px(10.0))
            .items_center()
            .cursor_pointer()
            .ui_observe_as(Facts::button(format!("{}: {}", opt.name, current.name)))
            .on_click(cx.listener(move |this, _, _, cx| {
                this.apply_thread_option(opt_id.clone(), next_val.clone(), cx);
            }))
            .child(div().grow().body_ink(cx).ellipsis().child(opt.name.clone()))
            .child(
                div()
                    .type_caption(cx)
                    .strong()
                    .text_color(cx.theme().action)
                    .child(current.name.clone()),
            )
            .into_any_element(),
    )
}

fn render_attach_menu_sheet<H: PhoneHost>(cx: &mut Context<H>) -> AnyElement {
    let file_row = sheet_choice_row(
        "phone-attach-workspace-file",
        IconName::FileText,
        "Workspace file",
        "Attach a file from this thread's repository",
        cx,
    )
    .on_click(cx.listener(|this, _, window, cx| {
        this.open_workspace_files_sheet(window, cx);
    }))
    .into_any_element();

    let photo_row = sheet_choice_row(
        "phone-attach-photo-library",
        IconName::Frame,
        "Photo library",
        "Pick an image from your iPhone Photos",
        cx,
    )
    .on_click(cx.listener(|this, _, window, cx| {
        this.pick_photo_attachment(window, cx);
    }))
    .into_any_element();

    v_flex()
        .gap(px(12.0))
        .child(div().title_ink(cx).child("Attach to message"))
        .child(grouped(
            "phone-attach-options",
            stacked(vec![file_row, photo_row], cx),
            cx,
        ))
        .child(
            Button::secondary("phone-attach-cancel", "Cancel")
                .fill()
                .h(px(TAP))
                .on_click(cx.listener(|this, _, _, cx| this.close_composer_sheet(cx))),
        )
        .into_any_element()
}

fn sheet_choice_row(
    id: &'static str,
    glyph: IconName,
    title: &'static str,
    subtitle: &'static str,
    cx: &App,
) -> kg_ui_shared::ui_registry::Observed<gpui::Stateful<gpui::Div>> {
    h_flex()
        .id(id)
        .w_full()
        .min_h(px(56.0))
        .px(px(14.0))
        .py(px(10.0))
        .gap(px(12.0))
        .items_center()
        .cursor_pointer()
        .ui_observe_as(Facts::button(title))
        .child(
            h_flex()
                .size(px(34.0))
                .flex_none()
                .items_center()
                .justify_center()
                .rounded(px(radius(cx)))
                .bg(cx.theme().action.opacity(0.14))
                .child(icon(glyph, 16.0, cx.theme().action)),
        )
        .child(
            v_flex()
                .grow()
                .gap(px(2.0))
                .child(div().body_ink(cx).strong().child(title))
                .child(div().cap_dim(cx).child(subtitle)),
        )
        .child(icon(
            IconName::ChevronRight,
            15.0,
            cx.theme().muted_foreground,
        ))
}

fn render_workspace_files_sheet<H: PhoneHost>(host: &H, cx: &mut Context<H>) -> AnyElement {
    let query = host.file_filter_query().trim().to_ascii_lowercase();
    let files = host.workspace_files();
    let filtered: Vec<&String> = files
        .iter()
        .filter(|path| query.is_empty() || path.to_ascii_lowercase().contains(&query))
        .take(60)
        .collect();
    let rows: Vec<AnyElement> = filtered
        .into_iter()
        .enumerate()
        .map(|(index, path)| {
            let full = path.clone();
            let name = path.rsplit('/').next().unwrap_or(path).to_owned();
            let dir = path.rsplit_once('/').map(|(d, _)| d.to_owned());
            h_flex()
                .id(ElementId::Name(format!("phone-ws-file-{index}").into()))
                .flex_none()
                .w_full()
                .min_h(px(TAP))
                .px(px(14.0))
                .py(px(8.0))
                .gap(px(10.0))
                .items_center()
                .cursor_pointer()
                .ui_observe_as(Facts::button(full.clone()))
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.stage_attachment(attachment_from_workspace_file(&full), cx);
                    this.close_composer_sheet(cx);
                }))
                .child(icon(IconName::FileText, 15.0, cx.theme().muted_foreground))
                .child(
                    v_flex()
                        .grow()
                        .gap(px(1.0))
                        .child(div().body_ink(cx).ellipsis().child(name))
                        .when_some(dir, |col, d| {
                            col.child(div().cap_dim(cx).ellipsis().child(d))
                        }),
                )
                .into_any_element()
        })
        .collect();
    let search_bar = soft_search_field(
        Input::new(host.file_filter_input()).aria_label("Filter workspace files"),
        None,
        cx,
    );
    v_flex()
        .gap(px(12.0))
        .child(div().title_ink(cx).child("Workspace files"))
        .child(search_bar)
        .child(if host.loading_workspace_files() && files.is_empty() {
            div()
                .py(px(16.0))
                .cap_dim(cx)
                .text_center()
                .child("Loading workspace files…")
                .into_any_element()
        } else if rows.is_empty() {
            div()
                .py(px(16.0))
                .cap_dim(cx)
                .text_center()
                .child("No matching files found.")
                .into_any_element()
        } else {
            v_flex()
                .id("phone-ws-files-scroll")
                .max_h(px(300.0))
                .overflow_y_scroll()
                .restrict_scroll_to_axis()
                .child(grouped("phone-ws-files-list", stacked(rows, cx), cx))
                .into_any_element()
        })
        .child(
            Button::secondary("phone-ws-files-cancel", "Cancel")
                .fill()
                .h(px(TAP))
                .on_click(cx.listener(|this, _, _, cx| this.close_composer_sheet(cx))),
        )
        .into_any_element()
}
