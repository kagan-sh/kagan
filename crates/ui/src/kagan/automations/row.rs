//! One automation's row: what it is, when it runs next, how its last run ended, and its history.

use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::tooltip::Tooltip;
use gpui_kit::component::{ActiveTheme as _, Sizable as _, h_flex, v_flex};
use gpui_kit::{
    AnyElement, Context, InteractiveElement as _, IntoElement, ParentElement as _,
    StatefulInteractiveElement as _, Styled as _, div, px,
};
use kg_domain::{Automation, FAILED_RUNS_LIMIT, ThreadStatus, Timestamp as At, program_label};

use super::Page;
use crate::kagan::controls::control;
use crate::kagan::window::open_thread;
use crate::theme::{SpaceStep, Tone, TypeScale as _, space};
use crate::ui_observe::UiObserveExt as _;
use crate::ui_registry::Facts;

pub(super) fn automation_row(
    page: &Page,
    automation: &Automation,
    expanded: bool,
    cx: &mut Context<Page>,
) -> AnyElement {
    let muted = cx.theme().muted_foreground;
    let (result, failed) = last_line(automation, cx);
    let next = next_run(automation);
    let mut row = v_flex()
        .w_full()
        .gap(px(space(SpaceStep::Sm, cx)))
        .p(px(space(SpaceStep::Md, cx)))
        .rounded(cx.theme().radius)
        .border_1()
        .border_color(cx.theme().border)
        .bg(cx.theme().group_box)
        .child(
            h_flex()
                .w_full()
                .flex_wrap()
                .gap(px(space(SpaceStep::Sm, cx)))
                .items_start()
                .child(identity(page, automation, cx))
                .child(controls(automation, cx)),
        )
        .child(
            h_flex()
                .w_full()
                .gap(px(space(SpaceStep::Lg, cx)))
                .child(
                    div()
                        .id(gpui_kit::ElementId::Name(
                            format!("automation-next-{}", automation.id).into(),
                        ))
                        .flex_shrink_0()
                        .type_caption(cx)
                        .text_color(if automation.paused {
                            muted
                        } else {
                            cx.theme().foreground
                        })
                        .ui_observe_as(Facts::label("Next run", next.clone()))
                        .child(next),
                )
                .child(
                    div()
                        .id(gpui_kit::ElementId::Name(
                            format!("automation-last-{}", automation.id).into(),
                        ))
                        .flex_1()
                        .min_w_0()
                        .type_caption(cx)
                        .text_color(if failed {
                            Tone::Failed.color(cx)
                        } else {
                            muted
                        })
                        .overflow_hidden()
                        .text_ellipsis()
                        .whitespace_nowrap()
                        .ui_observe_as(Facts::label("Last run", result.clone()))
                        .tooltip({
                            let result = result.clone();
                            move |window, cx| Tooltip::new(result.clone()).build(window, cx)
                        })
                        .child(result),
                ),
        );
    if expanded {
        row = row.child(history_rows(automation, cx));
    }
    row.into_any_element()
}

// The name, the one muted line that says what it is, and the start of its text.
fn identity(page: &Page, automation: &Automation, cx: &Context<Page>) -> AnyElement {
    let muted = cx.theme().muted_foreground;
    let text = snippet(automation);
    v_flex()
        .flex_1()
        .min_w(px(200.))
        .gap_0p5()
        .child(
            div()
                .id(gpui_kit::ElementId::Name(
                    format!("automation-{}", automation.id).into(),
                ))
                .type_body(cx)
                .font_weight(gpui_kit::FontWeight::SEMIBOLD)
                .ui_observe_as(Facts {
                    role: gpui_kit::Role::Label,
                    ..Facts::button(automation.name.clone())
                })
                .child(automation.name.clone()),
        )
        .child(
            div()
                .type_caption(cx)
                .text_color(muted)
                .overflow_hidden()
                .text_ellipsis()
                .whitespace_nowrap()
                .child(meta(page, automation)),
        )
        .child(
            div()
                .id(gpui_kit::ElementId::Name(
                    format!("automation-text-{}", automation.id).into(),
                ))
                .type_caption(cx)
                .text_color(muted)
                .overflow_hidden()
                .text_ellipsis()
                .whitespace_nowrap()
                .ui_observe_as(Facts::label("Text", text.clone()))
                .child(text),
        )
        .into_any_element()
}

