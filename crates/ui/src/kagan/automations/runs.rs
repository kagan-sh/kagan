//! One automation's runs: the last few as a constellation on its row, the night of them as a
//! timeline on its page, and the plain list behind `All runs`.

use gpui_kit::component::ActiveTheme as _;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::tooltip::Tooltip;
use gpui_kit::component::{Sizable as _, h_flex, v_flex};
use gpui_kit::{
    AnyElement, App, Context, ElementId, InteractiveElement as _, IntoElement, ParentElement as _,
    StatefulInteractiveElement as _, Styled as _, div, px,
};
use kg_domain::{
    Automation, AutomationRun, FAILED_RUNS_LIMIT, Thread, ThreadStatus, Timestamp as At,
};

use super::Page;
use crate::design::{Diamond, almanac};
use crate::kagan::window::open_thread;
use crate::theme::{SpaceStep, TypeScale as _, space};
use crate::ui_observe::UiObserveExt as _;
use crate::ui_registry::Facts;

/// One run's diamond: filled when it settled fine, hatched when it failed, hollow while unsettled.
fn mark(run: &AutomationRun, threads: &[Thread]) -> Diamond {
    match result(run, threads) {
        Some(ThreadStatus::Error) => Diamond::Failed,
        Some(ThreadStatus::Idle) => Diamond::Ran,
        _ => Diamond::Next,
    }
}

fn result(run: &AutomationRun, threads: &[Thread]) -> Option<ThreadStatus> {
    threads
        .iter()
        .find(|thread| thread.id == run.thread_id)
        .map(|thread| thread.status)
}

/// The row's last runs, then the next one, in one quiet line at the row's end.
pub(super) fn constellation(automation: &Automation, threads: &[Thread], cx: &App) -> AnyElement {
    let last = last_line(automation, threads);
    let next = next_run(automation);
    // C37's constellation is at most seven diamonds: the last runs, then the next one.
    let keep = if next.is_some() { 6 } else { 7 };
    let runs = automation
        .runs
        .iter()
        .rev()
        .take(keep)
        .collect::<Vec<&AutomationRun>>()
        .into_iter()
        .rev();
    let marks = h_flex()
        .flex_shrink_0()
        .items_center()
        .gap(px(space(SpaceStep::Sm, cx)))
        .children(runs.map(|run| {
            let mark = mark(run, threads);
            let word = run_word(run, threads);
            div()
                .id(ElementId::Name(
                    format!("automation-mark-{}", run.thread_id).into(),
                ))
                .flex()
                .items_center()
                .ui_observe_as(Facts::label("Run", word.clone()))
                .tooltip(move |window, cx| Tooltip::new(word.clone()).build(window, cx))
                .child(Diamond::mark(mark, almanac::DIAMOND, cx))
                .into_any_element()
        }))
        .children(next.map(|at| {
            let word = format!("Next {}", when(at));
            div()
                .id(ElementId::Name(
                    format!("automation-next-{}", automation.id).into(),
                ))
                .flex()
                .items_center()
                .ui_observe_as(Facts::label("Next run", word.clone()))
                .tooltip(move |window, cx| Tooltip::new(word.clone()).build(window, cx))
                .child(Diamond::mark(Diamond::Next, almanac::DIAMOND, cx))
                .into_any_element()
        }));
    // The marks are the visible report; their row still says the last result in words, so a
    // failed start names its reason without a caption.
    let tip = last.clone();
    div()
        .id(ElementId::Name(
            format!("automation-last-{}", automation.id).into(),
        ))
        .flex_shrink_0()
        .ui_observe_as(Facts::label("Last run", last))
        .tooltip(move |window, cx| Tooltip::new(tip.clone()).build(window, cx))
        .child(marks)
        .into_any_element()
}

// The last run in words: why its start failed, how many failed in a row, or how it ended.
fn last_line(automation: &Automation, threads: &[Thread]) -> String {
    if let Some(error) = &automation.last_error {
        return format!("Last start failed: {error}");
    }
    if automation.failing {
        let streak = format!("{FAILED_RUNS_LIMIT} runs failed in a row");
        return if automation.paused {
            format!("Paused: {streak}")
        } else {
            streak
        };
    }
    automation.runs.last().map_or_else(
        || "No run yet".into(),
        |run| {
            let result = result_word(
                threads
                    .iter()
                    .find(|thread| thread.id == run.thread_id)
                    .map_or(ThreadStatus::Idle, |thread| thread.status),
            );
            format!("Last: {result}")
        },
    )
}

