use crate::theme::TypeScale as _;
use gpui_kit::component::ActiveTheme as _;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::{Sizable as _, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, AppContext as _, Context, InteractiveElement as _, IntoElement, ParentElement as _,
    StatefulInteractiveElement as _, Styled as _, Window, div, px,
};
use kg_domain::{ProjectId, SetupFile};

use super::{StartFolder, setup_announcement, setup_script};
use crate::kagan::Kagan;
use crate::kagan::controls::{control, hint};
use crate::ui_observe::UiObserveExt as _;
use crate::ui_registry::Facts;

// The lines the consent card draws. A longer script says the rest is not shown, the same note as
// the body cut, so a repository cannot make the screen lay out a quarter million rows.
const CONSENT_LINES: usize = 200;

impl Kagan {
    // The setup script the window has no answer for, with the project and content it belongs to.
    pub(super) fn setup_pending(&self) -> Option<(ProjectId, String)> {
        let crate::kagan::Shown::Start(project) = self.screen.shown() else {
            return None;
        };
        if self.start.reuse.is_some() {
            return None;
        }
        let setup = self.start.setup.as_ref()?;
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
        &mut self,
        project: ProjectId,
        hash: String,
        run: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.start.starting {
            return;
        }
        self.start.starting = true;
        let window = window.window_handle();
        let approve = kg_core::Workspace::approve_setup(project, &hash, run, cx);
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
        self.start.run = Some(task);
    }

    pub(super) fn setup_disclosure(
        &self,
        script: (&str, bool),
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let (text, truncated) = script;
        let open = self.start.setup_open;
        let name = if open { "Hide script" } else { "Show script" };
        let ink = cx.theme().foreground;
        v_flex()
            .gap_1()
            .items_start()
            .child(control(
                "setup-disclose",
                Facts {
                    selected: Some(open),
                    ..Facts::button(name)
                },
                Button::new("setup-disclose-button")
                    .small()
                    .ghost()
                    .px_0()
                    .child(div().type_body(cx).child(name))
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.start.setup_open = !this.start.setup_open;
                        cx.notify();
                    })),
            ))
            .when(open, |rows| {
                rows.child(script_body(text.lines(), &ink, cx))
                    .when(truncated, |rows| rows.child(setup_not_shown(cx)))
            })
            .into_any_element()
    }

    // The person reads the whole script once per version, then says whether it runs.
    fn setup_consent(
        &self,
        project: ProjectId,
        hash: String,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let muted = cx.theme().muted_foreground;
        let ink = cx.theme().foreground;
        let body = self
            .start
            .setup
            .as_ref()
            .map_or("", |setup| setup.body.as_str());
        let truncated = self.start.setup.as_ref().is_some_and(|setup| {
            setup.body_truncated || setup.body.lines().count() > CONSENT_LINES
        });
        let skip = {
            let project = project.clone();
            let hash = hash.clone();
            cx.listener(move |this, _, window, cx| {
                this.choose_setup(project.clone(), hash.clone(), false, window, cx);
            })
        };
        let run = cx.listener(move |this, _, window, cx| {
            this.choose_setup(project.clone(), hash.clone(), true, window, cx);
        });
        v_flex()
            .gap_2()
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
                    .max_h(px(260.))
                    .overflow_y_scroll()
                    .child(script_body(body.lines().take(CONSENT_LINES), &ink, cx)),
            )
            .when(truncated, |card| card.child(setup_not_shown(cx)))
            .child(
                div()
                    .type_caption(cx)
                    .text_color(muted)
                    .child("It runs with your environment values. kagan asks again only when the script changes."),
            )
            .child(
                gpui_kit::component::h_flex()
                    .gap_2()
                    .child(control(
                        "setup-skip",
                        Facts::button("Skip"),
                        Button::new("setup-skip-button")
                            .small()
                            .ghost()
                            .child(div().type_body(cx).child("Skip"))
                            .on_click(skip),
                    ))
                    .child(control(
                        "setup-run",
                        Facts::button("Run setup"),
                        Button::new("setup-run-button")
                            .small()
                            .primary()
                            .child(div().type_body(cx).child("Run setup"))
                            .on_click(run),
                    )),
            )
            .into_any_element()
    }

    fn setup_skipped(project: ProjectId, hash: String, cx: &mut Context<Self>) -> AnyElement {
        let run = cx.listener(move |this, _, window, cx| {
            this.choose_setup(project.clone(), hash.clone(), true, window, cx);
        });
        v_flex()
            .gap_2()
            .items_start()
            .child(hint(
                "setup-skipped",
                ".kagan/setup was skipped for this version.",
                cx.theme().muted_foreground,
                cx,
            ))
            .child(control(
                "setup-run-later",
                Facts::button("Run setup"),
                Button::new("setup-run-later-button")
                    .small()
                    .ghost()
                    .px_0()
                    .child(div().type_body(cx).child("Run setup"))
                    .on_click(run),
            ))
            .into_any_element()
    }

    pub(super) fn setup_block(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        if self.start.reuse.is_some() || self.chosen_folder() != Some(StartFolder::Worktree) {
            return None;
        }
        let muted = cx.theme().muted_foreground;
        let failed = cx.theme().danger;
        if let Some((project, hash)) = self.setup_pending() {
            let mut rows = vec![self.setup_consent(project, hash, cx)];
            if let Some(failure) = &self.start.setup_failure {
                rows.push(hint("setup-failure", failure.to_string(), failed, cx));
            }
            return Some(
                v_flex()
                    .gap_2()
                    .items_start()
                    .children(rows)
                    .into_any_element(),
            );
        }
        let mut rows = Vec::new();
        if let Some(setup) = self.start.setup.as_ref() {
            let skipped = setup.mode == Some(SetupFile::Script)
                && matches!(
                    setup.consent,
                    Some(kg_domain::SetupConsent { run: false, .. })
                );
            if skipped
                && let Some(hash) = setup.hash.clone()
                && let crate::kagan::Shown::Start(project) = self.screen.shown()
            {
                rows.push(Self::setup_skipped(project.clone(), hash, cx));
            } else if let Some(message) = setup_announcement(setup) {
                rows.push(hint("setup-script", message, muted, cx));
            }
            if let Some(seen) = setup_script(setup) {
                rows.push(self.setup_disclosure(seen, cx));
            }
        }
        if let Some(failure) = &self.start.setup_failure {
            rows.push(hint("setup-failure", failure.to_string(), failed, cx));
        }
        (!rows.is_empty()).then(|| {
            v_flex()
                .gap_2()
                .items_start()
                .children(rows)
                .into_any_element()
        })
    }
}

// What a cut script leaves out, in the same words wherever the card shows less than the file.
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
    ink: &gpui_kit::Hsla,
    cx: &mut Context<Kagan>,
) -> AnyElement {
    v_flex()
        .gap_0()
        .children(lines.into_iter().map(|line| {
            let shown = if line.is_empty() { " " } else { line };
            div()
                .type_caption(cx)
                .font(gpui_kit::font(cx.theme().mono_font_family.clone()))
                .text_color(*ink)
                .child(shown.to_owned())
        }))
        .into_any_element()
}