// The five buttons one automation has, at the row's right.
fn controls(automation: &Automation, cx: &mut Context<Page>) -> AnyElement {
    let id = automation.id.clone();
    let paused = automation.paused;
    let toggle = if paused { "Resume" } else { "Pause" };
    let toggle_automation = automation.clone();
    let edit_automation = automation.clone();
    let history = automation.id.clone();
    let delete = automation.id.clone();
    h_flex()
        .flex_shrink_0()
        .gap(px(space(SpaceStep::Xs, cx)))
        .child(action(
            format!("automation-run-{}", automation.id),
            "Run now",
            cx,
            {
                let id = id.clone();
                move |this: &mut Page, window, cx| this.run_now(id.clone(), window, cx)
            },
        ))
        .child(action(
            format!("automation-pause-{}", automation.id),
            toggle,
            cx,
            move |this: &mut Page, window, cx| {
                let automation = toggle_automation.clone();
                this.toggle(&automation, window, cx);
            },
        ))
        .child(action(
            format!("automation-history-{}", automation.id),
            "History",
            cx,
            move |this: &mut Page, _window, cx| this.expand(history.clone(), cx),
        ))
        .child(action(
            format!("automation-edit-{}", automation.id),
            "Edit",
            cx,
            move |this: &mut Page, window, cx| {
                let automation = edit_automation.clone();
                this.edit(&automation, window, cx);
            },
        ))
        .child(action(
            format!("automation-delete-{}", automation.id),
            "Delete",
            cx,
            move |this: &mut Page, window, cx| this.delete(delete.clone(), window, cx),
        ))
        .into_any_element()
}

fn action(
    id: String,
    label: &'static str,
    cx: &mut Context<Page>,
    run: impl Fn(&mut Page, &mut gpui_kit::Window, &mut Context<Page>) + 'static,
) -> impl IntoElement {
    let button = Button::new(gpui_kit::ElementId::Name(format!("button-{id}").into()))
        .small()
        .outline()
        .label(label)
        .on_click(cx.listener(move |this, _, window, cx| run(this, window, cx)));
    control(id, Facts::button(label), button)
}

fn meta(page: &Page, automation: &Automation) -> String {
    format!(
        "{} · {} · {} · {}",
        page.project_name(&automation.project_id),
        automation.time.describe(),
        program_label(&automation.program),
        super::environment_label(&automation.environment)
    )
}

fn snippet(automation: &Automation) -> String {
    let text = automation
        .body
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ");
    if text.chars().count() > 90 {
        let mut cut: String = text.chars().take(90).collect();
        cut.push('…');
        cut
    } else {
        text
    }
}

fn next_run(automation: &Automation) -> String {
    if automation.paused {
        return "Paused".into();
    }
    match automation.next_at {
        Some(at) => format!("Next {}", when(at)),
        None => "Done".into(),
    }
}

// Why the last start failed, or how its run's thread ended.
fn last_line(automation: &Automation, cx: &Context<Page>) -> (String, bool) {
    let mut notes = Vec::new();
    if automation.failing {
        let streak = format!("{FAILED_RUNS_LIMIT} runs failed in a row");
        notes.push(if automation.paused {
            format!("Paused: {streak}")
        } else {
            streak
        });
    }
    if let Some(error) = &automation.last_error {
        notes.push(format!("Last start failed: {error}"));
    }
    if notes.is_empty() {
        (last_result(automation, cx), false)
    } else {
        (notes.join(" · "), true)
    }
}