/// The page's night of runs: one hairline, the past runs where they fell, the next one at its end.
pub(super) fn timeline(
    automation: &Automation,
    threads: &[Thread],
    cx: &mut Context<Page>,
) -> AnyElement {
    let runs = automation
        .runs
        .iter()
        .rev()
        .take(10)
        .collect::<Vec<&AutomationRun>>()
        .into_iter()
        .rev()
        .collect::<Vec<&AutomationRun>>();
    let next = next_run(automation);
    let has_next = next.is_some();
    let marks = marks(automation, &runs, threads, cx);
    // The first run's date sits at the left and `next …` at the right; with no run yet the left
    // cell stays empty so the words still sit at the right, under the hollow diamond.
    let first = runs.first().map_or_else(String::new, |run| when(run.at));
    let labels = h_flex()
        .id("automation-timeline-labels")
        .ui_container()
        .w_full()
        .justify_between()
        .type_caption(cx)
        .text_color(cx.theme().muted_foreground)
        .child(div().child(first))
        .children(next.map(|at| div().child(format!("next {}", when(at)))));
    v_flex()
        .id("automation-timeline")
        .ui_container()
        .w_full()
        .gap(px(space(SpaceStep::Xs, cx)))
        .child(
            div()
                .relative()
                .w_full()
                .h(px(almanac::TIMELINE))
                .child(
                    div()
                        .absolute()
                        .left_0()
                        .right_0()
                        .top(px(almanac::TIMELINE_LINE))
                        .border_t_1()
                        .border_color(cx.theme().border),
                )
                .child(
                    h_flex()
                        .absolute()
                        .left_0()
                        .right_0()
                        .top_0()
                        .bottom_0()
                        .items_center()
                        .children(marks),
                ),
        )
        .children((!runs.is_empty() || has_next).then_some(labels))
        .into_any_element()
}

// The runs where they fell, then the next one at the line's end.
fn marks(
    automation: &Automation,
    runs: &[&AutomationRun],
    threads: &[Thread],
    cx: &mut Context<Page>,
) -> Vec<AnyElement> {
    let mut marks = vec![spacer(1)];
    for (index, run) in runs.iter().enumerate() {
        if let Some(previous) = index.checked_sub(1).and_then(|at| runs.get(at)) {
            marks.push(spacer(run.at.0 - previous.at.0));
        }
        let word = run_word(run, threads);
        let thread = run.thread_id.clone();
        let label = word.clone();
        marks.push(
            div()
                .id(ElementId::Name(
                    format!("automation-mark-{}", run.thread_id).into(),
                ))
                .w(px(almanac::TIMELINE_MARK))
                .h_full()
                .flex()
                .flex_shrink_0()
                .items_center()
                .justify_center()
                .cursor_pointer()
                .ui_observe_as(Facts::label("Run", word))
                .tooltip(move |window, cx| Tooltip::new(label.clone()).build(window, cx))
                .child(Diamond::mark(
                    mark(run, threads),
                    almanac::TIMELINE_DIAMOND,
                    cx,
                ))
                .on_click(cx.listener(move |_, _, _, cx| {
                    let thread = thread.clone();
                    cx.defer(move |cx| open_thread(&thread, cx));
                }))
                .into_any_element(),
        );
    }
    if let Some(at) = next_run(automation) {
        marks.push(spacer(
            runs.last().map_or(0, |last| at.0.saturating_sub(last.at.0)),
        ));
        let word = format!("Next {}", when(at));
        let label = word.clone();
        marks.push(
            div()
                .id(ElementId::Name(
                    format!("automation-next-{}", automation.id).into(),
                ))
                .w(px(almanac::TIMELINE_MARK))
                .h_full()
                .flex()
                .flex_shrink_0()
                .items_center()
                .justify_center()
                .ui_observe_as(Facts::label("Next run", word))
                .tooltip(move |window, cx| Tooltip::new(label.clone()).build(window, cx))
                .child(Diamond::mark(Diamond::Next, almanac::TIMELINE_DIAMOND, cx))
                .into_any_element(),
        );
        // With no run yet the next one alone stands at the line's right end (docs/look.md), so
        // only a line that already has a first run keeps a gap after it.
        if !runs.is_empty() {
            marks.push(spacer(1));
        }
    }
    marks
}

