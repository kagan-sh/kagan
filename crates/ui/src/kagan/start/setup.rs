use crate::design::{self, SpaceScale as _};
use crate::theme::{SpaceStep, TypeScale as _, space};
use gpui::prelude::FluentBuilder as _;
use gpui::{
    AnyElement, AppContext as _, Context, InteractiveElement as _, IntoElement, ParentElement as _,
    StatefulInteractiveElement as _, Styled as _, Window, div, px,
};
use kg_domain::{PinnedSetup, ProjectId, SetupFile};
use kg_kit::component::ActiveTheme as _;
use kg_kit::component::v_flex;

use crate::kagan::Kagan;
use crate::kagan::controls::note;
use crate::kagan::start::state::StartFolder;
use crate::ui_observe::UiObserveExt as _;

fn setup_announcement(setup: &PinnedSetup) -> Option<&'static str> {
    setup.mode.map(|mode| match mode {
        SetupFile::Link => ".kagan/setup is a link, so kagan will not run it.",
        SetupFile::Script => "Runs .kagan/setup in the new worktree before the program starts.",
    })
}

fn setup_script(setup: &PinnedSetup) -> Option<(&str, bool)> {
    (!setup.text.is_empty()).then_some((setup.text.as_str(), setup.truncated))
}

// The lines the consent card draws. A longer script says the rest is not shown, the same note as
// the body cut, so a repository cannot make the screen lay out a quarter million rows.
const CONSENT_LINES: usize = 200;

pub(super) fn setup_pending(kagan: &Kagan) -> Option<(ProjectId, String)> {
    let crate::kagan::screen::state::Shown::Start(project) = kagan.screen.shown() else {
        return None;
    };
    if kagan.start.reuse.is_some() {
        return None;
    }
    let setup = kagan.start.setup.as_ref()?;
    if setup.mode != Some(SetupFile::Script) {
        return None;
    }
    let hash = setup.hash.clone()?;
    match &setup.consent {
        None => Some((project.clone(), hash)),
        Some(_) => None,
    }
}

// Records the person's answer, then starts, so the setup runs (or not) in the same start.
pub(super) fn choose_setup(
    kagan: &mut Kagan,
    project: ProjectId,
    hash: String,
    run: bool,
    action: crate::kagan::PersonAction,
    window: &mut Window,
    cx: &mut Context<Kagan>,
) {
    if kagan.start.starting {
        return;
    }
    kagan.start.starting = true;
    let window = window.window_handle();
    let approve = crate::HostClient::global(cx).approve_setup(project, &hash, run, action, cx);
    let task = cx.spawn(async move |this, cx| {
        let wrote = approve.await;
        _ = cx.update_window(window, |_, window, cx| {
            _ = this.update(cx, |this, cx| {
                this.start.starting = false;
                if let Err(error) = wrote {
                    this.start.setup_failure = Some(error);
                    cx.notify();
                    return;
                }
                if let Some(setup) = &mut this.start.setup {
                    setup.consent = Some(kg_domain::SetupConsent { hash, run });
                }
                this.start(window, cx);
                cx.notify();
            });
        });
    });
    kagan.start.run = Some(task);
}

pub(super) fn setup_disclosure(
    kagan: &Kagan,
    script: (&str, bool),
    cx: &mut Context<Kagan>,
) -> AnyElement {
    let (text, truncated) = script;
    let open = kagan.start.setup_open;
    let name = if open { "Hide script" } else { "Show script" };
    let ink = cx.theme().foreground;
    let mut disclose =
        design::Button::quiet("setup-disclose", name).on_click(cx.listener(|this, _, _, cx| {
            this.start.setup_open = !this.start.setup_open;
            cx.notify();
        }));
    if open {
        disclose = disclose.selected();
    }
    v_flex()
        .gap(px(space(SpaceStep::Xs, cx)))
        .items_start()
        .child(disclose)
        .when(open, |rows| {
            rows.child(script_body(text.lines(), &ink, cx))
                .when(truncated, |rows| rows.child(setup_not_shown(cx)))
        })
        .into_any_element()
}

