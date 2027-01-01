use gpui::{
    AnyElement, App, Context, InteractiveElement as _, IntoElement, ParentElement as _,
    StatefulInteractiveElement as _, Styled as _, div,
};
use kg_domain::{
    Op, OpResult, PreferenceOp, ProgramOp, ProjectId, ProjectKind, SettingsOp, ThreadId,
};
use kg_kit::component::{ActiveTheme as _, Icon, IconName, Sizable as _, h_flex, v_flex};
use serde_json::json;

use super::Kagan;
use crate::design::SpaceScale as _;
use crate::kagan::actions::AddProject;
use crate::kagan::controls::dispatch;
use crate::kagan::toast::state::Toast;
use crate::theme::TypeScale as _;
use crate::ui_observe::UiObserveExt as _;

const STEPS: usize = 5;
const INSTALL_HINT: &str = "https://github.com/kagan-sh/kagan/blob/main/book/src/start.md";
// The one list of what a plugin adds: the guide's last step and the Installed page's empty state
// both draw it, so the two screens cannot say different things.
pub(in crate::kagan) const PLUGIN_ADDS: &str = "Plugins add panels, pages, commands and tools.";

pub(super) fn guide_visible(loaded: bool, pref: Option<bool>) -> bool {
    loaded && pref == Some(true)
}

// The guide is drawn on the empty window alone, so asking for it while a thread is open says
// where it is instead of leaving the row looking dead. The toast keeps one line readable.
enum Setting {
    Show,
    Hide,
}

fn guide_notice(setting: Setting, covered: Option<&ThreadId>) -> Option<&'static str> {
    match (setting, covered) {
        (Setting::Hide, _) => {
            Some("Setup guide hidden. Show it again from Settings, under General.")
        }
        (Setting::Show, Some(_)) => Some("On. It shows on the empty window."),
        (Setting::Show, None) => None,
    }
}

// The guide leaves the empty window once every step is done. The optional plugins and remote
// steps are among the five, so until they are done the guide stays open.
pub(super) fn hides_itself(pref: Option<bool>, replaying: bool, done: [bool; STEPS]) -> bool {
    pref == Some(true) && !replaying && done.iter().all(|done| *done)
}

// Shows the guide now, or hides it. Replay asks for the guide, so auto-hide waits for it.
pub(super) fn set_setup_guide(kagan: &mut Kagan, show: bool, cx: &mut Context<Kagan>) {
    kagan.setup_replay = show;
    write_setup_guide(kagan, show, cx);
    let setting = if show { Setting::Show } else { Setting::Hide };
    if let Some(said) = guide_notice(setting, kagan.screen.covered_thread(cx).as_ref()) {
        kagan.show_toast(Toast::said(said.into()), cx);
    }
}

fn write_setup_guide(kagan: &mut Kagan, show: bool, cx: &mut Context<Kagan>) {
    kagan.prefs.update(cx, |prefs, cx| {
        prefs.setup_guide = Some(show);
        cx.notify();
    });
    crate::kagan::dispatch::send(
        Op::Preference(PreferenceOp::Set {
            key: kg_domain::prefs::SETUP_GUIDE.into(),
            value: json!(show),
        }),
        cx,
    )
    .detach();
}

// Runs once the preferences have loaded. A window that already holds a project or thread
// is an upgrade, so it does not get the guide; a fresh window does.
pub(super) fn settle_setup_guide(kagan: &mut Kagan, cx: &mut Context<Kagan>) {
    let (loaded, unset) = {
        let prefs = kagan.prefs.read(cx);
        (prefs.loaded, prefs.setup_guide.is_none())
    };
    if !loaded || !unset {
        return;
    }
    let listing = crate::HostClient::global(cx).sidebar(cx);
    let used = !listing.threads.is_empty()
        || listing
            .projects
            .iter()
            .any(|project| project.kind == ProjectKind::Standard);
    write_setup_guide(kagan, !used, cx);
    scan_agents(kagan, cx);
}

pub(super) fn reconcile_setup_guide(kagan: &mut Kagan, cx: &mut Context<Kagan>) {
    let (loaded, pref) = {
        let prefs = kagan.prefs.read(cx);
        (prefs.loaded, prefs.setup_guide)
    };
    if loaded && hides_itself(pref, kagan.setup_replay, done(kagan, cx)) {
        write_setup_guide(kagan, false, cx);
    }
}