fn last_result(automation: &Automation, cx: &Context<Page>) -> String {
    let threads = kg_core::Workspace::global(cx).read(cx).sidebar(cx).threads;
    automation
        .runs
        .last()
        .and_then(|run| threads.iter().find(|thread| thread.id == run.thread_id))
        .map_or_else(
            || "No run yet".into(),
            |thread| format!("Last: {}", result_word(thread.status)),
        )
}

fn result_word(status: ThreadStatus) -> &'static str {
    match status {
        ThreadStatus::Error => "failed",
        ThreadStatus::Starting | ThreadStatus::Active => "running",
        ThreadStatus::Pending => "waiting",
        ThreadStatus::Stopping => "stopping",
        ThreadStatus::Idle => "done",
    }
}

fn history_rows(automation: &Automation, cx: &mut Context<Page>) -> AnyElement {
    let muted = cx.theme().muted_foreground;
    let threads = kg_core::Workspace::global(cx).read(cx).sidebar(cx).threads;
    let runs = automation.runs.iter().rev().take(10).collect::<Vec<_>>();
    v_flex()
        .id(gpui_kit::ElementId::Name(
            format!("automation-runs-{}", automation.id).into(),
        ))
        .ui_container()
        .w_full()
        .gap_1()
        .pt(px(space(SpaceStep::Sm, cx)))
        .border_t_1()
        .border_color(cx.theme().border)
        .child(
            div()
                .type_caption(cx)
                .text_color(muted)
                .child("Runs, newest first"),
        )
        .children(runs.into_iter().map(|run| {
            let thread = threads.iter().find(|thread| thread.id == run.thread_id);
            let result = thread.map_or("its thread is gone", |thread| result_word(thread.status));
            let manual = if run.manual { " · Run now" } else { "" };
            let open = run.thread_id.clone();
            h_flex()
                .w_full()
                .gap(px(space(SpaceStep::Sm, cx)))
                .type_caption(cx)
                .child(
                    div()
                        .id(gpui_kit::ElementId::Name(
                            format!("automation-run-{}", run.thread_id).into(),
                        ))
                        .ui_observe_as(Facts::label("Run", format!("{} · {result}", when(run.at))))
                        .child(format!("{} · {result}{manual}", when(run.at))),
                )
                .child(control(
                    format!("automation-open-{}", run.thread_id),
                    Facts::button("Open thread"),
                    Button::new(gpui_kit::ElementId::Name(
                        format!("button-automation-open-{}", run.thread_id).into(),
                    ))
                    .small()
                    .ghost()
                    .label("Open")
                    .on_click(cx.listener(move |_, _, _, cx| {
                        let open = open.clone();
                        cx.defer(move |cx| open_thread(&open, cx));
                    })),
                ))
                .into_any_element()
        }))
        .into_any_element()
}

// A local time, read the way a person says it.
fn when(at: At) -> String {
    let zone = jiff::tz::TimeZone::system();
    let Some(zoned) = jiff::Timestamp::from_millisecond(at.0)
        .ok()
        .map(|at| at.to_zoned_datetime(zone.clone()))
    else {
        return String::new();
    };
    let now = jiff::Timestamp::now().to_zoned_datetime(zone);
    let date = zoned.date();
    let clock = zoned.strftime("%H:%M").to_string();
    let tomorrow = now.date().checked_add(jiff::Span::new().days(1)).ok();
    if date == now.date() {
        format!("today {clock}")
    } else if Some(date) == tomorrow {
        format!("tomorrow {clock}")
    } else {
        let week = now.date().checked_add(jiff::Span::new().days(7)).ok();
        if week.is_some_and(|limit| date <= limit) {
            zoned.strftime("%a %H:%M").to_string()
        } else {
            zoned.strftime("%b %d %H:%M").to_string()
        }
    }
}