fn setup_consent(
    kagan: &Kagan,
    project: ProjectId,
    hash: String,
    cx: &mut Context<Kagan>,
) -> AnyElement {
    let muted = cx.theme().muted_foreground;
    let ink = cx.theme().foreground;
    let body = kagan
        .start
        .setup
        .as_ref()
        .map_or("", |setup| setup.body.as_str());
    let truncated =
        kagan.start.setup.as_ref().is_some_and(|setup| {
            setup.body_truncated || setup.body.lines().count() > CONSENT_LINES
        });
    let skip = cx.listener(setup_choice(project.clone(), hash.clone(), false));
    let run = cx.listener(setup_choice(project, hash, true));
    v_flex()
        .gap_sm(cx)
        .items_start()
        .child(
            div()
                .id("setup-consent-note")
                .ui_container()
                .aria_label("This branch runs a setup script before your thread starts.")
                .type_body(cx)
                .text_color(ink)
                .child("This branch runs a setup script before your thread starts."),
        )
        .child(
            div()
                .id("setup-consent-script")
                .ui_container()
                .aria_label(body.to_owned())
                .max_h(px(design::geometry::forms::SETUP_SCRIPT_MAX_HEIGHT))
                .overflow_y_scroll()
                .child(script_body(body.lines().take(CONSENT_LINES), &ink, cx)),
        )
        .when(truncated, |card| card.child(setup_not_shown(cx)))
        .child(div().type_caption(cx).text_color(muted).child(
            "It runs with your environment values. kagan asks again only when the script changes.",
        ))
        .child(
            kg_kit::component::h_flex()
                .gap_sm(cx)
                .child(design::Button::quiet("setup-skip", "Skip").on_click(skip))
                .child(design::Button::primary("setup-run", "Run setup").on_click(run)),
        )
        .into_any_element()
}

fn setup_choice(
    project: ProjectId,
    hash: String,
    run: bool,
) -> impl Fn(&mut Kagan, &gpui::ClickEvent, &mut Window, &mut Context<Kagan>) + 'static {
    move |this, event, window, cx| {
        if let Some(action) = crate::kagan::person::PersonAction::from_click(event) {
            choose_setup(this, project.clone(), hash.clone(), run, action, window, cx);
        }
    }
}

fn setup_skipped(project: ProjectId, hash: String, cx: &mut Context<Kagan>) -> AnyElement {
    let run = cx.listener(setup_choice(project, hash, true));
    v_flex()
        .gap_sm(cx)
        .items_start()
        .child(note(
            "setup-skipped",
            ".kagan/setup was skipped for this version.",
            cx.theme().muted_foreground,
            cx,
        ))
        .child(design::Button::quiet("setup-run-later", "Run setup").on_click(run))
        .into_any_element()
}

pub(super) fn setup_block(kagan: &Kagan, cx: &mut Context<Kagan>) -> Option<AnyElement> {
    if kagan.start.reuse.is_some() || kagan.chosen_folder() != Some(StartFolder::Worktree) {
        return None;
    }
    let muted = cx.theme().muted_foreground;
    let failed = cx.theme().danger;
    if let Some((project, hash)) = setup_pending(kagan) {
        let mut rows = vec![setup_consent(kagan, project, hash, cx)];
        if let Some(failure) = &kagan.start.setup_failure {
            rows.push(note("setup-failure", failure.to_string(), failed, cx));
        }
        return Some(
            v_flex()
                .gap_sm(cx)
                .items_start()
                .children(rows)
                .into_any_element(),
        );
    }
    let mut rows = Vec::new();
    if let Some(setup) = kagan.start.setup.as_ref() {
        let skipped = setup.mode == Some(SetupFile::Script)
            && matches!(
                setup.consent,
                Some(kg_domain::SetupConsent { run: false, .. })
            );
        if skipped
            && let Some(hash) = setup.hash.clone()
            && let crate::kagan::screen::state::Shown::Start(project) = kagan.screen.shown()
        {
            rows.push(setup_skipped(project.clone(), hash, cx));
        } else if let Some(message) = setup_announcement(setup) {
            rows.push(note("setup-script", message, muted, cx));
        }
        if let Some(seen) = setup_script(setup) {
            rows.push(setup_disclosure(kagan, seen, cx));
        }
    }
    if let Some(failure) = &kagan.start.setup_failure {
        rows.push(note("setup-failure", failure.to_string(), failed, cx));
    }
    (!rows.is_empty()).then(|| {
        v_flex()
            .gap_sm(cx)
            .items_start()
            .children(rows)
            .into_any_element()
    })
}

fn setup_not_shown(cx: &mut Context<Kagan>) -> AnyElement {
    div()
        .id("setup-truncated")
        .ui_container()
        .aria_label("The rest of the script is not shown.")
        .type_caption(cx)
        .text_color(cx.theme().muted_foreground)
        .child("The rest of the script is not shown.")
        .into_any_element()
}

// The script in the theme's mono face. Long lines wrap, so a wide line is never cut away.
fn script_body<'a>(
    lines: impl IntoIterator<Item = &'a str>,
    ink: &gpui::Hsla,
    cx: &mut Context<Kagan>,
) -> AnyElement {
    v_flex()
        .gap_0()
        .children(lines.into_iter().map(|line| {
            let shown = if line.is_empty() { " " } else { line };
            div()
                .type_caption(cx)
                .font(gpui::font(cx.theme().mono_font_family.clone()))
                .text_color(*ink)
                .child(shown.to_owned())
        }))
        .into_any_element()
}