// Looks for agents on the PATH. Only one look runs at a time.
pub(super) fn scan_agents(kagan: &mut Kagan, cx: &mut Context<Kagan>) {
    if kagan.agent_scan.is_some() {
        return;
    }
    let listed =
        crate::kagan::dispatch::send(Op::Program(ProgramOp::Discover { project_id: None }), cx);
    kagan.agent_scan = Some(cx.spawn(async move |this, cx| {
        let agent_ready = match listed.await {
            Ok(OpResult::Programs(list)) => Some(list.agent().is_some()),
            _ => None,
        };
        _ = this.update(cx, |kagan, cx| {
            kagan.agent_scan = None;
            kagan.prefs.update(cx, |prefs, cx| {
                prefs.agent_ready = agent_ready;
                cx.notify();
            });
            reconcile_setup_guide(kagan, cx);
        });
    }));
}

// Each step is done when its thing exists. The agent step is read when the window opens.
fn done(kagan: &Kagan, cx: &App) -> [bool; STEPS] {
    let listing = &kagan.sidebar.read(cx).listing;
    #[cfg(feature = "desktop")]
    let plugins = kg_plugins::PluginHost::try_global(cx)
        .is_some_and(|host| !host.read(cx).status().is_empty());
    #[cfg(not(feature = "desktop"))]
    let plugins = {
        let _ = cx;
        true
    };
    let remote = crate::HostClient::global(cx).is_remote()
        || crate::remote::remote_control(cx).is_some_and(|control| {
            let status = control.status();
            status.enabled || !status.devices.is_empty() || !status.remote_hosts.is_empty()
        });
    [
        kagan.prefs.read(cx).agent_ready == Some(true),
        listing
            .projects
            .iter()
            .any(|project| project.kind == ProjectKind::Standard),
        !listing.threads.is_empty(),
        plugins,
        remote,
    ]
}

pub(super) fn panel(kagan: &Kagan, cx: &mut Context<Kagan>) -> Option<AnyElement> {
    let (loaded, pref, agent_missing) = {
        let prefs = kagan.prefs.read(cx);
        (
            prefs.loaded,
            prefs.setup_guide,
            prefs.agent_ready == Some(false),
        )
    };
    let shown = guide_visible(loaded, pref);
    if !shown {
        return None;
    }
    let done = done(kagan, cx);
    let finished = done.iter().filter(|done| **done).count();
    let plugins = format!("{PLUGIN_ADDS} Suggestions are in Installed.");
    let rows: [(&str, &str, &str); STEPS] = [
        (
            "Pick an agent",
            "Install an agent such as Claude Code, Codex, Antigravity or Copilot, or run any command.",
            "Choose agent",
        ),
        (
            "Add a project",
            "Point kagan at a folder that holds your code.",
            "Add project…",
        ),
        (
            "Start a thread",
            "A thread runs one agent in one folder.",
            "New thread",
        ),
        ("Add plugins (optional)", plugins.as_str(), "Browse plugins"),
        (
            "Use remotely (optional)",
            "Pair a headless Linux server or your iPhone from Remote settings.",
            "Remote settings",
        ),
    ];
    let mut body = v_flex().gap_sm(cx);
    let mut next = true;
    for (index, ((title, note, action), done)) in rows.into_iter().zip(done).enumerate() {
        let hint = index == 0 && agent_missing;
        let state = if done {
            Step::Done
        } else if next {
            Step::Next
        } else {
            Step::Later
        };
        next = next && done;
        body = body.child(step(index, title, note, action, state, hint, cx));
    }
    Some(
        v_flex()
            .id("setup-guide")
            .ui_container()
            .w_full()
            .max_w(gpui::px(crate::design::geometry::forms::GUIDE_WIDTH))
            .p(gpui::px(crate::design::space(
                crate::design::SpaceStep::Lg,
                cx,
            )))
            .gap(gpui::px(crate::design::space(
                crate::design::SpaceStep::Md,
                cx,
            )))
            .border_1()
            .border_color(cx.theme().border)
            .rounded(cx.theme().radius)
            .child(
                h_flex()
                    .justify_between()
                    .child(
                        v_flex()
                            .child(
                                div()
                                    .font_weight(gpui::FontWeight::SEMIBOLD)
                                    .child("Set up kagan"),
                            )
                            .child(
                                div()
                                    .type_caption(cx)
                                    .text_color(cx.theme().muted_foreground)
                                    .child(format!("{finished} of {STEPS} done")),
                            ),
                    )
                    .child(
                        crate::design::Button::quiet("setup-guide-dismiss", "Hide").on_click(
                            cx.listener(|this, _, _, cx| set_setup_guide(this, false, cx)),
                        ),
                    ),
            )
            .child(body)
            .into_any_element(),
    )
}

#[derive(Clone, Copy)]
enum Step {
    Done,
    Next,
    Later,
}