// A gap on the timeline: the room between two runs in proportion to the time between them, and
// at least one share, so two runs in the same minute never touch.
fn spacer(millis: i64) -> AnyElement {
    // A gap is the time between two runs in minutes, capped so one long silence cannot push
    // every other mark off the line.
    let minutes = u16::try_from((millis.max(0) / 60_000).clamp(1, 240)).unwrap_or(1);
    div().flex_grow(f32::from(minutes)).into_any_element()
}

/// The plain list of the last runs, behind `All runs`.
pub(super) fn all_runs(
    automation: &Automation,
    threads: &[Thread],
    opens: &[gpui_kit::FocusHandle],
    cx: &mut Context<Page>,
) -> AnyElement {
    let runs = automation
        .runs
        .iter()
        .rev()
        .take(10)
        .collect::<Vec<&AutomationRun>>();
    v_flex()
        .id(ElementId::Name(
            format!("automation-runs-{}", automation.id).into(),
        ))
        .ui_container()
        .w_full()
        .gap(px(space(SpaceStep::Sm, cx)))
        .child(
            div()
                .type_caption(cx)
                .text_color(cx.theme().muted_foreground)
                .child("Runs, newest first"),
        )
        .children(runs.into_iter().enumerate().map(|(index, run)| {
            let word = run_word(run, threads);
            let thread = run.thread_id.clone();
            let open = run.thread_id.clone();
            let focus = opens.get(index).cloned();
            let mut button = Button::new(ElementId::Name(
                format!("button-automation-open-{open}").into(),
            ))
            .small()
            .ghost()
            .label("Open")
            .on_click(cx.listener(move |_, _, _, cx| {
                let thread = thread.clone();
                cx.defer(move |cx| open_thread(&thread, cx));
            }));
            if let Some(handle) = &focus {
                button = button.track_focus(handle);
            }
            h_flex()
                .w_full()
                .items_center()
                .gap(px(space(SpaceStep::Sm, cx)))
                .type_caption(cx)
                .child(
                    div()
                        .id(ElementId::Name(
                            format!("automation-run-{}", run.thread_id).into(),
                        ))
                        .flex_1()
                        .min_w_0()
                        .ui_observe_as(Facts::label("Run", word.clone()))
                        .child(word),
                )
                .child(super::super::controls::reported(
                    format!("automation-open-{}", run.thread_id),
                    Facts {
                        focus: focus.clone(),
                        ..Facts::button("Open thread")
                    },
                    button,
                ))
                .into_any_element()
        }))
        .into_any_element()
}

/// The next run's instant, unless the automation is paused or has already run its one time.
pub(super) fn next_run(automation: &Automation) -> Option<At> {
    if automation.paused {
        return None;
    }
    automation.next_at
}

/// One run as a person reads it: when it started, how long its thread ran, and how it ended.
pub(super) fn run_word(run: &AutomationRun, threads: &[Thread]) -> String {
    let thread = threads.iter().find(|thread| thread.id == run.thread_id);
    let result = thread.map_or("its thread is gone", |thread| result_word(thread.status));
    let manual = if run.manual { " · Run now" } else { "" };
    match thread {
        Some(thread) => format!(
            "{} · {} · {result}{manual}",
            when(run.at),
            lasted(thread.updated_at.0.saturating_sub(run.at.0))
        ),
        None => format!("{} · {result}{manual}", when(run.at)),
    }
}

/// How long a run's thread took, in the roughest unit that still says something.
fn lasted(millis: i64) -> String {
    match millis {
        millis if millis < 60_000 => format!("{} s", (millis / 1_000).max(0)),
        millis if millis < 3_600_000 => format!("{} min", millis / 60_000),
        millis => format!("{} h", millis / 3_600_000),
    }
}

pub(super) fn result_word(status: ThreadStatus) -> &'static str {
    match status {
        ThreadStatus::Error => "failed",
        ThreadStatus::Starting | ThreadStatus::Active => "running",
        ThreadStatus::Pending => "waiting",
        ThreadStatus::Stopping => "stopping",
        ThreadStatus::Idle => "done",
    }
}

/// A local time, read the way a person says it.
pub(super) fn when(at: At) -> String {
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

#[cfg(test)]
mod tests {
    use super::lasted;

    #[test]
    fn a_run_lasts_in_the_one_unit_a_person_reads() {
        assert_eq!(lasted(286_000), "4 min");
        assert_eq!(lasted(45_000), "45 s");
        assert_eq!(lasted(7_200_000), "2 h");
    }
}