fn step(
    index: usize,
    title: &str,
    note: &str,
    action: &str,
    state: Step,
    hint: bool,
    cx: &mut Context<Kagan>,
) -> AnyElement {
    let done = matches!(state, Step::Done);
    let filled = matches!(state, Step::Next);
    let muted = cx.theme().muted_foreground;
    let mark = if done {
        Icon::new(IconName::Check)
            .small()
            .text_color(cx.theme().success)
            .into_any_element()
    } else {
        div()
            .w(gpui::px(crate::design::geometry::forms::GUIDE_STEP_NUMBER))
            .type_caption(cx)
            .text_color(muted)
            .child(format!("{}", index + 1))
            .into_any_element()
    };
    let trailing = if done {
        div()
            .id(format!("setup-guide-done-{}", index + 1))
            .ui_container()
            .type_caption(cx)
            .text_color(muted)
            .child("Done")
            .into_any_element()
    } else {
        let id = format!("setup-guide-step-{}", index + 1);
        let button = if filled {
            crate::design::Button::primary(id, action.to_owned())
        } else {
            crate::design::Button::quiet(id, action.to_owned())
        };
        let button = match index {
            0 => button.on_click(cx.listener(|this, _, window, cx| {
                this.show_start(ProjectId::personal(), window, cx);
            })),
            1 => button.on_click(dispatch(AddProject)),
            2 => button.on_click(cx.listener(|this, _, window, cx| {
                let project = this
                    .sidebar
                    .read(cx)
                    .listing
                    .projects
                    .iter()
                    .find(|project| project.kind == ProjectKind::Standard)
                    .map_or_else(ProjectId::personal, |project| project.id.clone());
                this.show_start(project, window, cx);
            })),
            3 => button.on_click(cx.listener(|_, _, _, cx| {
                crate::kagan::dispatch::send(Op::Settings(SettingsOp::Plugins), cx).detach();
            })),
            _ => button.on_click(cx.listener(|this, _, window, cx| {
                this.open_remote_settings(window, cx);
            })),
        };
        button.into_any_element()
    };
    let mut text = v_flex()
        .flex_1()
        .min_w_0()
        .items_start()
        .child(div().w_full().child(title.to_owned()))
        .child(
            div()
                .id(format!("setup-guide-step-{}-note", index + 1))
                .ui_container()
                .w_full()
                .aria_label(note.to_owned())
                .type_caption(cx)
                .text_color(muted)
                .child(note.to_owned()),
        );
    if hint {
        text = text.child(
            crate::design::Button::link("setup-guide-install-hint", "How to install an agent")
                .on_click(|_, _, cx| cx.open_url(INSTALL_HINT)),
        );
    }
    h_flex()
        .gap(gpui::px(crate::design::space(
            crate::design::SpaceStep::Md,
            cx,
        )))
        .items_center()
        .child(
            div()
                .w(gpui::px(crate::design::geometry::forms::GUIDE_STEP_SLOT))
                .flex()
                .justify_center()
                .child(mark),
        )
        .child(text)
        .child(trailing)
        .into_any_element()
}

#[cfg(test)]
mod tests {
    use super::{Setting, guide_notice, guide_visible, hides_itself};
    use kg_domain::ThreadId;

    #[test]
    fn the_guide_waits_for_the_saved_choice_to_load() {
        assert!(!guide_visible(false, Some(true)));
        assert!(!guide_visible(false, None));
        assert!(guide_visible(true, Some(true)));
        assert!(!guide_visible(true, None));
        assert!(!guide_visible(true, Some(false)));
    }

    #[test]
    fn the_guide_hides_itself_only_when_all_five_steps_are_done() {
        let all = [true; 5];
        assert!(hides_itself(Some(true), false, all));
        assert!(!hides_itself(
            Some(true),
            false,
            [true, true, true, false, true]
        ));
        assert!(!hides_itself(
            Some(true),
            false,
            [true, true, true, true, false]
        ));
    }

    #[test]
    fn a_replay_keeps_the_guide_open_even_when_it_is_all_done() {
        assert!(!hides_itself(Some(true), true, [true; 5]));
    }

    #[test]
    fn a_hidden_or_unsettled_guide_is_not_hidden_again() {
        assert!(!hides_itself(Some(false), false, [true; 5]));
        assert!(!hides_itself(None, false, [true; 5]));
    }

    #[test]
    fn asking_for_the_guide_with_a_thread_open_says_where_it_is() {
        let thread = ThreadId("thr_open".into());
        assert!(
            guide_notice(Setting::Show, Some(&thread))
                .is_some_and(|said| said.contains("empty window"))
        );
        assert!(guide_notice(Setting::Show, None).is_none());
        assert!(
            guide_notice(Setting::Hide, Some(&thread))
                .is_some_and(|said| said.contains("Settings"))
        );
    }
}
