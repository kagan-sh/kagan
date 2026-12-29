use crate::design::{self, PageClose, PageHeader, geometry::forms};
use crate::kagan::settings::state::{
    ActivateItem, CONTEXT_SECTIONS, CloseSettings, EscapeSettings, FontSelect, ITEM, NextControl,
    NextItem, OpenSection, Prefs, PreviousControl, PreviousItem, SettingsState, ShortcutFilter,
};
use crate::theme::{SpaceScale as _, SpaceStep, ThemeState, TypeScale as _, space};
use crate::updater::Updater;

mod appearance {
    use super::Kagan;
    use super::row::{Group, Row, group, row, save};
    use crate::design::choice::ChoiceExt as _;
    use crate::design::{self, FOCUS_WIDTH, SpaceScale as _, geometry::forms};
    use crate::kagan::settings::state::{ActivateItem, ITEM};
    use crate::theme::{
        CatalogEntry, Density, Source, SpaceStep, ThemeState, TypeScale as _, space, swatches,
    };
    use crate::ui_observe::UiObserveExt as _;
    use crate::ui_registry::Facts;
    use gpui::prelude::FluentBuilder as _;
    use gpui::{
        AnyElement, App, ElementId, FocusHandle, Hsla, InteractiveElement as _, IntoElement,
        ParentElement as _, Pixels, Role, SharedString, StatefulInteractiveElement as _,
        Styled as _, Window, div, px,
    };
    use kg_core::ThemeFile;
    use kg_domain::{Appearance, DEFAULT_THEME, Op, PreferenceOp, ThemeOp};
    use kg_kit::component::ThemeMode;
    use kg_kit::component::{ActiveTheme as _, h_flex, v_flex};
    use serde_json::json;
    pub(super) fn theme_group(window: &mut Window, cx: &mut App) -> Group {
        group(
            "theme",
            "Theme",
            vec![Row {
                wide: true,
                alias: Some("theme"),
                title_actions: Some(theme_actions(window, cx)),
                ..row(
                    "theme",
                    "Theme",
                    "The colors of the window and the terminal.",
                    theme_cards(window, cx),
                )
            }],
        )
    }
    #[derive(Clone, Copy)]
    pub(super) struct CardLook {
        line: Hsla,
        radius: Pixels,
        ring: Hsla,
        danger: Hsla,
        muted: Hsla,
    }
    pub(super) fn theme_cards(window: &mut Window, cx: &mut App) -> AnyElement {
        let state = ThemeState::global(cx).read(cx);
        let (error, configured, in_use, mode) = (
            state.error.clone(),
            state.settings.theme.clone(),
            state
                .applied_id
                .clone()
                .unwrap_or_else(|| DEFAULT_THEME.to_owned()),
            state.mode,
        );
        let catalog = state.catalog.clone();
        let theme = cx.theme();
        let look = CardLook {
            line: theme.border,
            radius: theme.radius,
            ring: theme.ring,
            danger: theme.danger,
            muted: theme.muted_foreground,
        };
        let applied = crate::theme::theme_summary(cx).0;
        let mut focused = None;
        let mut broken = None;
        let mut broken_in_use = false;
        let mut cards = Vec::new();
        for entry in catalog {
            match &entry.file {
                Ok(file) => {
                    let focus = crate::design::tab_stop(
                        window,
                        cx,
                        SharedString::from(format!("theme-focus-{}", entry.id)),
                    );
                    if focus.is_focused(window) {
                        focused = Some(entry.id.clone());
                    }
                    let selected = entry.id == in_use;
                    let card = Card {
                        entry: &entry,
                        file,
                        selected,
                        focus: &focus,
                    };
                    cards.push(theme_card(card, mode, look, window, cx));
                }
                Err(problem) => {
                    let selected = entry.id == configured;
                    if broken.is_none() || (selected && !broken_in_use) {
                        broken = Some((entry.clone(), problem.clone()));
                        broken_in_use = selected;
                    }
                    cards.push(broken_card(&entry.id, problem, look, cx));
                }
            }
        }
        cx.defer(move |cx| {
            ThemeState::global(cx).update(cx, |state, cx| {
                state.follow_focus(focused.as_deref(), cx);
            });
        });
        let cards = h_flex()
            .flex_wrap()
            .gap(px(space(SpaceStep::Md, cx)))
            .w_full()
            .children(cards);
        let mut column = v_flex().gap_sm(cx);
        if let Some(error) = error {
            column = column.child(
                div()
                    .id("theme-error")
                    .ui_container()
                    .aria_label(SharedString::from(error.clone()))
                    .type_caption(cx)
                    .text_color(look.danger)
                    .child(error),
            );
        }
        if let Some((entry, problem)) = broken {
            column = column.child(broken_notice(
                &entry.id, &problem, &applied, look, window, cx,
            ));
        }
        column.child(cards).into_any_element()
    }
    fn broken_notice(
        id: &str,
        problem: &str,
        applied: &str,
        look: CardLook,
        window: &mut Window,
        cx: &mut App,
    ) -> AnyElement {
        let title = format!("{id} could not be read.");
        let fallback = format!("Using {applied} until it is fixed.");
        let tip = problem.to_owned();
        let mut actions = h_flex()
            .gap(px(space(SpaceStep::Xs, cx)))
            .justify_end()
            .flex_shrink_0();
        if let Some(path) = ThemeState::global(cx).read(cx).file_of(id) {
            let url = url::Url::from_file_path(path).ok();
            let focus = crate::design::tab_stop(window, cx, "theme-open-file-focus");
            actions = actions.child(
                design::Button::secondary("theme-open-file", "Open the file")
                    .focus(&focus)
                    .on_click(move |_, _, cx| {
                        if let Some(url) = &url {
                            cx.open_url(url.as_str());
                        }
                    }),
            );
        }
        let focus = crate::design::tab_stop(window, cx, "theme-choose-another-focus");
        actions = actions.child(
            design::Button::secondary("theme-choose-another", "Choose another theme")
                .focus(&focus)
                .on_click(move |_, _, cx| save_theme(DEFAULT_THEME.into(), cx)),
        );
        h_flex()
            .id("theme-broken-notice")
            .ui_container()
            .aria_label(title.clone())
            .tooltip(move |window, cx| {
                kg_kit::component::tooltip::Tooltip::new(tip.clone()).build(window, cx)
            })
            .w_full()
            .items_center()
            .gap(px(space(SpaceStep::Sm, cx)))
            .p(px(space(SpaceStep::Md, cx)))
            .rounded(look.radius)
            .border_1()
            .border_color(look.line)
            .child(
                v_flex()
                    .flex_1()
                    .min_w_0()
                    .gap(px(space(SpaceStep::Xs, cx)))
                    .child(div().type_body(cx).text_color(look.danger).child(title))
                    .child(
                        div()
                            .type_caption(cx)
                            .text_color(look.muted)
                            .child(fallback),
                    ),
            )
            .child(actions)
            .into_any_element()
    }
    pub(super) fn theme_actions(window: &mut Window, cx: &mut App) -> AnyElement {
        let new_focus = crate::design::tab_stop(window, cx, "theme-new-focus");
        let folder_focus = crate::design::tab_stop(window, cx, "theme-folder-focus");
        let copy = format!("Copy {}", crate::theme::theme_summary(cx).0);
        h_flex()
            .min_w_0()
            .gap(px(space(SpaceStep::Xs, cx)))
            .justify_end()
            .child(
                div().min_w_0().flex_shrink(1.).child(
                    design::Button::secondary("theme-new", copy.clone())
                        .tooltip(copy)
                        .focus(&new_focus)
                        .on_click(crate::kagan::controls::dispatch(
                            crate::kagan::actions::NewTheme,
                        )),
                ),
            )
            .child(
                div().flex_shrink_0().child(
                    design::Button::secondary("theme-folder", "Open themes folder")
                        .focus(&folder_focus)
                        .on_click(crate::kagan::controls::dispatch(
                            crate::kagan::actions::OpenThemes,
                        )),
                ),
            )
            .into_any_element()
    }
    #[derive(Clone, Copy)]
    pub(super) struct Card<'a> {
        pub(super) entry: &'a CatalogEntry,
        pub(super) file: &'a ThemeFile,
        pub(super) selected: bool,
        pub(super) focus: &'a FocusHandle,
    }
    fn tile_text(
        id: &str,
        name: SharedString,
        source: String,
        muted: Hsla,
        cx: &App,
    ) -> AnyElement {
        let tip = name.clone();
        v_flex()
            .min_w_0()
            .gap(px(space(SpaceStep::Xs, cx)))
            .child(
                div()
                    .id(ElementId::Name(format!("theme-name-{id}").into()))
                    .ui_container()
                    .w_full()
                    .min_w_0()
                    .whitespace_nowrap()
                    .text_ellipsis()
                    .type_caption(cx)
                    .tooltip(move |window, cx| {
                        kg_kit::component::tooltip::Tooltip::new(tip.clone()).build(window, cx)
                    })
                    .child(name),
            )
            .child(
                div()
                    .id(ElementId::Name(format!("theme-source-{id}").into()))
                    .ui_container()
                    .type_caption(cx)
                    .text_color(muted)
                    .child(source),
            )
            .into_any_element()
    }
    fn card_frame<T: gpui::Styled>(card: T, look: CardLook, cx: &App) -> T {
        card.w_full()
            .h(px(forms::THEME_CARD_HEIGHT))
            .px(px(space(SpaceStep::Sm, cx)))
            .py(px(space(SpaceStep::Sm, cx)))
            .gap(px(space(SpaceStep::Xs, cx)))
            .rounded(look.radius)
            .border_1()
            .border_color(look.line)
    }
    pub(super) fn theme_card(
        card: Card,
        mode: ThemeMode,
        look: CardLook,
        window: &mut Window,
        cx: &mut App,
    ) -> AnyElement {
        let Card {
            entry,
            file,
            selected,
            focus,
        } = card;
        let id = entry.id.clone();
        let source = match &entry.source {
            Source::Builtin => "Built in".to_owned(),
            Source::User => "Your file".to_owned(),
            #[cfg(feature = "desktop")]
            Source::Plugin(name) => name.clone(),
        };
        let (clicked, activated) = (id.clone(), id.clone());
        let label = if selected {
            format!("{} theme, in use", file.name)
        } else {
            format!("{} theme", file.name)
        };
        let card = card_frame(
            v_flex().id(ElementId::Name(format!("theme-card-{id}").into())),
            look,
            cx,
        )
        .when(selected, |card| card.chosen(cx))
        .cursor_pointer()
        .child(
            h_flex()
                .justify_between()
                .items_center()
                .child(
                    h_flex()
                        .gap(px(space(SpaceStep::Xs, cx)))
                        .children(swatches(file, mode).map(|color| swatch(color, look.line))),
                )
                .child(crate::design::choice::slot(selected.then(|| {
                    crate::design::choice::check(format!("theme-check-{id}"), cx)
                }))),
        )
        .child(tile_text(
            &id,
            file.name.clone().into(),
            source,
            look.muted,
            cx,
        ))
        .on_click(move |_, _, cx| save_theme(clicked.clone(), cx));
        let focused = focus.is_focused(window) && window.last_input_was_keyboard();
        let hover_id = id.clone();
        div()
            .id(ElementId::Name(format!("theme-{id}").into()))
            .relative()
            .min_w(px(crate::design::fixed::TILE_MIN))
            .flex_basis(px(crate::design::fixed::TILE_MIN))
            .on_hover(move |hovered, _, cx| {
                ThemeState::global(cx).update(cx, |state, cx| {
                    if *hovered {
                        state.hover_preview(&hover_id, cx);
                    } else {
                        state.end_preview(cx);
                    }
                });
            })
            .ui_observe_as(Facts {
                selected: Some(selected),
                focus: Some(focus.clone()),
                ..Facts::button(label.clone())
            })
            .key_context(ITEM)
            .on_action(move |_: &ActivateItem, _, cx| save_theme(activated.clone(), cx))
            .role(Role::Button)
            .aria_label(label)
            .child(card)
            .children(focused.then(|| {
                let ring = FOCUS_WIDTH;
                div()
                    .id(ElementId::Name(format!("theme-ring-{id}").into()))
                    .ui_container()
                    .absolute()
                    .inset(px(-ring))
                    .border(px(ring))
                    .border_color(look.ring)
                    .rounded(look.radius + px(ring))
            }))
            .into_any_element()
    }
    pub(super) fn broken_card(id: &str, problem: &str, look: CardLook, cx: &App) -> AnyElement {
        let label = format!("{id} theme, does not load: {problem}");
        let tip = problem.to_owned();
        div()
            .id(ElementId::Name(format!("theme-{id}").into()))
            .min_w(px(crate::design::fixed::TILE_MIN))
            .flex_basis(px(crate::design::fixed::TILE_MIN))
            .ui_observe_as(Facts {
                role: Role::Label,
                ..Facts::button(label.clone())
            })
            .tooltip(move |window, cx| {
                kg_kit::component::tooltip::Tooltip::new(tip.clone()).build(window, cx)
            })
            .aria_label(label)
            .child(
                card_frame(v_flex(), look, cx)
                    .child(div().type_body(cx).child(id.to_owned()))
                    .child(
                        div()
                            .type_caption(cx)
                            .text_color(look.danger)
                            .child("Could not be read."),
                    ),
            )
            .into_any_element()
    }
    pub(super) fn save_theme(theme: String, cx: &mut App) {
        ThemeState::global(cx).update(cx, ThemeState::commit_preview);
        let mode = current_mode(cx);
        save(Op::Theme(ThemeOp::Set { theme, mode }), cx);
    }
    pub(super) fn swatch(color: Hsla, line: Hsla) -> impl IntoElement {
        div()
            .size(px(forms::THEME_SWATCH_SIZE))
            .rounded(px(forms::THEME_SWATCH_RADIUS))
            .border_1()
            .border_color(line)
            .bg(color)
    }
    pub(super) fn terminal_size(kagan: &Kagan, cx: &App) -> Row {
        let size = kagan.terminal_font_size;
        let mut smaller = design::Button::secondary("terminal-size-smaller", "−")
            .accessible_name("Smaller terminal text")
            .tooltip("Smaller terminal text")
            .on_click(crate::kagan::controls::dispatch(
                crate::kagan::actions::Smaller,
            ));
        if size <= kg_domain::prefs::TERMINAL_FONT_MIN {
            smaller = smaller.disabled("Minimum terminal text size");
        }
        let mut bigger = design::Button::secondary("terminal-size-bigger", "+")
            .accessible_name("Larger terminal text")
            .tooltip("Larger terminal text")
            .on_click(crate::kagan::controls::dispatch(
                crate::kagan::actions::Bigger,
            ));
        if size >= kg_domain::prefs::TERMINAL_FONT_MAX {
            bigger = bigger.disabled("Maximum terminal text size");
        }
        let buttons = h_flex()
            .gap(px(space(SpaceStep::Xs, cx)))
            .child(smaller)
            .child(div().child(format!("{size} pt")))
            .child(bigger);
        row(
            "terminal-font-size",
            "Terminal text size",
            "",
            buttons.into_any_element(),
        )
    }
    pub(super) fn density_row(window: &mut Window, cx: &mut App) -> Row {
        let in_use = ThemeState::global(cx).read(cx).density;
        let choices = [
            (Density::Compact, "Compact"),
            (Density::Default, "Default"),
            (Density::Roomy, "Roomy"),
        ];
        let mut control = crate::design::Segmented::new("density", "Density");
        for (density, label) in choices {
            let id = density.id();
            control = control.segment(crate::design::Segment::new(
                format!("density-{id}"),
                label,
                density == in_use,
                move |_, _, cx| {
                    save(
                        Op::Preference(PreferenceOp::Set {
                            key: kg_domain::prefs::DENSITY.into(),
                            value: json!(id),
                        }),
                        cx,
                    );
                },
            ));
        }
        row(
            "density",
            "Density",
            "Compact fits more on screen. Roomy gives rows and spacing more air. Type sizes stay the same.",
            control.render(window, cx),
        )
    }
    pub(super) fn mode_group(window: &mut Window, cx: &mut App) -> Group {
        let in_use = current_mode(cx);
        let note = match in_use {
            Appearance::System => "Follows the system appearance.",
            Appearance::Light => "Light, whatever the system appearance.",
            Appearance::Dark => "Dark, whatever the system appearance.",
        };
        let choices = [
            (Appearance::System, "system", "System"),
            (Appearance::Light, "light", "Light"),
            (Appearance::Dark, "dark", "Dark"),
        ];
        let mut control = crate::design::Segmented::new("mode", "Mode");
        for (mode, id, label) in choices {
            control = control.segment(crate::design::Segment::new(
                format!("mode-{id}"),
                label,
                mode == in_use,
                move |_, _, cx| {
                    let theme = ThemeState::global(cx).read(cx).settings.theme.clone();
                    save(Op::Theme(ThemeOp::Set { theme, mode }), cx);
                },
            ));
        }
        group(
            "mode",
            "Mode",
            vec![Row {
                alias: Some("mode"),
                ..row("mode", "Mode", note, control.render(window, cx))
            }],
        )
    }
    pub(super) fn current_mode(cx: &App) -> Appearance {
        ThemeState::global(cx).read(cx).settings.mode
    }
}
mod command {
    use super::Kagan;
    use super::row::{Group, group as row_group, row};
    use crate::design::{self, SpaceScale as _};
    use crate::kagan::settings::state::{Check, Located, PathCheck};
    use crate::theme::TypeScale as _;
    use gpui::{ClipboardItem, Context, IntoElement as _, ParentElement as _, Styled as _, div};
    use kg_kit::component::{ActiveTheme as _, h_flex};
    use std::ffi::OsStr;
    use std::path::Path;
    use std::time::Duration;
    const CHECK_LIMIT: Duration = Duration::from_secs(3);
    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    pub(super) enum Platform {
        MacOs,
        Linux,
        Windows,
    }
    pub(super) fn platform() -> Platform {
        if cfg!(target_os = "macos") {
            Platform::MacOs
        } else if cfg!(windows) {
            Platform::Windows
        } else {
            Platform::Linux
        }
    }
    fn within(program: &OsStr, args: &[&str], limit: Duration) -> Option<bool> {
        kg_core::local::command_ok(program, args, limit)
    }
    fn path_check(platform: Platform) -> PathCheck {
        match platform {
            Platform::Windows => {
                let on_path = std::env::var_os("PATH").is_some_and(|path| {
                    std::env::split_paths(&path).any(|dir| dir.join("kg.exe").is_file())
                });
                if on_path {
                    PathCheck::OnPath
                } else {
                    PathCheck::Missing
                }
            }
            Platform::MacOs | Platform::Linux => {
                let shell = std::env::var_os("SHELL").unwrap_or_else(|| "/bin/sh".into());
                match within(&shell, &["-lc", "command -v kg"], CHECK_LIMIT) {
                    Some(true) => PathCheck::OnPath,
                    Some(false) => PathCheck::Missing,
                    None => PathCheck::Unknown,
                }
            }
        }
    }
    pub(super) fn locate(
        folder: Option<&Path>,
        appimage: bool,
        platform: Platform,
        is_file: impl Fn(&Path) -> bool,
    ) -> Located {
        if appimage {
            return Located::AppImage;
        }
        let name = if platform == Platform::Windows {
            "kg.exe"
        } else {
            "kg"
        };
        match folder.map(|folder| folder.join(name)) {
            Some(path) if is_file(&path) => Located::Beside(path),
            _ => Located::Nowhere,
        }
    }
    pub(super) fn probe(appimage: bool) -> Check {
        let platform = platform();
        let folder = std::env::current_exe()
            .ok()
            .and_then(|exe| exe.parent().map(Path::to_path_buf));
        Check {
            path: path_check(platform),
            located: locate(folder.as_deref(), appimage, platform, Path::is_file),
        }
    }
    pub(super) fn install_command(kg: &Path, platform: Platform) -> String {
        let folder = kg
            .parent()
            .map_or_else(String::new, |folder| folder.to_string_lossy().into_owned());
        match platform {
            Platform::MacOs => format!(
                "sudo mkdir -p /usr/local/bin && sudo ln -sf {} /usr/local/bin/kg",
                quote(&kg.to_string_lossy())
            ),
            Platform::Linux => format!("export PATH={}:\"$PATH\"", quote(&folder)),
            Platform::Windows => folder,
        }
    }
    fn quote(text: &str) -> String {
        format!("'{}'", text.replace('\'', r"'\''"))
    }
    #[derive(Debug, PartialEq, Eq)]
    pub(super) enum Shown {
        Checking,
        OnPath,
        CouldNotCheck,
        Command(String),
        AppImage,
        Nowhere,
    }
    pub(super) fn shown(check: Option<&Check>, platform: Platform) -> Shown {
        let Some(check) = check else {
            return Shown::Checking;
        };
        match (check.path, &check.located) {
            (PathCheck::OnPath, _) => Shown::OnPath,
            (PathCheck::Unknown, _) => Shown::CouldNotCheck,
            (PathCheck::Missing, Located::Beside(kg)) => {
                Shown::Command(install_command(kg, platform))
            }
            (PathCheck::Missing, Located::AppImage) => Shown::AppImage,
            (PathCheck::Missing, Located::Nowhere) => Shown::Nowhere,
        }
    }
    pub(super) fn group(kagan: &Kagan, cx: &mut Context<Kagan>) -> Group {
        let platform = platform();
        let check = kagan.prefs.read(cx).kg_check.clone();
        let state = shown(check.as_ref(), platform);
        let title = match (&state, platform) {
            (Shown::OnPath, _) => "The kg command",
            (_, Platform::MacOs) => "Install the kg command",
            (_, Platform::Linux | Platform::Windows) => "Add kg to your PATH",
        };
        let body = match state {
            Shown::Checking => plain("Checking your PATH…", cx),
            Shown::OnPath => plain("kg is on your PATH.", cx),
            Shown::CouldNotCheck => plain(
                "Could not check your PATH. Open a new terminal and reopen Settings to try again.",
                cx,
            ),
            Shown::Nowhere => plain(
                "kagan could not find kg next to itself. Reinstall kagan to get it.",
                cx,
            ),
            Shown::AppImage => plain(
                "The AppImage does not include kg. Install the .deb or build from source to get it.",
                cx,
            ),
            Shown::Command(command) => command_row(command, platform, cx),
        };
        row_group(
            "kg-command",
            "Command line",
            vec![row("kg-command", title, "", body)],
        )
    }
    fn plain(text: &str, cx: &mut Context<Kagan>) -> gpui::AnyElement {
        div()
            .type_caption(cx)
            .text_color(cx.theme().muted_foreground)
            .child(text.to_owned())
            .into_any_element()
    }
    fn command_row(
        command: String,
        platform: Platform,
        cx: &mut Context<Kagan>,
    ) -> gpui::AnyElement {
        let copy = command.clone();
        let note = match platform {
            Platform::MacOs => "Paste this into Terminal. kagan does not ask for a password.",
            Platform::Linux => "Paste this into your shell profile, then open a new terminal.",
            Platform::Windows => {
                "Add this folder to your Path, then restart kagan and open a new terminal."
            }
        };
        v_stack(note, cx)
            .child(
                h_flex()
                    .gap_sm(cx)
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .font_family(cx.theme().mono_font_family.clone())
                            .child(command),
                    )
                    .child(
                        design::Button::secondary("kg-command-copy", "Copy").on_click(cx.listener(
                            move |_, _, _, cx| {
                                cx.write_to_clipboard(ClipboardItem::new_string(copy.clone()));
                            },
                        )),
                    ),
            )
            .into_any_element()
    }
    fn v_stack(note: &str, cx: &mut Context<Kagan>) -> gpui::Div {
        kg_kit::component::v_flex().gap_sm(cx).child(
            div()
                .type_caption(cx)
                .text_color(cx.theme().muted_foreground)
                .child(note.to_owned()),
        )
    }
    #[cfg(test)]
    mod tests {
        #[cfg(unix)]
        use super::within;
        use super::{Platform, install_command, locate, shown};
        use crate::kagan::settings::state::{Check, Located, PathCheck};
        use std::path::Path;
        #[cfg(unix)]
        use std::time::Duration;
        #[test]
        fn the_macos_command_quotes_a_path_with_spaces_and_quotes() {
            let command = install_command(
                Path::new("/Applications/kagan app/kg's/kg"),
                Platform::MacOs,
            );
            assert_eq!(
                command,
                r"sudo mkdir -p /usr/local/bin && sudo ln -sf '/Applications/kagan app/kg'\''s/kg' /usr/local/bin/kg"
            );
        }
        #[test]
        fn linux_gets_a_profile_line_and_windows_gets_the_folder() {
            let kg = Path::new("/opt/kagan/bin/kg");
            assert_eq!(
                install_command(kg, Platform::Linux),
                r#"export PATH='/opt/kagan/bin':"$PATH""#
            );
            assert_eq!(install_command(kg, Platform::Windows), "/opt/kagan/bin");
        }
        #[test]
        fn every_state_has_one_row() {
            let beside = Located::Beside("/opt/kagan/bin/kg".into());
            let check = |path, located| Check { path, located };
            assert_eq!(shown(None, Platform::Linux), super::Shown::Checking);
            assert_eq!(
                shown(
                    Some(&check(PathCheck::OnPath, beside.clone())),
                    Platform::Linux
                ),
                super::Shown::OnPath
            );
            assert_eq!(
                shown(
                    Some(&check(PathCheck::Unknown, beside.clone())),
                    Platform::Linux
                ),
                super::Shown::CouldNotCheck
            );
            assert_eq!(
                shown(
                    Some(&check(PathCheck::Missing, Located::AppImage)),
                    Platform::Linux
                ),
                super::Shown::AppImage
            );
            assert_eq!(
                shown(
                    Some(&check(PathCheck::Missing, Located::Nowhere)),
                    Platform::Linux
                ),
                super::Shown::Nowhere
            );
            assert_eq!(
                shown(Some(&check(PathCheck::Missing, beside)), Platform::Windows),
                super::Shown::Command("/opt/kagan/bin".into())
            );
        }
        #[test]
        fn kg_is_found_beside_kagan_unless_this_is_an_appimage() {
            let folder = Path::new("/apps/kagan");
            let present = |path: &Path| path == Path::new("/apps/kagan/kg");
            assert_eq!(
                locate(Some(folder), false, Platform::Linux, present),
                Located::Beside("/apps/kagan/kg".into())
            );
            assert_eq!(
                locate(Some(folder), true, Platform::Linux, present),
                Located::AppImage
            );
            assert_eq!(
                locate(Some(folder), false, Platform::Windows, present),
                Located::Nowhere
            );
        }
        #[cfg(unix)]
        #[test]
        fn a_check_that_runs_too_long_gives_up() {
            let started = std::time::Instant::now();
            assert_eq!(
                within(
                    "sh".as_ref(),
                    &["-c", "sleep 5"],
                    Duration::from_millis(100)
                ),
                None
            );
            assert!(started.elapsed() < Duration::from_secs(3));
        }
        #[cfg(unix)]
        #[test]
        fn a_check_that_finishes_reports_its_result() {
            let limit = Duration::from_secs(3);
            assert_eq!(within("sh".as_ref(), &["-c", "exit 0"], limit), Some(true));
            assert_eq!(within("sh".as_ref(), &["-c", "exit 1"], limit), Some(false));
        }
    }
}
mod fonts {
    use super::row::{Row, row};
    use crate::kagan::Kagan;
    use crate::kagan::controls::{choice_button, choice_item, control};
    use crate::kagan::settings::state::FontSelect;
    use crate::theme::ThemeState;
    use crate::ui_registry::Facts;
    use gpui::{App, Context, Entity, IntoElement, Role, SharedString, Window, px};
    impl FontSelect {
        pub(super) fn selected_value(&self) -> Option<&String> {
            (!self.selected.is_empty()).then_some(&self.selected)
        }
        pub(super) fn set_selected(&mut self, value: &str) {
            self.selected.replace_range(.., value);
        }
    }
    #[derive(Clone, Copy)]
    pub(in crate::kagan) enum FontKind {
        Ui,
        Terminal,
    }
    impl FontKind {
        fn id(self) -> &'static str {
            match self {
                Self::Ui => "ui-font",
                Self::Terminal => "terminal-font",
            }
        }
        fn title(self) -> &'static str {
            match self {
                Self::Ui => "UI font",
                Self::Terminal => "Terminal font",
            }
        }
        fn note(self) -> &'static str {
            match self {
                Self::Ui => "Menus, lists and text. Default is Inter.",
                Self::Terminal => "The terminal, code and diffs. Default is JetBrains Mono.",
            }
        }
        fn pref(self) -> &'static str {
            match self {
                Self::Ui => kg_domain::prefs::FONT_UI,
                Self::Terminal => kg_domain::prefs::FONT_TERMINAL,
            }
        }
        fn monospace_only(self) -> bool {
            matches!(self, Self::Terminal)
        }
    }
    pub(super) fn font_row(
        kind: FontKind,
        state: &Entity<FontSelect>,
        window: &mut Window,
        cx: &mut Context<Kagan>,
    ) -> Row {
        let id = kind.id();
        let title = kind.title();
        let note = kind.note();
        let pref = kind.pref();
        let current = state.read(cx).selected_value().cloned().unwrap_or_default();
        let shown = if current.is_empty() {
            "Default".to_owned()
        } else {
            current.clone()
        };
        let focus = crate::design::tab_stop(window, cx, format!("{id}-focus"));
        let items = font_items(cx, kind.monospace_only());
        let entity = state.clone();
        let menu_id = id.to_owned();
        let picker = control(
            id.to_owned(),
            Facts {
                role: Role::ComboBox,
                focus: Some(focus.clone()),
                value: Some(shown.clone().into()),
                ..Facts::button(title)
            },
            choice_button(
                id,
                shown,
                &focus,
                crate::design::Height::Form,
                move |menu, _, _| {
                    items.iter().enumerate().fold(
                        menu.scrollable(true)
                            .max_w(px(crate::design::geometry::forms::FONT_MENU_WIDTH)),
                        |menu, (index, item)| {
                            let picked = entity.clone();
                            let value_for_pick = item.value.clone();
                            menu.item(
                                choice_item(
                                    format!("{menu_id}-{index}"),
                                    item.title.to_string(),
                                    item.value == current,
                                )
                                .on_click(move |_, _, cx| {
                                    crate::kagan::layout::save(pref, value_for_pick.clone(), cx);
                                    picked.update(cx, |state, cx| {
                                        state.selected.clone_from(&value_for_pick);
                                        cx.notify();
                                    });
                                }),
                            )
                        },
                    )
                },
            ),
        )
        .into_any_element();
        row(id, title, note, picker)
    }
    #[derive(Clone)]
    pub(in crate::kagan) struct FontItem {
        value: String,
        title: SharedString,
    }
    pub(super) fn font_items(cx: &App, monospace_only: bool) -> Vec<FontItem> {
        let state = ThemeState::global(cx).read(cx);
        let families = if monospace_only {
            &state.monospace_fonts
        } else {
            &state.installed_fonts
        };
        std::iter::once(FontItem {
            value: String::new(),
            title: SharedString::from("Default"),
        })
        .chain(families.iter().map(|name| FontItem {
            title: SharedString::from(name.clone()),
            value: name.clone(),
        }))
        .collect()
    }
}
mod general {
    use super::Kagan;
    use super::row::{Group, Row, group, row, save, switch};
    use crate::design::{self, geometry::forms};
    use crate::kagan::settings::row::set_flag;
    use crate::theme::{SpaceStep, TypeScale as _, space};
    use crate::ui_registry::Facts;
    use gpui::{
        App, Context, Focusable as _, IntoElement, ParentElement as _, Styled as _, Window, div, px,
    };
    use kg_domain::{NotifyLevel, Op, PreferenceOp};
    use kg_kit::component::input::Input;
    use kg_kit::component::{ActiveTheme as _, FocusableExt as _, Sizable as _, h_flex};
    use serde_json::json;
    pub(super) fn setup_guide_group(cx: &mut Context<Kagan>) -> Group {
        group(
            "setup-guide",
            "Setup guide",
            vec![row(
                "setup-guide",
                "Setup guide",
                "Show the first steps again on the empty window.",
                design::Button::secondary("setup-guide-show", "Show setup guide")
                    .on_click(cx.listener(|this, _, _, cx| this.set_setup_guide(true, cx)))
                    .into_any_element(),
            )],
        )
    }
    pub(super) fn branch_group(kagan: &Kagan, window: &Window, cx: &App) -> Group {
        let input = kagan.settings.branch_prefix.clone();
        let text = input.read(cx).value().trim().to_owned();
        let valid = kg_domain::prefs::valid_branch_prefix(&text);
        let danger = cx.theme().danger;
        let note = if valid {
            "Goes in front of the branch names kagan makes. It must end in / or -, such as feat/. Empty adds nothing.".to_owned()
        } else {
            format!(
                "Not a valid branch start. {}",
                kg_domain::prefs::BRANCH_PREFIX_RULE
            )
        };
        let field = design::Field::new("branch-prefix")
            .facts(Facts::input("Branch prefix", &input, cx))
            .focused(input.focus_handle(cx).is_focused(window))
            .invalid(!valid)
            .render(
                Input::new(&input)
                    .bordered(false)
                    .focus_ring(false)
                    .small()
                    .text_size(px(crate::theme::type_body(cx)))
                    .w(px(forms::BRANCH_PREFIX_WIDTH)),
                cx,
            );
        let mut prefix = row(
            "branch-prefix",
            "Branch prefix",
            &note,
            div()
                .w(px(forms::BRANCH_PREFIX_WIDTH))
                .child(field)
                .into_any_element(),
        );
        if !valid {
            prefix.note_content = Some(div().text_color(danger).child(note).into_any_element());
        }
        group("branches", "Branches", vec![prefix])
    }
    pub(super) fn general(
        agent: bool,
        notify: NotifyLevel,
        confirm_archive: bool,
        window: &mut Window,
        cx: &mut App,
    ) -> Group {
        group(
            "agents",
            "Agents",
            vec![
                row(
                    "agent-integration",
                    "Agent integration",
                    "Off keeps kagan’s tools out of the agents it starts.",
                    switch(
                        "agent-integration",
                        "Agent integration",
                        agent,
                        window,
                        cx,
                        |on, _, cx| {
                            set_flag(kg_domain::prefs::AGENT_INTEGRATION, on, cx);
                        },
                    ),
                ),
                notify_row(notify, window, cx),
                row(
                    "confirm-archive",
                    "Ask before archiving",
                    "Ask before a thread's child threads leave with it.",
                    switch(
                        "confirm-archive",
                        "Ask before archiving",
                        confirm_archive,
                        window,
                        cx,
                        |on, _, cx| {
                            set_flag(kg_domain::prefs::CONFIRM_ARCHIVE, on, cx);
                        },
                    ),
                ),
            ],
        )
    }
    pub(super) fn archived_group(kagan: &Kagan, window: &mut Window, cx: &mut App) -> Group {
        let on = kagan.prefs.read(cx).delete_archived;
        let days = &kagan.settings.archive_days;
        let typed = days.read(cx).value().trim().to_owned();
        let (low, high) = (
            kg_domain::prefs::DELETE_ARCHIVED_DAYS_MIN,
            kg_domain::prefs::DELETE_ARCHIVED_DAYS_MAX,
        );
        let range_note = || format!("Not saved. Use {low} to {high} days.");
        let kept_note = || {
            format!(
                "Kagan checks while it runs: a thread archived longer than this is deleted with its history. A thread in a personal folder stays archived, and its files are kept. From {low} to {high} days."
            )
        };
        let (note, invalid) = match typed.parse::<u64>() {
            Err(_) if typed.is_empty() => (range_note(), true),
            Err(_) if typed.parse::<u128>().is_ok() => (range_note(), true),
            Err(_) => (
                format!("Not saved: that is not a whole number. Use {low} to {high} days."),
                true,
            ),
            Ok(days) if kg_domain::prefs::delete_archived_days(days).is_none() => {
                (range_note(), true)
            }
            _ => (kept_note(), false),
        };
        let field = crate::design::Field::new("delete-archived-days")
            .facts(Facts::input("Days an archived thread is kept", days, cx))
            .focused(days.focus_handle(cx).is_focused(window))
            .render(
                Input::new(days)
                    .bordered(false)
                    .focus_ring(false)
                    .text_size(px(crate::theme::type_body(cx)))
                    .w(px(crate::design::fixed::NUMBER_FIELD))
                    .min_h(px(crate::design::fixed::FORM_CONTROL_HEIGHT)),
                cx,
            );
        let control = h_flex()
            .gap(px(space(SpaceStep::Sm, cx)))
            .items_center()
            .child(div().w(px(crate::design::fixed::NUMBER_FIELD)).child(field))
            .child(
                div()
                    .type_caption(cx)
                    .text_color(cx.theme().muted_foreground)
                    .child("days"),
            )
            .child(switch(
                "delete-archived",
                "Delete archived threads",
                on,
                window,
                cx,
                |on, _, cx| {
                    set_flag(kg_domain::prefs::DELETE_ARCHIVED, on, cx);
                },
            ))
            .into_any_element();
        let mut archived = row(
            "archived-cleanup",
            "Delete archived threads after",
            &note,
            control,
        );
        if invalid {
            archived.note_content = Some(
                div()
                    .text_color(cx.theme().danger)
                    .child(note)
                    .into_any_element(),
            );
        }
        group("archived", "Archived", vec![archived])
    }
    pub(super) fn notify_row(level: NotifyLevel, window: &mut Window, cx: &mut App) -> Row {
        let choices = [
            (NotifyLevel::All, "all", "All"),
            (NotifyLevel::Asks, "asks", "Questions"),
            (NotifyLevel::Off, "off", "Off"),
        ];
        let mut control = crate::design::Segmented::new("notify", "Notifications");
        for (choice, id, label) in choices {
            control = control.segment(crate::design::Segment::new(
                format!("notify-{id}"),
                label,
                choice == level,
                move |_, _, cx| {
                    save(
                        Op::Preference(PreferenceOp::Set {
                            key: kg_domain::prefs::NOTIFY.into(),
                            value: json!(choice),
                        }),
                        cx,
                    );
                },
            ));
        }
        row(
            "notify",
            "Notifications",
            "Post a system notification for a thread that is off screen: for every reply, only for its questions, or never.",
            control.render(window, cx),
        )
    }
    pub(super) fn agents(
        kagan: &Kagan,
        agent: bool,
        notify: NotifyLevel,
        confirm_archive: bool,
        window: &mut Window,
        cx: &mut App,
    ) -> Group {
        let mut group = general(agent, notify, confirm_archive, window, cx);
        let mut rules = row(
            "agent-rules",
            "Agent rules",
            "Text each agent is told when it starts. Projects add their own from the project menu.",
            kagan.settings.rules.clone().into_any_element(),
        );
        rules.wide = true;
        group.rows.push(rules);
        group
    }
    pub(super) fn program_group(kagan: &Kagan, window: &mut Window, cx: &mut App) -> Option<Group> {
        let project = kagan
            .screen
            .covered_thread(cx)
            .and_then(|thread| {
                kagan
                    .record(&thread, cx)
                    .map(|thread| thread.project_id.clone())
            })
            .or_else(|| {
                kagan
                    .sidebar
                    .read(cx)
                    .listing
                    .projects
                    .first()
                    .map(|project| project.id.clone())
            })?;
        let name = kagan
            .sidebar
            .read(cx)
            .project(&project)
            .map_or_default(|project| project.name.clone());
        let focus = crate::design::tab_stop(window, cx, "program-door-focus");
        let door = design::Button::secondary("program-door", "Open the project")
            .focus(&focus)
            .on_click(move |_, _, cx| {
                save(
                    Op::Settings(kg_domain::SettingsOp::Project {
                        id: project.clone(),
                    }),
                    cx,
                );
            });
        let mut row = row(
            "default-program",
            "Default program",
            &format!(
                "Each project sets its own on its page. {name} starts its new threads with it."
            ),
            door.into_any_element(),
        );
        row.keywords = "programs agents".into();
        Some(group("program", "Programs", vec![row]))
    }
    #[derive(Clone, Copy)]
    pub(super) struct Flag {
        pub(super) id: &'static str,
        pub(super) title: &'static str,
        pub(super) body: &'static str,
        pub(super) key: &'static str,
    }
    #[cfg(feature = "desktop")]
    pub(super) const PLUGIN_STATUS_FLAG: Flag = Flag {
        id: "plugin-status",
        title: "Plugin status",
        body: "Show items that plugins add to the activity strip. Off hides them all; each plugin can still be turned off in Installed.",
        key: kg_domain::prefs::PLUGIN_STATUS,
    };
    pub(super) const COPY_ON_SELECT_FLAG: Flag = Flag {
        id: "copy-on-select",
        title: "Copy on select",
        body: "Selecting text copies it, in a terminal and in a chat.",
        key: kg_domain::prefs::TERMINAL_COPY_ON_SELECT,
    };
    pub(super) const CHAT_LINKS_FLAG: Flag = Flag {
        id: "chat-links",
        title: "Open chat links in the Browser tab",
        body: "Click a link in a chat to open it in the Browser tab. Off opens links in your system browser.",
        key: kg_domain::prefs::CHAT_LINKS_BROWSER,
    };
    pub(super) const TERMINAL_LINKS_FLAG: Flag = Flag {
        id: "terminal-links",
        title: "Open terminal links in the Browser tab",
        body: "Click a link in a terminal with Cmd, or Ctrl off macOS, to open it in the Browser tab. Off opens links in your system browser.",
        key: kg_domain::prefs::TERMINAL_LINKS_BROWSER,
    };
    pub(super) fn flag_row(flag: Flag, on: bool, window: &mut Window, cx: &mut App) -> Row {
        let key = flag.key;
        row(
            flag.id,
            flag.title,
            flag.body,
            switch(flag.id, flag.title, on, window, cx, move |on, _, cx| {
                set_flag(key, on, cx);
            }),
        )
    }
    pub(super) fn environment(kagan: &Kagan) -> Group {
        group(
            "environment",
            "Environment variables",
            vec![row(
                "environment-variables",
                "Variables",
                "Set once for every program kagan starts. A value is hidden after you set it.",
                kagan.settings.variables.clone().into_any_element(),
            )],
        )
    }
}
#[cfg(feature = "desktop")]
mod installed {
    use super::Kagan;
    use super::row::{Group, Row, row, switch};
    use crate::design::{self, Empty, SpaceStep, space};
    use crate::kagan::controls::{act, dispatch};
    use crate::kagan::plugin_actions::answer;
    use crate::kagan::plugin_actions::state::{
        CheckPluginUpdates, InstallPlugin, ReloadPlugin, RemovePlugin, ShowPluginLogs,
        ToggleInstallForm, TogglePluginDetails, TogglePluginEnabled, UpdateAllPlugins,
        UpdatePlugin, set_rail,
    };
    use crate::kagan::settings::row::set_flag;
    use crate::theme::{SpaceScale as _, TypeScale as _};
    use crate::ui_observe::UiObserveExt as _;
    use crate::ui_registry::Facts;
    use gpui::{
        AnyElement, App, Context, ElementId, FocusHandle, Focusable as _, InteractiveElement,
        IntoElement, ParentElement as _, Role, Styled as _, Window, div, px,
    };
    use kg_domain::{PluginId, PluginOp, RailAction, is_git_source};
    use kg_kit::component::input::Input;
    use kg_kit::component::{ActiveTheme as _, Sizable as _, h_flex};
    use kg_plugins::{PluginHost, PluginStatus};
    mod log {
        use crate::kagan::settings::Kagan;
        use crate::kagan::settings::row::{Row, row};
        use crate::theme::TypeScale as _;
        use crate::ui_observe::UiObserveExt as _;
        use crate::ui_registry::Facts;
        use gpui::{
            Context, ElementId, InteractiveElement as _, IntoElement, ParentElement as _, Role,
            Styled as _, div,
        };
        use kg_domain::PluginId;
        use kg_kit::component::{ActiveTheme as _, v_flex};
        fn lines(text: &str) -> String {
            text.lines().map(line).collect::<Vec<_>>().join("\n")
        }
        fn line(line: &str) -> String {
            let Ok(value) = serde_json::from_str::<serde_json::Value>(line) else {
                return line.to_owned();
            };
            let (Some(level), Some(message)) = (
                value.get("level").and_then(serde_json::Value::as_str),
                value.get("message").and_then(serde_json::Value::as_str),
            ) else {
                return line.to_owned();
            };
            let clock = value
                .get("at")
                .and_then(serde_json::Value::as_i64)
                .and_then(|at| jiff::Timestamp::from_millisecond(at).ok())
                .map(|time| {
                    time.to_zoned_datetime(jiff::tz::TimeZone::system())
                        .strftime("%H:%M:%S")
                        .to_string()
                });
            match clock {
                Some(clock) => format!("{clock} {level} {message}"),
                None => format!("{level} {message}"),
            }
        }
        pub(super) fn log_row(id: &PluginId, text: &str, cx: &mut Context<Kagan>) -> Row {
            let shown = lines(text);
            let body = if shown.is_empty() {
                div()
                    .type_caption(cx)
                    .text_color(cx.theme().muted_foreground)
                    .child("No log lines yet.")
                    .into_any_element()
            } else {
                v_flex()
                    .gap(gpui::px(crate::design::fixed::GAP_TIGHT))
                    .children(
                        shown
                            .lines()
                            .map(|line| div().type_caption(cx).child(line.to_owned())),
                    )
                    .into_any_element()
            };
            let body = div()
                .id(ElementId::Name(format!("plugin-log-{}", id.0).into()))
                .ui_observe_as(Facts {
                    role: Role::Label,
                    value: Some(shown.into()),
                    ..Facts::button("Recent log")
                })
                .child(body)
                .into_any_element();
            Row {
                wide: true,
                ..row(
                    "log",
                    "Recent log",
                    "The last lines this plugin wrote.",
                    body,
                )
            }
        }
    }
    mod waiting {
        use crate::design;
        use crate::kagan::dispatch;
        use crate::kagan::settings::row::{Row, row};
        use gpui::{AnyElement, App, ClickEvent, IntoElement, Window, div};
        use kg_domain::{Op, PluginOp};
        use kg_plugins::PluginHost;
        pub(super) enum InstallState {
            Downloading,
            Asking { ask: String },
            Finishing,
        }
        pub(super) fn install_state(cx: &App) -> Option<InstallState> {
            let host = PluginHost::try_global(cx)?;
            let host = host.read(cx);
            host.installing()?;
            if host.stoppable() {
                return Some(InstallState::Downloading);
            }
            Some(match install_approval(cx) {
                Some(ask) => InstallState::Asking { ask },
                None => InstallState::Finishing,
            })
        }
        fn install_approval(cx: &App) -> Option<String> {
            crate::HostClient::global(cx)
                .approvals(cx)
                .into_iter()
                .find(|approval| approval.title.starts_with("Install "))
                .map(|approval| {
                    approval
                        .title
                        .trim_start_matches("Install ")
                        .trim_end_matches('?')
                        .to_owned()
                })
        }
        pub(super) fn install_waiting_row(state: InstallState) -> Row {
            match state {
                InstallState::Asking { ask } => row(
                    "install-waiting",
                    "Waiting for approval",
                    &format!("The question above installs {ask}. Its Cancel gives up the install."),
                    div().into_any_element(),
                ),
                InstallState::Finishing => row(
                    "install-waiting",
                    "Installing plugin…",
                    "",
                    div().into_any_element(),
                ),
                InstallState::Downloading => row(
                    "install-waiting",
                    "Installing plugin…",
                    "Cancel stops the download. A git address gives up after 2 minutes.",
                    cancel(|_, _, cx| {
                        dispatch::logged(Op::Plugin(PluginOp::CancelInstall), cx);
                    }),
                ),
            }
        }
        fn cancel(click: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static) -> AnyElement {
            design::Button::secondary("plugin-install-cancel", "Cancel")
                .on_click(click)
                .into_any_element()
        }
    }
    use log::log_row;
    use waiting::{install_state, install_waiting_row};
    pub(super) fn group(kagan: &Kagan, window: &mut Window, cx: &mut Context<Kagan>) -> Group {
        let (statuses, safe_mode, forced) = match PluginHost::try_global(cx) {
            Some(host) => {
                let host = host.read(cx);
                (host.status(), host.safe_mode(), host.safe_mode_forced())
            }
            None => (Vec::new(), false, false),
        };
        let installing = install_state(cx);
        let empty = statuses.is_empty();
        let busy = installing.is_some();
        let mut rows = vec![safe_mode_row(safe_mode, forced, window, cx)];
        if let Some(state) = installing {
            rows.push(install_waiting_row(state));
        } else {
            if kagan.plugins.form || !empty {
                rows.push(install_row(kagan));
            }
            if kagan.plugins.form {
                rows.push(form_row(kagan, cx));
            }
        }
        if empty && !busy {
            rows.push(empty_row(kagan, cx));
        }
        if statuses
            .iter()
            .any(|status| kg_domain::is_git_source(&status.source))
        {
            rows.push(updates_row(kagan));
        }
        for status in &statuses {
            rows.extend(plugin_rows(kagan, status, window, cx));
        }
        let hidden: Vec<PluginId> = kagan.sidebar.read(cx).hidden_rail.iter().cloned().collect();
        for id in &hidden {
            let name = statuses
                .iter()
                .find(|status| &status.id == id)
                .map_or(id.0.as_str(), |status| status.name.as_str());
            rows.push(rail_row(id, name));
        }
        super::row::group("installed", "", rows)
    }
    fn safe_mode_row(on: bool, forced: bool, window: &mut Window, cx: &mut Context<Kagan>) -> Row {
        let title = if on {
            "Safe mode is on — plugins are paused"
        } else {
            "Safe mode"
        };
        let note = if forced {
            "Started with --safe-mode. Restart kagan without it to turn plugins back on; grants and data are kept."
        } else if on {
            "No plugin runs. Grants and data are kept."
        } else {
            "Pause every plugin. Grants and data are kept."
        };
        let control = if forced {
            div().into_any_element()
        } else {
            switch(
                "plugin-safe-mode",
                "Safe mode",
                on,
                window,
                cx,
                |on, _, cx| set_flag(kg_domain::prefs::PLUGIN_SAFE_MODE, on, cx),
            )
        };
        row("safe-mode", title, note, control)
    }
    fn empty_row(kagan: &Kagan, cx: &mut Context<Kagan>) -> Row {
        let mut empty = Empty::new(
            "installed-empty",
            "No plugins yet.",
            crate::kagan::setup_guide::PLUGIN_ADDS,
            kg_kit::icons::IconName::Puzzle,
        );
        if !kagan.plugins.form {
            let install = design::Button::primary("plugin-install-open", "Install a plugin…")
                .on_click(dispatch(ToggleInstallForm));
            let make = design::Button::quiet("plugin-empty-make", "Make one with an agent…")
                .on_click(cx.listener(|this, _, window, cx| this.add_plugin(window, cx)));
            empty = empty.action(
                h_flex()
                    .justify_center()
                    .gap_sm(cx)
                    .child(install)
                    .child(make),
            );
        }
        Row {
            wide: true,
            bare: true,
            ..row("none-empty", "", "", empty.into_any_element())
        }
    }
    fn rail_row(id: &PluginId, name: &str) -> Row {
        let show = {
            let id = id.clone();
            design::Button::secondary(format!("rail-show-{}", id.0), "Show")
                .on_click(move |_, _, cx| set_rail(id.clone(), RailAction::Show, cx))
        };
        row(
            &format!("rail-hidden-{}", id.0),
            &format!("{name} icons are hidden from the rail"),
            "They still open from menus, kg and the command palette.",
            show.into_any_element(),
        )
    }
    fn install_row(kagan: &Kagan) -> Row {
        let label = if kagan.plugins.form {
            "Cancel"
        } else {
            "Install plugin…"
        };
        row(
            "install",
            "Install a plugin",
            "A folder on this computer, or a git address with a ref: git:<url>@<ref>.",
            design::Button::quiet("plugin-install-open", label)
                .on_click(dispatch(ToggleInstallForm))
                .into_any_element(),
        )
    }
    fn updates_row(kagan: &Kagan) -> Row {
        let busy = kagan.plugins.busy;
        let mut check = design::Button::secondary("plugin-updates-check", "Check for updates")
            .on_click(dispatch(CheckPluginUpdates));
        if busy {
            check = check.disabled("Checking for updates");
        }
        let check = check.into_any_element();
        let found = kagan.plugins.updates.as_ref();
        let behind: Vec<&str> = found.map_or_default(|found| {
            found
                .plugins
                .iter()
                .map(|plugin| plugin.name.as_str())
                .collect()
        });
        if let Some(note) = &kagan.plugins.note {
            return row("plugin-updates", "Plugin updates", note, check);
        }
        if !behind.is_empty() {
            let mut all = design::Button::secondary("plugin-updates-all", "Update all")
                .on_click(dispatch(UpdateAllPlugins));
            if busy {
                all = all.disabled("Updating plugins");
            }
            let all = all.into_any_element();
            return row(
                "plugin-updates",
                "Plugin updates",
                &format!("Behind their ref: {}.", behind.join(", ")),
                all,
            );
        }
        let note = match found {
        Some(found) if !found.failed.is_empty() => found.failed.join(" "),
        Some(_) => "Every git plugin is up to date.".to_owned(),
        None => "Looks for a newer commit on each git plugin's ref. A plugin pinned to a commit is skipped.".to_owned(),
    };
        row("plugin-updates", "Plugin updates", &note, check)
    }
    fn form_row(kagan: &Kagan, cx: &mut Context<Kagan>) -> Row {
        let field = kagan.plugins.source.focus_handle(cx);
        let source = div()
            .id("plugin-source")
            .ui_observe_as(Facts::input(
                "Plugin folder or git address",
                &kagan.plugins.source,
                cx,
            ))
            .flex_1()
            .min_w_0()
            .child(
                Input::new(&kagan.plugins.source)
                    .text_size(gpui::px(crate::theme::type_body(cx)))
                    .small(),
            );
        let empty = kagan.plugins.source.read(cx).value().trim().is_empty();
        let install =
            design::Button::primary("plugin-install", "Install").on_click(move |_, window, cx| {
                window.focus(&field, cx);
                window.dispatch_action(Box::new(InstallPlugin), cx);
            });
        let install = if empty {
            install.disabled("Choose a plugin folder or git address first.")
        } else {
            install
        };
        let choose = design::Button::secondary("plugin-choose-folder", "Choose…")
            .on_click(cx.listener(|this, _, _, cx| this.choose_plugin_folder(cx)));
        Row {
            wide: true,
            bare: true,
            ..row(
                "install-form",
                "Folder or git address",
                "",
                div()
                    .id("plugin-install-form")
                    .key_context("PluginInstall")
                    .on_action(cx.listener(|this, _: &InstallPlugin, _, cx| {
                        crate::kagan::person::with_person_action(|action| {
                            this.install_plugin(action, cx);
                        });
                    }))
                    .child(
                        h_flex()
                            .gap_sm(cx)
                            .child(source)
                            .child(choose)
                            .child(install),
                    )
                    .into_any_element(),
            )
        }
    }
    fn plugin_rows(
        kagan: &Kagan,
        status: &PluginStatus,
        window: &mut Window,
        cx: &mut Context<Kagan>,
    ) -> Vec<Row> {
        let id = status.id.clone();
        let open = kagan.plugins.expanded.as_ref() == Some(&id);
        let version = status
            .version
            .as_deref()
            .map_or(String::new(), |version| format!(" {version}"));
        let mut parts = Vec::new();
        if status.error.as_deref().is_some() {
            parts.push("Failed".to_owned());
        } else if !status.enabled {
            parts.push("Off".to_owned());
        }
        if let Some(note) = status.note.as_deref() {
            parts.push(note.to_owned());
        }
        if let Some(kept) = status.kept.as_deref() {
            parts.push(kept.to_owned());
        }
        let addition = addition_note(status, cx);
        if !addition.is_empty() {
            parts.push(addition);
        }
        let note = parts.join(" · ");
        let (head, focus) = plugin_head(kagan, status, window, cx);
        let head = row(
            &id.0,
            &format!("{}{version}", status.name.as_str()),
            &note,
            head,
        );
        let mut rows = vec![head];
        if open {
            rows.push(details_row(status, &focus, cx));
            if let Some((logged, text)) = &kagan.plugins.logs
                && *logged == id
            {
                rows.push(log_row(logged, text, cx));
            }
        }
        rows
    }
    fn plugin_head(
        kagan: &Kagan,
        status: &PluginStatus,
        window: &mut Window,
        cx: &mut Context<Kagan>,
    ) -> (AnyElement, FocusHandle) {
        let id = status.id.clone();
        let open = kagan.plugins.expanded.as_ref() == Some(&id);
        let focus = crate::design::tab_stop(
            window,
            cx,
            ElementId::Name(format!("plugin-row-focus-{}", id.0).into()),
        );
        if kagan.plugins.focus.as_ref() == Some(&id) {
            let focus = focus.clone();
            cx.defer_in(window, move |this, window, cx| {
                this.plugins.focus = None;
                window.focus(&focus, cx);
            });
        }
        let switch_focus = focus.clone();
        let toggle = switch(
            &format!("plugin-{}", id.0),
            status.name.as_str(),
            status.enabled,
            window,
            cx,
            move |_, window, cx| {
                window.focus(&switch_focus, cx);
                window.dispatch_action(Box::new(TogglePluginEnabled), cx);
            },
        );
        let details = act(
            format!("plugin-details-{}", id.0),
            if open { "Hide details" } else { "Details…" },
            focus.clone(),
            TogglePluginDetails,
        );
        let keyed = if is_git_source(&status.source) {
            "PluginRow PluginUpdate"
        } else {
            "PluginRow"
        };
        let head = h_flex()
            .id(ElementId::Name(format!("plugin-row-{}", id.0).into()))
            .ui_observe_as(Facts {
                role: Role::ListBoxOption,
                focus: Some(focus.clone()),
                ..Facts::button(status.name.as_str().to_owned())
            })
            .track_focus(&focus)
            .tab_stop(true)
            .key_context(keyed)
            .focus(|row| row.border_1().border_color(cx.theme().ring))
            .rounded(cx.theme().radius)
            .px(px(space(SpaceStep::Xs, cx)))
            .gap_sm(cx)
            .items_center()
            .type_caption(cx)
            .text_color(cx.theme().muted_foreground);
        let head = head.child(details).child(toggle);
        let head = row_keys(head, &id, is_git_source(&status.source), cx);
        (head.into_any_element(), focus)
    }
    fn addition_note(status: &PluginStatus, cx: &mut Context<Kagan>) -> String {
        if !status.enabled {
            return String::new();
        }
        let id = status.id.clone();
        let mut parts = Vec::new();
        if let Ok(list) = kg_plugins::contributions(cx)
            && let Some((_, ui)) = list.iter().find(|(plugin, _)| plugin == &id)
        {
            for panel in &ui.panels {
                parts.push(panel.title.clone());
            }
        }
        if let Some(host) = PluginHost::try_global(cx) {
            let host = host.read(cx);
            let commands = host
                .commands()
                .iter()
                .filter(|command| command.plugin == id)
                .count();
            let settings = host.settings(&id).len();
            if settings > 0 {
                parts.push(format!(
                    "{settings} {}",
                    if settings == 1 { "setting" } else { "settings" }
                ));
            }
            if commands > 0 {
                parts.push(format!(
                    "{commands} {}",
                    if commands == 1 { "command" } else { "commands" }
                ));
            }
        }
        match parts.len() {
            0 => String::new(),
            1 => format!("Adds {}.", parts[0]),
            _ => {
                let last = parts.pop().unwrap_or_default();
                format!("Adds {} and {last}.", parts.join(", "))
            }
        }
    }
    fn row_keys<E: InteractiveElement>(
        row: E,
        id: &PluginId,
        git: bool,
        cx: &mut Context<Kagan>,
    ) -> E {
        let row = answer::<TogglePluginDetails, _>(row, id, cx, |this, id, cx| {
            this.toggle_details(id, cx);
        });
        let row = answer::<TogglePluginEnabled, _>(row, id, cx, |this, id, cx| {
            this.toggle_plugin_enabled(id, cx);
        });
        let row = if git {
            answer::<UpdatePlugin, _>(row, id, cx, |this, id, cx| {
                let op = PluginOp::Update {
                    target: kg_domain::UpdateTarget::One(id.clone()),
                    thread_id: None,
                };
                this.plugin_op(op, "update the plugin", |_, _, _| {}, cx);
            })
        } else {
            row
        };
        let row = answer::<ReloadPlugin, _>(row, id, cx, |this, id, cx| {
            let op = PluginOp::Reload {
                id: id.clone(),
                thread_id: None,
            };
            this.plugin_op(op, "reload the plugin", |_, _, _| {}, cx);
        });
        let row = answer::<ShowPluginLogs, _>(row, id, cx, |this, id, cx| {
            this.show_plugin_logs(id, cx);
        });
        answer::<RemovePlugin, _>(row, id, cx, |this, id, cx| {
            let op = PluginOp::Remove {
                id: id.clone(),
                thread_id: None,
            };
            crate::kagan::person::with_person_action(|action| {
                this.plugin_op_person_only(op, action, "remove the plugin", |_, _, _| {}, cx);
            });
        })
    }
    fn details_row(status: &PluginStatus, focus: &gpui::FocusHandle, cx: &App) -> Row {
        let id = status.id.clone();
        let powers = if status.powers.is_empty() {
            "no powers".to_owned()
        } else {
            status.powers.join("; ")
        };
        let mut note = format!("{} · {powers}", status.source);
        if let Some(error) = status.error.as_deref() {
            note = format!("{note} · {error}");
        }
        if let Some(extra) = status.note.as_deref() {
            note = format!("{note} · {extra}");
        }
        if let Some(extra) = status.kept.as_deref() {
            note = format!("{note} · {extra}");
        }
        let git = is_git_source(&status.source);
        let mut actions = h_flex().gap_sm(cx).flex_wrap();
        if git {
            actions = actions.child(act(
                format!("plugin-update-{}", id.0),
                "Update",
                focus.clone(),
                UpdatePlugin,
            ));
        }
        let actions = actions
            .child(act(
                format!("plugin-reload-{}", id.0),
                "Reload",
                focus.clone(),
                ReloadPlugin,
            ))
            .child(act(
                format!("plugin-logs-{}", id.0),
                "Logs",
                focus.clone(),
                ShowPluginLogs,
            ))
            .child(act(
                format!("plugin-remove-{}", id.0),
                "Remove…",
                focus.clone(),
                RemovePlugin,
            ));
        Row {
            wide: true,
            ..row(
                &format!("{}-details", id.0),
                "Details",
                &note,
                actions.into_any_element(),
            )
        }
    }
    #[cfg(test)]
    mod tests {
        use crate::kagan::plugin_actions::state::update_outcome;
        use kg_domain::PluginId;
        #[test]
        fn an_update_outcome_names_each_failure_and_each_plugin_that_needs_approval() {
            let note = update_outcome(
                &[PluginId("dev.test.a".into())],
                &["dev.test.b: remote is gone".into()],
                &[PluginId("dev.test.c".into())],
            );
            assert!(note.contains("dev.test.b: remote is gone"), "{note}");
            assert!(note.contains("dev.test.c"), "{note}");
            assert!(note.contains("approve"), "{note}");
        }
    }
}
mod keyboard {
    mod caps {
        use crate::design::Keycap;
        use gpui::Keystroke;
        pub(super) fn caps(id: &str, strokes: &[Keystroke]) -> Vec<Keycap> {
            strokes
                .iter()
                .enumerate()
                .map(|(at, stroke)| {
                    Keycap::new(
                        format!("shortcut-{id}-{at}"),
                        crate::design::Kbd::format(stroke),
                    )
                })
                .collect()
        }
        pub(super) fn parse(key: &str) -> Vec<Keystroke> {
            key.split_whitespace()
                .filter_map(|key| crate::keys::parse_key(key).ok())
                .collect()
        }
        pub(super) fn taken(key: &str, by: &str) -> String {
            format!(
                "{} is used by {by}.",
                crate::kagan::controls::keys_text(&parse(key))
            )
        }
    }
    mod menu {
        use crate::design;
        use crate::kagan::controls::control;
        use crate::kagan::settings::Kagan;
        use crate::kagan::settings::keyboard::shortcut::Save;
        use crate::ui_observe::UiObserveExt as _;
        use crate::ui_registry::Facts;
        use gpui::{
            AnyElement, App, ElementId, InteractiveElement as _, IntoElement, ParentElement as _,
            Role, WeakEntity, div,
        };
        use kg_kit::component::menu::{PopupMenu, PopupMenuItem};
        use kg_kit::icons::IconName;
        #[derive(Clone)]
        pub(super) struct RowMenu {
            pub(super) id: String,
            pub(super) action: String,
            pub(super) reset: bool,
            pub(super) remove: bool,
            pub(super) kagan: WeakEntity<Kagan>,
        }
        impl RowMenu {
            pub(super) fn build(&self, menu: PopupMenu) -> PopupMenu {
                let mut menu = menu;
                if self.reset {
                    let action = self.action.clone();
                    let kagan = self.kagan.clone();
                    menu = menu.item(item(
                        format!("shortcut-{}-reset", self.id),
                        "Reset to default",
                        move |cx| {
                            _ = kagan
                                .update(cx, |this, cx| this.reset_shortcut(action.clone(), cx));
                        },
                    ));
                }
                if self.remove {
                    let action = self.action.clone();
                    let kagan = self.kagan.clone();
                    menu = menu.item(item(
                        format!("shortcut-{}-remove", self.id),
                        "Remove",
                        move |cx| {
                            _ = kagan.update(cx, |this, cx| {
                                this.save_shortcut(action.clone(), Save::Remove, cx);
                            });
                        },
                    ));
                }
                menu
            }
        }
        fn item(
            id: String,
            label: &'static str,
            act: impl Fn(&mut App) + 'static,
        ) -> PopupMenuItem {
            PopupMenuItem::element(move |_, _| {
                div()
                    .id(ElementId::Name(id.clone().into()))
                    .ui_observe_as(Facts {
                        role: Role::MenuItem,
                        ..Facts::button(label)
                    })
                    .child(label)
            })
            .on_click(move |_, _, cx| act(cx))
        }
        pub(super) fn menu_button(menu: &RowMenu) -> AnyElement {
            let id = format!("shortcut-{}-menu", menu.id);
            let opened = menu.clone();
            let tip = match (menu.reset, menu.remove) {
                (true, true) => "Reset this key to the default, or remove it",
                (true, false) => "Reset this key to the default",
                (false, _) => "Remove this key",
            };
            control(
                id.clone(),
                Facts {
                    focus: None,
                    ..Facts::button("Shortcut actions")
                },
                design::IconButton::new(
                    format!("{id}-button"),
                    IconName::Ellipsis,
                    "Shortcut actions",
                )
                .tooltip(tip)
                .skip_tab()
                .menu(move |menu, _, _| opened.build(menu)),
            )
            .into_any_element()
        }
    }
    mod note {
        use super::caps::parse;
        #[cfg(feature = "desktop")]
        use super::caps::taken;
        use crate::kagan::controls::{action_row, keys_text};
        use crate::kagan::settings::Kagan;
        use crate::kagan::settings::keyboard::shortcut::{
            Labels, Recording, Save, Shortcut, button, label,
        };
        use crate::plugins::{Refused, Why};
        use crate::theme::TypeScale as _;
        use crate::ui_observe::UiObserveExt as _;
        use gpui::{
            AnyElement, Context, ElementId, InteractiveElement as _, IntoElement,
            ParentElement as _, StatefulInteractiveElement as _, Styled as _, Window, div,
        };
        use kg_kit::component::ActiveTheme as _;
        pub(super) struct Line {
            pub(super) text: String,
            tone: Tone,
            pub(super) take: Option<(String, String)>,
            pub(super) reset: bool,
            pub(super) remove: bool,
        }
        #[derive(Clone, Copy, PartialEq, Eq)]
        enum Tone {
            Muted,
            Needs,
            Failed,
        }
        pub(super) fn note_for(
            kagan: &Kagan,
            shortcut: &Shortcut,
            recording: Recording<'_>,
            refused: &[Refused],
            labels: &Labels,
        ) -> Line {
            let action = shortcut.target.to_string();
            let mut line = Line {
                text: String::new(),
                tone: Tone::Muted,
                take: None,
                reset: shortcut.changed,
                remove: !shortcut.keys.is_empty(),
            };
            if !recording.is_off() {
                line.text = String::from(match recording {
                    Recording::Next(_) => "Press the next key, Escape cancels.",
                    _ => "Press a key, Escape cancels.",
                });
                return line;
            }
            let mut said: Vec<String> = Vec::new();
            let decision = kagan
                .settings
                .keyboard
                .replace
                .as_ref()
                .filter(|(held, _, _)| *held == action);
            if let Some((_, key, owner)) = decision {
                line.tone = Tone::Needs;
                let other = label(labels, owner);
                said.push(format!(
                    "{} would leave {other} with no key.",
                    keys_text(&parse(key))
                ));
                line.take = Some((key.clone(), owner.clone()));
            }
            for refused in refused.iter().filter(|refused| refused.action == action) {
                line.tone = Tone::Failed;
                say(&mut said, &refused.why, &refused.key, labels);
            }
            if decision.is_none()
                && let Some((_, fault)) = kagan
                    .settings
                    .keyboard
                    .fault
                    .as_ref()
                    .filter(|(held, _)| *held == action)
            {
                line.tone = Tone::Failed;
                said.push(fault.clone());
            }
            if said.is_empty()
                && let Some(fixed) = &shortcut.fixed
            {
                line.tone = Tone::Failed;
                said.push(fixed.clone());
            }
            #[cfg(feature = "desktop")]
            said.extend(
                refused
                    .iter()
                    .filter(|refused| matches!(&refused.why, Why::Taken(by) if *by == action))
                    .map(|refused| {
                        format!("{} also wants this key.", label(labels, &refused.action))
                    }),
            );
            #[cfg(not(feature = "desktop"))]
            let _ = &refused;
            if !shortcut.keys.is_empty() && shortcut.fixed.is_none() {
                said.extend(shortcut.shadowed.iter().map(|other| {
                    format!(
                        "{} is also {}. The screen in front gets the key.",
                        keys_text(&shortcut.keys),
                        label(labels, other)
                    )
                }));
            }
            if let Some((_, freed)) = kagan
                .settings
                .keyboard
                .freed
                .as_ref()
                .filter(|(held, _)| *held == action)
            {
                said.push(format!("{freed} has no key now."));
            }
            line.text = said.join(" ");
            line
        }
        fn say(said: &mut Vec<String>, why: &Why, key: &str, labels: &Labels) {
            #[cfg(not(feature = "desktop"))]
            {
                let _ = (said, why, key, labels);
            }
            #[cfg(feature = "desktop")]
            said.push(match why {
                Why::Taken(by) => taken(key, &label(labels, by)),
                Why::Unreadable(error) => format!("{key} is not a key kagan can read: {error}."),
            });
        }
        pub(super) fn note_line(
            id: &str,
            action: &str,
            line: Line,
            window: &mut Window,
            cx: &mut Context<Kagan>,
        ) -> AnyElement {
            let color = match line.tone {
                Tone::Muted => cx.theme().muted_foreground,
                Tone::Needs => cx.theme().warning,
                Tone::Failed => cx.theme().danger,
            };
            let text = line.text.clone();
            let note = div()
                .id(ElementId::Name(id.to_owned().into()))
                .ui_container()
                .aria_label(text.clone())
                .type_caption(cx)
                .text_color(color)
                .child(text);
            let Some((key, owner)) = line.take else {
                return note.into_any_element();
            };
            let shortcut = id
                .trim_start_matches("setting-row-")
                .trim_end_matches("-note")
                .to_owned();
            let taken = action.to_owned();
            let use_label = format!("Use {}", keys_text(&parse(&key)));
            action_row(
                note,
                [
                    button(
                        &shortcut,
                        "use",
                        &use_label,
                        window,
                        cx,
                        move |this, _, cx| {
                            this.save_shortcut(
                                taken.clone(),
                                Save::Take {
                                    key: key.clone(),
                                    owner: owner.clone(),
                                },
                                cx,
                            );
                        },
                    )
                    .into_any_element(),
                    button(
                        &shortcut,
                        "cancel",
                        "Cancel",
                        window,
                        cx,
                        move |this, _, cx| this.dismiss_conflict(cx),
                    )
                    .into_any_element(),
                ],
                cx,
            )
            .into_any_element()
        }
    }
    mod record {
        use super::caps::{parse, taken};
        use super::labels;
        use crate::kagan::controls::keys_text;
        use crate::kagan::settings::Kagan;
        use crate::kagan::settings::keyboard::shortcut::{Save, label};
        use crate::kagan::settings::state::Recorder;
        use gpui::{Context, Keystroke, Subscription, Window};
        use kg_core::{FIXED_KEYS, KeymapAction};
        use kg_domain::{KeymapOp, Op, OpError};
        fn is_default(action: &str, key: &str) -> bool {
            let Ok(KeymapAction::BuiltIn(shortcut)) = KeymapAction::parse(action) else {
                return false;
            };
            let default = kg_core::default_chord(shortcut.name, kg_domain::KeyPlatform::host())
                .unwrap_or_default();
            !default.is_empty() && parse(key) == parse(&default)
        }
        impl Recorder {
            fn anew(&self, recording: Option<(String, Subscription)>) -> Self {
                Self {
                    recording,
                    epoch: self.epoch,
                    ..Self::default()
                }
            }
        }
        impl Kagan {
            pub(super) fn begin_shortcut(
                &mut self,
                action: String,
                window: &mut Window,
                cx: &mut Context<Self>,
            ) {
                let kagan = cx.entity().downgrade();
                let here = window.window_handle();
                let intercept = cx.intercept_keystrokes(move |event, window, cx| {
                    if window.window_handle() != here
                        || matches!(
                            event.keystroke.key.as_str(),
                            "shift" | "control" | "alt" | "platform" | "function"
                        )
                    {
                        return;
                    }
                    let key = event.keystroke.clone();
                    if kagan
                        .update(cx, |this, cx| this.record_key(&key, cx))
                        .unwrap_or(false)
                    {
                        cx.stop_propagation();
                    }
                });
                self.settings.keyboard = self.settings.keyboard.anew(Some((action, intercept)));
                cx.notify();
            }
            fn record_key(&mut self, key: &Keystroke, cx: &mut Context<Self>) -> bool {
                let Some((action, _)) = self.settings.keyboard.recording.as_ref() else {
                    return false;
                };
                let action = action.clone();
                cx.notify();
                if !self.in_settings() {
                    return false;
                }
                let text = key.unparse(crate::keys::host_os());
                if text == "escape" {
                    self.recording_off();
                    cx.notify();
                    return true;
                }
                let Some(first) = self.settings.keyboard.first.take() else {
                    self.settings.keyboard.first = Some(text);
                    self.settings.keyboard.epoch = self.settings.keyboard.epoch.wrapping_add(1);
                    let epoch = self.settings.keyboard.epoch;
                    cx.spawn(async move |this, cx| {
                        cx.background_executor()
                            .timer(std::time::Duration::from_secs(1))
                            .await;
                        _ = this.update(cx, |this, cx| {
                            if this.settings.keyboard.epoch == epoch
                                && this.settings.keyboard.first.is_some()
                            {
                                this.finish_recording(cx);
                            }
                        });
                    })
                    .detach();
                    cx.notify();
                    return true;
                };
                self.recording_off();
                self.save_shortcut(action, Save::Key(format!("{first} {text}")), cx);
                true
            }
            fn finish_recording(&mut self, cx: &mut Context<Self>) {
                let Some((action, _)) = self.settings.keyboard.recording.take() else {
                    return;
                };
                let first = self.settings.keyboard.first.take().unwrap_or_default();
                if !first.is_empty() {
                    self.save_shortcut(action, Save::Key(first), cx);
                }
                cx.notify();
            }
            fn recording_off(&mut self) {
                self.settings.keyboard.recording = None;
                self.settings.keyboard.first = None;
            }
            pub(super) fn reset_shortcut(&mut self, action: String, cx: &mut Context<Self>) {
                self.settings.keyboard.fault = None;
                self.settings.keyboard.replace = None;
                self.settings.keyboard.freed = None;
                let op = Op::Keymap(KeymapOp::Set {
                    action,
                    key: String::new(),
                    reset: true,
                    replace: false,
                });
                let task = crate::kagan::dispatch::send(op, cx);
                cx.spawn(async move |this, cx| {
                    _ = task.await;
                    _ = this.update(cx, |_, cx| cx.notify());
                })
                .detach();
            }
            pub(super) fn dismiss_conflict(&mut self, cx: &mut Context<Self>) {
                self.settings.keyboard.fault = None;
                self.settings.keyboard.replace = None;
                cx.notify();
            }
            pub(super) fn save_shortcut(
                &mut self,
                action: String,
                save: Save,
                cx: &mut Context<Self>,
            ) {
                let op = match &save {
                    Save::Key(key) if is_default(&action, key) => KeymapOp::Set {
                        action: action.clone(),
                        key: String::new(),
                        reset: true,
                        replace: false,
                    },
                    Save::Key(key) => KeymapOp::Set {
                        action: action.clone(),
                        key: key.clone(),
                        reset: false,
                        replace: false,
                    },
                    Save::Take { key, .. } => KeymapOp::Set {
                        action: action.clone(),
                        key: key.clone(),
                        reset: false,
                        replace: true,
                    },
                    Save::Remove => KeymapOp::Remove {
                        action: action.clone(),
                    },
                };
                let asked = match &save {
                    Save::Key(key) | Save::Take { key, .. } => Some(key.clone()),
                    Save::Remove => None,
                };
                self.settings.keyboard.fault = None;
                self.settings.keyboard.replace = None;
                self.settings.keyboard.freed = None;
                let op = Op::Keymap(op);
                let saved = crate::kagan::dispatch::send(op, cx);
                cx.spawn(async move |this, cx| {
            let result = saved.await;
            this.update(cx, |this, cx| {
                let message = match result {
                    Ok(_) => {
                        if let Save::Take { owner, .. } = &save {
                            let freed = label(&labels(cx), owner);
                            this.settings.keyboard.freed = Some((action.clone(), freed));
                        }
                        cx.notify();
                        return;
                    }
                    Err(OpError::Conflict(owner)) => {
                        let chord = asked.as_deref().unwrap_or_default();
                        if FIXED_KEYS.iter().any(|key| key.name == owner) {
                            format!(
                                "{} belongs to {owner}, a fixed system key.",
                                keys_text(&parse(chord))
                            )
                        } else if matches!(
                            KeymapAction::parse(&owner),
                            Ok(KeymapAction::Plugin { .. })
                        ) {
                            format!(
                                "{} is a plugin command. Change or remove its key on its row first.",
                                label(&labels(cx), &owner)
                            )
                        } else {
                            this.settings.keyboard.replace =
                                Some((action.clone(), chord.to_owned(), owner.clone()));
                            taken(chord, &label(&labels(cx), &owner))
                        }
                    }
                    Err(error) => error.to_string(),
                };
                this.settings.keyboard.fault = Some((action.clone(), message));
                cx.notify();
            })
            .ok();
        })
        .detach();
            }
            pub(in crate::kagan) fn stop_recording(&mut self) {
                self.settings.keyboard = self.settings.keyboard.anew(None);
            }
        }
    }
    pub(super) mod shortcut {
        use crate::kagan::settings::Kagan;
        use gpui::{
            AnyElement, Context, ElementId, IntoElement as _, Keystroke, ParentElement as _,
            Styled as _, Window, div,
        };
        use kg_core::KeymapAction;
        use std::collections::BTreeMap;
        #[derive(Clone, Copy)]
        pub(super) enum Recording<'a> {
            Off,
            Start,
            Next(&'a str),
        }
        pub(super) enum Save {
            Key(String),
            Remove,
            Take { key: String, owner: String },
        }
        pub(super) struct Shortcut {
            pub(super) target: KeymapAction,
            pub(super) id: String,
            pub(super) title: String,
            pub(super) keys: Vec<Keystroke>,
            pub(super) changed: bool,
            pub(super) fixed: Option<String>,
            pub(super) shadowed: Vec<String>,
        }
        pub(super) type Labels = BTreeMap<String, String>;
        pub(super) fn label(labels: &Labels, action: &str) -> String {
            labels
                .get(action)
                .cloned()
                .unwrap_or_else(|| action.to_owned())
        }
        pub(in crate::kagan::settings) fn button(
            id: &str,
            name: &str,
            label: &str,
            window: &mut Window,
            cx: &mut Context<Kagan>,
            act: impl Fn(&mut Kagan, &mut Window, &mut Context<Kagan>) + 'static,
        ) -> AnyElement {
            let control_id = format!("shortcut-{id}-{name}");
            let scope = window
                .use_keyed_state(
                    ElementId::Name(format!("{control_id}-focus").into()),
                    cx,
                    |_, cx| cx.focus_handle(),
                )
                .read(cx)
                .clone();
            div()
                .flex_shrink_0()
                .child(
                    crate::design::Button::quiet(control_id, label.to_owned())
                        .focus(&scope)
                        .on_click(cx.listener(move |this, _, window, cx| act(this, window, cx))),
                )
                .into_any_element()
        }
    }
    use super::Kagan;
    use super::row::{Group, Row, group, row};
    use crate::design::{Keycap, Ring, keycaps};
    use crate::kagan::chord::chord_for;
    use crate::kagan::controls::{keys_text, search_words};
    use crate::kagan::settings::keyboard::shortcut::{Labels, Recording, Shortcut};
    pub(in crate::kagan) use crate::kagan::settings::state::Recorder;
    use crate::kagan::settings::state::{ActivateItem, ITEM};
    use crate::plugins::{Refused, refused};
    use crate::theme::{SpaceScale as _, SpaceStep, TypeScale as _, space};
    use crate::ui_observe::UiObserveExt as _;
    use crate::ui_registry::Facts;
    use caps::{caps, parse};
    use gpui::prelude::FluentBuilder as _;
    use gpui::{
        AnyElement, App, Context, ElementId, FocusHandle, InteractiveElement as _, IntoElement,
        ParentElement as _, Role, SharedString, StatefulInteractiveElement as _, Styled as _,
        Window, div, px,
    };
    use kg_core::{FIXED_KEYS, KeymapAction, SHORTCUTS, ShortcutGroup};
    use kg_domain::Keymap;
    #[cfg(feature = "desktop")]
    use kg_domain::PluginId;
    use kg_kit::component::menu::ContextMenuExt as _;
    use kg_kit::component::{ActiveTheme as _, h_flex, v_flex};
    #[cfg(feature = "desktop")]
    use kg_plugins::{CommandContribution, KeySource, PluginHost};
    use menu::{RowMenu, menu_button};
    use note::{note_for, note_line};
    const NOT_SET: &str = "Not set";
    impl Recording<'_> {
        fn is_off(&self) -> bool {
            matches!(self, Self::Off)
        }
    }
    const TITLES: [&str; 5] = ["Window", "Thread", "New thread", "Review", "Saved prompts"];
    struct Showing {
        query: String,
        changed_only: bool,
    }
    pub(super) fn groups(
        kagan: &Kagan,
        window: &mut Window,
        cx: &mut Context<Kagan>,
    ) -> Vec<Group> {
        let refused = refused(cx);
        #[cfg(feature = "desktop")]
        let plugin_commands = plugin_commands(cx);
        #[cfg(feature = "desktop")]
        let labels = labels_with(&plugin_commands);
        #[cfg(not(feature = "desktop"))]
        let labels = built_in_labels();
        let keymap = crate::HostClient::global(cx).keymap(cx);
        let showing = Showing {
            query: kagan
                .settings
                .shortcuts
                .read(cx)
                .value()
                .trim()
                .to_lowercase(),
            changed_only: kagan.settings.shortcuts_filter.read(cx).changed,
        };
        let mut out = built_in_groups(kagan, &keymap, &refused, &labels, &showing, window, cx);
        #[cfg(feature = "desktop")]
        out.extend(plugin_groups(
            kagan,
            &refused,
            &labels,
            &plugin_commands,
            &showing,
            window,
            cx,
        ));
        if out.is_empty() {
            let said = if showing.query.is_empty() {
                "No shortcut is changed."
            } else {
                "No shortcut matches."
            };
            out.push(group(
                "shortcuts-none",
                "",
                vec![row("shortcuts-none", "", said, div().into_any_element())],
            ));
        }
        if let Some(notice) = super::keymap_file::notice(cx) {
            out.insert(0, notice);
        }
        out.push(super::keymap_file::group(window, cx));
        out
    }
    fn built_in_groups(
        kagan: &Kagan,
        keymap: &Keymap,
        refused: &[Refused],
        labels: &Labels,
        showing: &Showing,
        window: &mut Window,
        cx: &mut Context<Kagan>,
    ) -> Vec<Group> {
        let warnings = crate::keymap::keymap_warnings(keymap, kg_domain::KeyPlatform::host());
        let mut built_in: [Vec<Shortcut>; 5] = std::array::from_fn(|_| Vec::new());
        for shortcut in SHORTCUTS {
            let section = match shortcut.settings_group {
                ShortcutGroup::Window => 0,
                ShortcutGroup::Thread => 1,
                ShortcutGroup::NewThread => 2,
                ShortcutGroup::Review => 3,
                ShortcutGroup::SavedPrompts => 4,
            };
            let short = shortcut
                .action
                .rsplit("::")
                .next()
                .unwrap_or(shortcut.action);
            let fixed = fixed_note(shortcut.name, keymap);
            built_in[section].push(Shortcut {
                target: KeymapAction::BuiltIn(shortcut),
                id: short.to_owned(),
                title: shortcut.label.to_owned(),
                keys: parse(&chord_for(
                    shortcut.name,
                    keymap,
                    kg_domain::KeyPlatform::host(),
                )),
                changed: changed(shortcut.name, keymap) || fixed.is_some(),
                fixed,
                shadowed: warnings
                    .iter()
                    .filter(|(left, right)| left == shortcut.name || right == shortcut.name)
                    .map(|(left, right)| {
                        if left == shortcut.name {
                            right.clone()
                        } else {
                            left.clone()
                        }
                    })
                    .collect(),
            });
        }
        let mut out: Vec<Group> = Vec::new();
        for (title, shortcuts) in TITLES.into_iter().zip(built_in) {
            let key = format!("shortcuts-{}", title.to_lowercase().replace(' ', "-"));
            let rows = rows_of(kagan, &shortcuts, refused, labels, showing, window, cx);
            if rows.is_empty() {
                continue;
            }
            let anchored = out.is_empty();
            out.push(shortcut_group(group(key, title, rows), anchored));
        }
        out
    }
    #[cfg(feature = "desktop")]
    fn plugin_groups(
        kagan: &Kagan,
        refused: &[Refused],
        labels: &Labels,
        plugin_commands: &[(PluginId, String, Vec<CommandContribution>)],
        showing: &Showing,
        window: &mut Window,
        cx: &mut Context<Kagan>,
    ) -> Vec<Group> {
        let mut out = Vec::new();
        for (plugin, name, commands) in plugin_commands {
            let shortcuts: Vec<Shortcut> = commands
                .iter()
                .map(|command| {
                    let action = command.action();
                    let keys = command
                        .key
                        .as_deref()
                        .filter(|_| !refused.iter().any(|refused| refused.action == action))
                        .map_or_default(parse);
                    Shortcut {
                        target: KeymapAction::Plugin {
                            plugin: plugin.clone(),
                            command: command.id.clone(),
                        },
                        id: format!("plugin-{}-{}", plugin.0, command.id),
                        title: command.title.clone(),
                        keys,
                        changed: command.source == KeySource::Saved,
                        fixed: None,
                        shadowed: Vec::new(),
                    }
                })
                .collect();
            let rows = rows_of(kagan, &shortcuts, refused, labels, showing, window, cx);
            if rows.is_empty() {
                continue;
            }
            out.push(shortcut_group(
                group(format!("shortcuts-plugin-{}", plugin.0), name, rows),
                false,
            ));
        }
        out
    }
    fn rows_of(
        kagan: &Kagan,
        shortcuts: &[Shortcut],
        refused: &[Refused],
        labels: &Labels,
        showing: &Showing,
        window: &mut Window,
        cx: &mut Context<Kagan>,
    ) -> Vec<Row> {
        let changed_only = showing.changed_only;
        shortcuts
            .iter()
            .filter(|shortcut| !changed_only || shortcut.changed)
            .map(|shortcut| shortcut_row(kagan, shortcut, refused, labels, window, cx))
            .filter(|row| row.matches(&showing.query))
            .collect()
    }
    fn shortcut_group(mut group: Group, anchored: bool) -> Group {
        group.headed = true;
        group.anchored = anchored;
        group
    }
    #[cfg(feature = "desktop")]
    pub(in crate::kagan) fn plugin_commands(
        cx: &App,
    ) -> Vec<(PluginId, String, Vec<CommandContribution>)> {
        let Some(host) = PluginHost::try_global(cx) else {
            return Vec::new();
        };
        let host = host.read(cx);
        let mut grouped: std::collections::BTreeMap<PluginId, Vec<CommandContribution>> =
            std::collections::BTreeMap::new();
        for command in host.commands() {
            grouped
                .entry(command.plugin.clone())
                .or_default()
                .push(command);
        }
        host.status()
            .iter()
            .filter(|status| status.enabled)
            .filter_map(|status| {
                let own = grouped.remove(&status.id)?;
                Some((status.id.clone(), status.name.as_str().to_owned(), own))
            })
            .collect()
    }
    fn labels(cx: &App) -> Labels {
        #[cfg(feature = "desktop")]
        {
            labels_with(&plugin_commands(cx))
        }
        #[cfg(not(feature = "desktop"))]
        {
            let _ = cx;
            built_in_labels()
        }
    }
    #[cfg(feature = "desktop")]
    fn labels_with(commands: &[(PluginId, String, Vec<CommandContribution>)]) -> Labels {
        let plugins = commands.iter().flat_map(|(_, name, commands)| {
            commands
                .iter()
                .map(move |command| (command.action(), format!("{} in {name}", command.title)))
        });
        built_in_labels().into_iter().chain(plugins).collect()
    }
    fn built_in_labels() -> Labels {
        SHORTCUTS
            .iter()
            .map(|shortcut| (shortcut.name.to_owned(), shortcut.label.to_owned()))
            .collect()
    }
    fn fixed_note(action: &str, keymap: &Keymap) -> Option<String> {
        let platform = kg_domain::KeyPlatform::host();
        let owner = crate::keymap::fixed_owner(keymap.binding(action)?, platform)?;
        let chord = FIXED_KEYS
            .iter()
            .find(|key| key.name == owner)
            .map_or("", |key| key.chord(platform));
        Some(format!(
            "{} belongs to {owner}, a fixed system key.",
            keys_text(&parse(chord))
        ))
    }
    fn changed(name: &str, keymap: &Keymap) -> bool {
        let platform = kg_domain::KeyPlatform::host();
        keymap.binding(name).is_some()
            && parse(&chord_for(name, keymap, platform))
                != parse(&kg_core::default_chord(name, platform).unwrap_or_default())
    }
    fn shortcut_row(
        kagan: &Kagan,
        shortcut: &Shortcut,
        refused: &[Refused],
        labels: &Labels,
        window: &mut Window,
        cx: &mut Context<Kagan>,
    ) -> Row {
        let action = shortcut.target.to_string();
        let recording = match kagan.settings.keyboard.recording.as_ref() {
            Some((held, _)) if *held == action => match kagan.settings.keyboard.first.as_deref() {
                Some(first) => Recording::Next(first),
                None => Recording::Start,
            },
            _ => Recording::Off,
        };
        let focus = crate::design::tab_stop(window, cx, format!("shortcut-{}-focus", shortcut.id));
        let line = note_for(kagan, shortcut, recording, refused, labels);
        let menu = RowMenu {
            id: shortcut.id.clone(),
            action: action.clone(),
            reset: line.reset,
            remove: line.remove,
            kagan: cx.entity().downgrade(),
        };
        let held = focus.is_focused(window) && window.last_input_was_keyboard();
        let take = line.take.as_ref().map(|(key, _)| key.as_str());
        let control = keys_control(shortcut, recording, take, held, &focus, &menu, cx);
        let mut row = row(&shortcut.id, &shortcut.title, &line.text, control);
        row.line = super::row::Line::Key;
        row.keywords = search_words(&shortcut.keys).into();
        row.title_tip = matches!(shortcut.target, KeymapAction::Plugin { .. })
            .then(|| SharedString::from(shortcut.title.clone()));
        row.trailing = (line.reset || line.remove).then(|| {
            div()
                .id(ElementId::Name(
                    format!("shortcut-{}-menu-slot", shortcut.id).into(),
                ))
                .flex_shrink_0()
                .ui_container()
                .when(!focus.is_focused(window), gpui::Styled::invisible)
                .group_hover("shortcut-row", gpui::Styled::visible)
                .child(menu_button(&menu))
                .into_any_element()
        });
        row.note_content = (!line.text.is_empty()).then(|| {
            note_line(
                &format!("setting-row-{}-note", shortcut.id),
                &action,
                line,
                window,
                cx,
            )
        });
        row
    }
    fn keys_control(
        shortcut: &Shortcut,
        recording: Recording<'_>,
        take: Option<&str>,
        held: bool,
        focus: &FocusHandle,
        menu: &RowMenu,
        cx: &mut Context<Kagan>,
    ) -> AnyElement {
        let id = &shortcut.id;
        let ring = if held || !recording.is_off() || take.is_some() {
            Ring::On
        } else {
            Ring::Off
        };
        let caps = match (recording, take) {
            (Recording::Off, Some(key)) => parse(key)
                .iter()
                .enumerate()
                .map(|(at, stroke)| {
                    Keycap::waiting_for(
                        format!("shortcut-{id}-{at}"),
                        crate::design::Kbd::format(stroke),
                    )
                })
                .collect(),
            (Recording::Off, None) if shortcut.keys.is_empty() => {
                vec![Keycap::unset(format!("shortcut-{id}-0"), NOT_SET)]
            }
            (Recording::Off, None) => caps(id, &shortcut.keys),
            (Recording::Start, _) => vec![Keycap::waiting(format!("shortcut-{id}-0"))],
            (Recording::Next(first), _) => {
                let mut keys = caps(id, &parse(first));
                keys.push(Keycap::waiting(format!("shortcut-{id}-next")));
                keys
            }
        };
        let name = match (recording, take) {
            (Recording::Off, Some(key)) => keys_text(&parse(key)),
            (Recording::Off, None) if shortcut.keys.is_empty() => NOT_SET.to_owned(),
            (Recording::Off, None) => keys_text(&shortcut.keys),
            (Recording::Start, _) => "Press a key".to_owned(),
            (Recording::Next(_), _) => "Press the next key".to_owned(),
        };
        let opened = menu.clone();
        let clicked = shortcut.target.to_string();
        let start = shortcut.target.to_string();
        div()
            .id(ElementId::Name(format!("shortcut-{id}").into()))
            .track_focus(focus)
            .key_context(ITEM)
            .cursor_pointer()
            .role(Role::Button)
            .aria_label(name.clone())
            .ui_observe_as(Facts {
                focus: Some(focus.clone()),
                ..Facts::button(name)
            })
            .on_action(cx.listener(move |this, _: &ActivateItem, window, cx| {
                this.begin_shortcut(start.clone(), window, cx);
            }))
            .on_click(cx.listener(move |this, _, window, cx| {
                this.begin_shortcut(clicked.clone(), window, cx);
            }))
            .context_menu(move |menu, _, _| opened.build(menu))
            .child(keycaps(caps, ring, cx))
            .into_any_element()
    }
    pub(super) fn tools(kagan: &Kagan, window: &mut Window, cx: &mut Context<Kagan>) -> AnyElement {
        let changed = kagan.settings.shortcuts_filter.read(cx).changed;
        let all = kagan.settings.shortcuts_filter.clone();
        let only_changed = kagan.settings.shortcuts_filter.clone();
        let control = crate::design::Segmented::new("shortcuts-filter", "Show")
            .height(crate::theme::fixed::FORM_CONTROL_HEIGHT)
            .segment(crate::design::Segment::new(
                "shortcuts-filter-all",
                "All",
                !changed,
                move |_: &gpui::ClickEvent, _: &mut Window, cx: &mut App| {
                    all.update(cx, |filter, cx| {
                        filter.changed = false;
                        cx.notify();
                    });
                },
            ))
            .segment(crate::design::Segment::new(
                "shortcuts-filter-changed",
                "Changed",
                changed,
                move |_: &gpui::ClickEvent, _: &mut Window, cx: &mut App| {
                    only_changed.update(cx, |filter, cx| {
                        filter.changed = true;
                        cx.notify();
                    });
                },
            ))
            .render(window, cx);
        let hint = "Click a shortcut to rebind it.";
        v_flex()
            .w_full()
            .gap_sm(cx)
            .child(
                div()
                    .id("shortcuts-hint")
                    .ui_observe_as(Facts::label(hint, hint))
                    .type_caption(cx)
                    .text_color(cx.theme().muted_foreground)
                    .child(hint),
            )
            .child(
                h_flex()
                    .w_full()
                    .items_center()
                    .gap(px(space(SpaceStep::Sm, cx)))
                    .child(div().flex_1().min_w_0().child(crate::design::search_field(
                        "shortcuts-search",
                        "Search shortcuts",
                        &kagan.settings.shortcuts,
                        window,
                        cx,
                    )))
                    .child(control),
            )
            .into_any_element()
    }
}
mod keymap_file {
    use super::Kagan;
    use super::row::{Group, Row, group as row_group, row};
    use crate::kagan::controls::{choice_button_above, choice_item, control, picked_path};
    use crate::kagan::settings::keyboard::shortcut::button;
    use crate::kagan::toast::state::Toast;
    use crate::ui_registry::Facts;
    use gpui::{
        App, Context, ElementId, Entity, IntoElement, ParentElement as _, PathPromptOptions, Role,
        Styled as _, Window, div, px,
    };
    use kg_domain::{KeyContext, KeymapOp, Op};
    use kg_kit::component::ActiveTheme as _;
    fn context_picker(
        contexts: &Entity<ContextSelect>,
        window: &mut Window,
        cx: &mut Context<Kagan>,
    ) -> gpui::AnyElement {
        let focus = crate::design::tab_stop(window, cx, "keymap-reset-context-focus");
        let selected = contexts.read(cx).selected;
        let shown = selected.map_or_else(
            || "Choose a context".to_owned(),
            |context| context.title().to_owned(),
        );
        let pick = contexts.clone();
        control(
            "keymap-reset-context-select",
            Facts {
                role: Role::ComboBox,
                focus: Some(focus.clone()),
                value: Some(shown.clone().into()),
                ..Facts::button("Context to reset")
            },
            choice_button_above(
                "keymap-reset-context-select",
                shown,
                &focus,
                crate::design::Height::Control,
                move |menu, _, _| {
                    KeyContext::EDITABLE.into_iter().fold(
                        menu.scrollable(true)
                            .max_w(px(crate::design::geometry::forms::KEYMAP_MENU_WIDTH)),
                        |menu, context| {
                            let title = context.title();
                            let picked = pick.clone();
                            menu.item(
                                choice_item(
                                    format!("keymap-context-{title}"),
                                    title.to_owned(),
                                    selected == Some(context),
                                )
                                .on_click(move |_, _, cx| {
                                    picked.update(cx, |state, cx| {
                                        state.selected = Some(context);
                                        cx.notify();
                                    });
                                }),
                            )
                        },
                    )
                },
            ),
        )
        .into_any_element()
    }
    pub(super) fn group(window: &mut Window, cx: &mut Context<Kagan>) -> Group {
        let export = button(
            "keymap-export",
            "export",
            "Export…",
            window,
            cx,
            move |_, _, cx| Kagan::export_keymap(cx),
        );
        let import = button(
            "keymap-import",
            "import",
            "Import…",
            window,
            cx,
            move |_, _, cx| Kagan::import_keymap(cx),
        );
        let reset = button(
            "keymap-reset",
            "reset",
            "Reset all",
            window,
            cx,
            move |_, _, cx| Kagan::reset_keymap(cx),
        );
        let contexts = context_state(window, cx);
        let chosen = contexts.clone();
        let picker = context_picker(&contexts, window, cx);
        let reset_context = button(
            "keymap-reset-context",
            "reset",
            "Reset",
            window,
            cx,
            move |this, _, cx| Kagan::reset_keymap_context(this, &chosen, cx),
        );
        let control = div()
            .flex()
            .items_center()
            .gap(px(crate::design::space(crate::design::SpaceStep::Sm, cx)))
            .child(picker)
            .child(reset_context)
            .into_any_element();
        let rows = vec![
            row(
                "keymap-export",
                "Export keymap…",
                "Write this machine's keys to keymap.json in a folder you pick.",
                export,
            ),
            row(
                "keymap-import",
                "Import keymap…",
                "Replace every saved key from a keymap.json file.",
                import,
            ),
            row(
                "keymap-reset",
                "Reset all keys",
                "Drop every saved built-in key and use the defaults. A plugin command's key is changed or removed on its own row.",
                reset,
            ),
            row(
                "keymap-reset-context",
                "Reset this context",
                "Choose a context, then drop its saved keys and use the defaults.",
                control,
            ),
        ];
        row_group("keymap-file", "Keymap file", rows)
    }
    pub(super) fn notice(cx: &App) -> Option<Group> {
        let error = crate::HostClient::global(cx).keymap_error(cx)?;
        Some(row_group(
            "keymap-error",
            "Keymap",
            vec![unreadable(&error, cx)],
        ))
    }
    fn unreadable(error: &str, cx: &App) -> Row {
        let note = format!(
            "{error} The defaults or the last keys kagan read are in use. Fix or delete the file."
        );
        let mut row = row(
            "keymap-unreadable",
            "Keymap file could not be read",
            &note,
            div().into_any_element(),
        );
        row.note_content = Some(
            div()
                .text_color(cx.theme().danger)
                .child(note)
                .into_any_element(),
        );
        row
    }
    #[derive(Default)]
    pub(in crate::kagan) struct ContextSelect {
        selected: Option<KeyContext>,
    }
    fn context_state(window: &mut Window, cx: &mut Context<Kagan>) -> Entity<ContextSelect> {
        window.use_keyed_state(
            ElementId::Name("keymap-reset-context-state".into()),
            cx,
            |_, _| ContextSelect::default(),
        )
    }
    impl Kagan {
        fn keymap_toast(
            op: KeymapOp,
            say: impl FnOnce(Result<kg_domain::OpResult, kg_domain::OpError>) -> String + 'static,
            cx: &mut Context<Kagan>,
        ) {
            let op = Op::Keymap(op);
            let task = crate::kagan::dispatch::send(op, cx);
            cx.spawn(async move |this, cx| {
                let message = say(task.await);
                _ = this.update(cx, |this, cx| {
                    this.show_toast(Toast::said(message), cx);
                });
            })
            .detach();
        }
        fn export_keymap(cx: &mut Context<Kagan>) {
            let picked = cx.prompt_for_paths(PathPromptOptions {
                files: false,
                directories: true,
                multiple: false,
                prompt: Some("Export keymap".into()),
            });
            cx.spawn(async move |this, cx| {
                if let Some(folder) = picked_path(picked).await {
                    _ = this.update(cx, |_, cx| Kagan::export_to(&folder, cx));
                }
            })
            .detach();
        }
        fn export_to(folder: &std::path::Path, cx: &mut Context<Kagan>) {
            let path = folder.join("keymap.json");
            Self::keymap_toast(
                KeymapOp::Export {
                    path: Some(path.clone()),
                },
                move |result| match result {
                    Ok(_) => format!("Keys exported to {}.", path.display()),
                    Err(error) => error.to_string(),
                },
                cx,
            );
        }
        fn import_keymap(cx: &mut Context<Kagan>) {
            let picked = cx.prompt_for_paths(PathPromptOptions {
                files: true,
                directories: false,
                multiple: false,
                prompt: Some("Import keymap".into()),
            });
            cx.spawn(async move |this, cx| {
                if let Some(file) = picked_path(picked).await {
                    _ = this.update(cx, |_, cx| Kagan::import_from(&file, cx));
                }
            })
            .detach();
        }
        fn import_from(file: &std::path::Path, cx: &mut Context<Kagan>) {
            Self::keymap_toast(
                KeymapOp::Import {
                    file: Some(file.to_owned()),
                    force: false,
                },
                |result| match result {
                    Ok(kg_domain::OpResult::Warnings(lines)) if lines.is_empty() => {
                        "No shortcut changed.".to_owned()
                    }
                    Ok(kg_domain::OpResult::Warnings(lines)) => {
                        format!("Imported {} shortcut changes.", lines.len())
                    }
                    Ok(_) => "Keymap imported.".to_owned(),
                    Err(error) => error.to_string(),
                },
                cx,
            );
        }
        fn reset_keymap(cx: &mut Context<Kagan>) {
            Self::keymap_toast(
                KeymapOp::Reset { context: None },
                |result| match result {
                    Ok(_) => "Every built-in shortcut uses its default key.".to_owned(),
                    Err(error) => error.to_string(),
                },
                cx,
            );
        }
        fn reset_keymap_context(
            &mut self,
            contexts: &Entity<ContextSelect>,
            cx: &mut Context<Kagan>,
        ) {
            let context = contexts.read(cx).selected;
            let Some(context) = context else {
                self.show_toast(Toast::said("Choose a context first.".to_owned()), cx);
                return;
            };
            Self::keymap_toast(
                KeymapOp::Reset {
                    context: Some(context),
                },
                move |result| match result {
                    Ok(_) => format!("{} keys use their defaults.", context.title()),
                    Err(error) => error.to_string(),
                },
                cx,
            );
        }
    }
}
mod layout {
    use super::row::{Row, row};
    use crate::design;
    use crate::kagan::controls::{choice_item, choice_trigger};
    use crate::kagan::layout::preset::LayoutPreset;
    use crate::kagan::layout::presets::{self, PresetEntry};
    use crate::theme::SpaceScale as _;
    use gpui::{App, IntoElement as _, ParentElement as _, Styled as _, Window};
    use kg_kit::component::h_flex;
    use kg_kit::component::menu::{PopupMenu, PopupMenuItem};
    fn apply_built_in(action: &crate::kagan::PersonAction, cx: &mut App) {
        presets::apply(&LayoutPreset::default(), action, cx);
        presets::select(None, cx);
    }
    fn preset_menu(
        menu: PopupMenu,
        presets: Vec<PresetEntry>,
        selected: Option<&str>,
    ) -> PopupMenu {
        let menu = menu.scrollable(true).item(
            choice_item(
                "layout-preset-builtin".into(),
                "Built-in".into(),
                selected.is_none(),
            )
            .on_click(|_, _, cx| {
                crate::kagan::person::with_person_action(|action| {
                    apply_built_in(action, cx);
                });
            }),
        );
        if presets.is_empty() {
            return menu.item(PopupMenuItem::label("No layout presets"));
        }
        presets.into_iter().fold(menu.separator(), |menu, entry| {
            let picked = selected == Some(entry.id.as_str());
            let title = entry.title();
            let item = choice_item(format!("layout-preset-{}", entry.id), title, picked);
            let PresetEntry { id, preset } = entry;
            menu.item(item.on_click(move |_, _, cx| {
                crate::kagan::person::with_person_action(|action| {
                    presets::apply(&preset, action, cx);
                    presets::select(Some(id.clone()), cx);
                });
            }))
        })
    }
    pub(super) fn preset_row(window: &mut Window, cx: &mut App) -> Row {
        let catalog = presets::catalog(cx);
        let shown = catalog
            .selected
            .as_deref()
            .and_then(|id| catalog.presets.iter().find(|entry| entry.id == id))
            .map_or_else(|| "Built-in".to_owned(), PresetEntry::title);
        let note = if catalog.skipped.is_empty() {
            "A JSON file in the layouts folder sets widths, visibility, density and slots. Built-in returns to kagan’s defaults."
            .to_owned()
        } else {
            format!(
                "Skipped unreadable layout presets: {}.",
                catalog.skipped.join(", ")
            )
        };
        let focus = crate::design::tab_stop(window, cx, "layout-preset-focus");
        let presets_for_menu = catalog.presets;
        let selected = catalog.selected;
        let built_in = selected.is_none();
        let trigger = choice_trigger(&focus, "layout-preset", shown, move |menu, _, _| {
            preset_menu(menu, presets_for_menu.clone(), selected.as_deref())
        });
        let reset_focus = crate::design::tab_stop(window, cx, "layout-reset-focus");
        let mut reset = design::Button::secondary("layout-reset", "Reset to built-in")
            .focus(&reset_focus)
            .on_click(move |_, _, cx| {
                crate::kagan::person::with_person_action(|action| {
                    apply_built_in(action, cx);
                });
            });
        if built_in {
            reset = reset.disabled("Already using the built-in layout.");
        }
        let folder_focus = crate::design::tab_stop(window, cx, "layout-folder-focus");
        let folder = design::Button::secondary("layout-folder", "Open layouts folder")
            .focus(&folder_focus)
            .on_click(|_, _, cx| {
                let Some(data_dir) = crate::HostClient::global(cx).data_dir(cx) else {
                    kg_core::log::error(format_args!("a remote host has no local layouts folder"));
                    return;
                };
                let dir = data_dir.join("layouts");
                if let Err(error) = kg_core::local::create_dir_all(&dir) {
                    kg_core::log::error(format_args!("could not make the layouts folder: {error}"));
                    return;
                }
                match url::Url::from_file_path(&dir) {
                    Ok(url) => cx.open_url(url.as_str()),
                    Err(()) => kg_core::log::error(format_args!(
                        "the layouts folder path is not absolute: {}",
                        dir.display()
                    )),
                }
            });
        let control = h_flex()
            .gap_sm(cx)
            .items_center()
            .child(trigger)
            .child(reset)
            .child(folder)
            .into_any_element();
        let mut item = row("layout-preset", "Layout preset", &note, control);
        item.keywords = "layout preset widths density sidebar drawer slots".into();
        item
    }
}
mod nav {
    pub(super) mod state {
        use kg_domain::PluginId;
        #[derive(Clone, PartialEq, Eq, Default)]
        pub(in crate::kagan::settings) enum Category {
            #[default]
            General,
            Appearance,
            Keyboard,
            Installed,
            Updates,
            Plugin(PluginId),
        }
    }
    use super::row::Group;
    use super::{Kagan, pages};
    use crate::kagan::controls::note;
    use crate::kagan::settings::nav::state::Category;
    use crate::kagan::settings::state::{CONTEXT_SECTIONS, OpenSection};
    use crate::theme::{SpaceStep, ThemeState, TypeScale as _, space};
    use crate::ui_observe::UiObserveExt as _;
    use crate::ui_registry::Facts;
    use gpui::Focusable as _;
    use gpui::prelude::FluentBuilder as _;
    use gpui::{
        AnyElement, App, Context, ElementId, InteractiveElement as _, IntoElement, KeyDownEvent,
        ParentElement as _, Pixels, Role, SharedString, StatefulInteractiveElement as _,
        Styled as _, Window, div, point, px,
    };
    use kg_kit::component::scroll::ScrollableElement as _;
    use kg_kit::component::{ActiveTheme as _, Icon, StyledExt as _, h_flex, v_flex};
    use kg_kit::icons::IconName;
    impl Category {
        pub(super) fn key(&self) -> String {
            match self {
                Self::General => "general".into(),
                Self::Appearance => "appearance".into(),
                Self::Keyboard => "keyboard".into(),
                Self::Installed => "installed".into(),
                Self::Updates => "updates".into(),
                Self::Plugin(id) => format!("plugin-{}", id.0),
            }
        }
    }
    #[derive(Clone)]
    pub(super) struct Listed {
        section: Category,
        label: SharedString,
        icon: IconName,
    }
    #[derive(Clone)]
    pub(super) enum Entry {
        Category(Listed),
        Result {
            section: Category,
            group: SharedString,
            row: SharedString,
            at: usize,
            title: SharedString,
            section_label: SharedString,
        },
    }
    const FIXED: [(Category, &str, IconName); 5] = [
        (Category::General, "General", IconName::Settings),
        (Category::Appearance, "Appearance", IconName::Palette),
        (Category::Keyboard, "Keyboard", IconName::Keyboard),
        (Category::Installed, "Plugins", IconName::ListTree),
        (Category::Updates, "Updates", IconName::RotateCw),
    ];
    fn listed(cx: &App) -> Vec<Listed> {
        FIXED
            .into_iter()
            .map(|(section, label, icon)| Listed {
                section,
                label: label.into(),
                icon,
            })
            .chain(
                pages::plugin_entries(cx)
                    .into_iter()
                    .map(|(id, name)| Listed {
                        section: Category::Plugin(id),
                        label: name.into(),
                        icon: IconName::Puzzle,
                    }),
            )
            .collect()
    }
    pub(super) fn entries(kagan: &Kagan, groups: &[Group], cx: &App) -> Vec<Entry> {
        let query = kagan.settings.query.read(cx).value().trim().to_lowercase();
        let listed = listed(cx);
        if query.is_empty() {
            return listed.into_iter().map(Entry::Category).collect();
        }
        let mut out: Vec<(u8, Entry)> = Vec::new();
        for group in groups {
            let at = groups
                .iter()
                .filter(|item| item.section == group.section)
                .position(|item| item.key == group.key)
                .unwrap_or(0);
            for row in &group.rows {
                let title = if row.title.is_empty() {
                    row.note.clone()
                } else {
                    row.title.clone()
                };
                if !row.matches(&query) || title.is_empty() {
                    continue;
                }
                let target = page_of(&row.id, groups).unwrap_or_else(|| Target {
                    section: group.section.clone(),
                    group: group.key.clone(),
                    row: row.id.clone(),
                    at,
                });
                let section_label = listed
                    .iter()
                    .find(|item| item.section == target.section)
                    .map_or_default(|item| item.label.clone());
                let rank = u8::from(!title.to_lowercase().contains(&query));
                out.push((
                    rank,
                    Entry::Result {
                        section: target.section,
                        group: target.group,
                        row: target.row,
                        at: target.at,
                        title,
                        section_label,
                    },
                ));
            }
        }
        for item in &listed {
            let named = item.label.to_lowercase().contains(&query);
            let plugin =
                matches!(item.section, Category::Plugin(_)) && "plugins".starts_with(&query);
            if named || plugin {
                out.push((1, Entry::Category(item.clone())));
            }
        }
        out.sort_by_key(|(rank, _)| *rank);
        out.into_iter().map(|(_, entry)| entry).collect()
    }
    struct Target {
        section: Category,
        group: SharedString,
        row: SharedString,
        at: usize,
    }
    fn page_of(row: &str, groups: &[Group]) -> Option<Target> {
        let (section, group, marked) = match row {
            "setting-row-NewTheme" | "setting-row-OpenThemes" => {
                (Category::Appearance, "appearance", "setting-row-theme")
            }
            "setting-row-CheckForUpdates" => {
                (Category::Updates, "this-copy", "setting-row-update-version")
            }
            _ => return None,
        };
        let at = groups
            .iter()
            .filter(|item| item.section == section)
            .position(|item| item.key == group)?;
        Some(Target {
            section,
            group: SharedString::from(group),
            row: SharedString::from(marked),
            at,
        })
    }
    pub(super) fn shown(section: &Category, cx: &App) -> Category {
        if listed(cx).iter().any(|item| item.section == *section) {
            section.clone()
        } else {
            Category::default()
        }
    }
    pub(super) fn preview(kagan: &Kagan, entries: &[Entry], cx: &App) -> Category {
        if kagan.settings.query.read(cx).value().trim().is_empty() {
            return shown(&kagan.settings.section, cx);
        }
        let index = kagan.settings.cursor.min(entries.len().saturating_sub(1));
        match entries.get(index) {
            Some(Entry::Category(item)) => shown(&item.section, cx),
            Some(Entry::Result { section, .. }) => shown(section, cx),
            None => shown(&kagan.settings.section, cx),
        }
    }
    pub(super) fn label_of(section: &Category, cx: &App) -> SharedString {
        listed(cx)
            .into_iter()
            .find(|item| item.section == *section)
            .map_or_default(|item| item.label)
    }
    pub(super) fn section_position(section: &Category, cx: &App) -> usize {
        listed(cx)
            .iter()
            .position(|item| item.section == *section)
            .unwrap_or(0)
    }
    impl Kagan {
        pub(super) fn forget_searches(&mut self, window: &mut Window, cx: &mut Context<Self>) {
            self.settings
                .query
                .update(cx, |query, cx| query.set_value("", window, cx));
            self.settings
                .shortcuts
                .update(cx, |query, cx| query.set_value("", window, cx));
            self.settings.shortcuts_filter.update(cx, |filter, cx| {
                filter.changed = false;
                cx.notify();
            });
        }
        pub(super) fn select_section(
            &mut self,
            section: Category,
            window: &mut Window,
            cx: &mut Context<Self>,
        ) {
            self.settings.cursor = section_position(&section, cx);
            self.settings.section = section;
            self.settings.marked = None;
            self.stop_recording();
            ThemeState::global(cx).update(cx, ThemeState::end_preview);
            self.forget_searches(window, cx);
            self.settings.scroll.set_offset(point(px(0.), px(0.)));
            cx.notify();
        }
        pub(super) fn settings_activate(
            &mut self,
            entry: Entry,
            window: &mut Window,
            cx: &mut Context<Self>,
        ) {
            match entry {
                Entry::Category(listed) => self.select_section(listed.section, window, cx),
                Entry::Result {
                    section, at, row, ..
                } => {
                    let questions =
                        usize::from(!crate::HostClient::global(cx).approvals(cx).is_empty());
                    let tools = usize::from(section == Category::Keyboard);
                    self.select_section(section, window, cx);
                    self.settings.marked = Some(row.clone());
                    let at = at + questions + 1 + tools;
                    let kagan = cx.entity();
                    window.defer(cx, move |window, cx| {
                        kagan.update(cx, |this, cx| this.reveal_row(&row, at, window, cx));
                    });
                }
            }
        }
        fn reveal_row(
            &mut self,
            row: &SharedString,
            at: usize,
            _window: &Window,
            cx: &mut Context<Self>,
        ) {
            let scroll = &self.settings.scroll;
            let view = scroll.bounds();
            let row_bottom = self.frame.bounds(row).map(|row| row.bottom());
            let group_top = scroll.bounds_for_item(at).map(|group| group.top());
            if let (Some(group_top), Some(row_bottom)) = (group_top, row_bottom) {
                let room = px(space(SpaceStep::Sm, cx));
                let over = (row_bottom - group_top - view.size.height + room).max(px(0.));
                self.scroll_to(view.top() - group_top - over, cx);
            }
            let marked = row.clone();
            cx.spawn(async move |this, cx| {
                cx.background_executor().timer(MARK).await;
                _ = this.update(cx, |this, cx| {
                    if this.settings.marked.as_ref() == Some(&marked) {
                        this.settings.marked = None;
                        cx.notify();
                    }
                });
            })
            .detach();
        }
        fn scroll_to(&self, y: Pixels, cx: &mut Context<Self>) {
            let scroll = &self.settings.scroll;
            scroll.set_offset(point(
                scroll.offset().x,
                y.clamp(-scroll.max_offset().y, px(0.)),
            ));
            cx.notify();
        }
        pub(super) fn reveal_focus(&self, window: &Window, cx: &mut Context<Self>) {
            let Some(focus) = window.focused(cx) else {
                return;
            };
            let Some(control) = self
                .frame
                .focused_row_bounds(&focus, "setting-row-")
                .or_else(|| self.frame.focused_bounds(&focus))
            else {
                return;
            };
            let scroll = &self.settings.scroll;
            let view = scroll.bounds();
            if control.left() < view.left() || control.right() > view.right() {
                return;
            }
            if let Some(y) = crate::kagan::focus_ring::reveal_y(scroll, control, SpaceStep::Sm, cx)
            {
                self.scroll_to(y, cx);
            }
        }
    }
    const MARK: std::time::Duration = std::time::Duration::from_secs(2);
    fn list_rows(
        kagan: &Kagan,
        entries: &[Entry],
        ring: bool,
        cursor: usize,
        cx: &mut Context<Kagan>,
    ) -> Vec<AnyElement> {
        let chosen = shown(&kagan.settings.section, cx);
        let first_plugin = entries.iter().position(
        |entry| matches!(entry, Entry::Category(item) if matches!(item.section, Category::Plugin(_))),
    );
        let searching = !kagan.settings.query.read(cx).value().trim().is_empty();
        let mut rows: Vec<AnyElement> = Vec::new();
        if searching && entries.is_empty() {
            rows.push(note(
                "settings-search-none",
                "No settings match.",
                cx.theme().muted_foreground,
                cx,
            ));
        }
        for (index, entry) in entries.iter().enumerate() {
            if first_plugin == Some(index) {
                rows.push(
                    div()
                        .px(px(space(SpaceStep::Sm, cx)))
                        .pt(px(space(SpaceStep::Md, cx)))
                        .type_caption(cx)
                        .font_semibold()
                        .text_color(cx.theme().muted_foreground)
                        .child("Plugins")
                        .into_any_element(),
                );
            }
            let selected = matches!(entry, Entry::Category(item) if item.section == chosen);
            rows.push(row(index, entry, selected, ring && index == cursor, cx));
        }
        rows
    }
    pub(super) fn sidebar(
        kagan: &Kagan,
        entries: &[Entry],
        window: &mut Window,
        cx: &mut Context<Kagan>,
    ) -> AnyElement {
        let focus = kagan.settings.list.clone();
        let typing = kagan
            .settings
            .query
            .read(cx)
            .focus_handle(cx)
            .is_focused(window)
            && !kagan.settings.query.read(cx).value().trim().is_empty();
        let ring = (focus.is_focused(window) || typing) && window.last_input_was_keyboard();
        let len = entries.len();
        let cursor = kagan.settings.cursor.min(len.saturating_sub(1));
        let open = entries.get(cursor).cloned();
        let rows = list_rows(kagan, entries, ring, cursor, cx);
        let line = cx.theme().border;
        let list = v_flex()
            .id("settings-sections")
            .track_focus(&focus)
            .ui_observe_as(Facts {
                role: Role::List,
                focus: Some(focus.clone()),
                ..Facts::button("Settings sections")
            })
            .flex_1()
            .min_h_0()
            .w_full()
            .child(
                v_flex()
                    .id("settings-section-rows")
                    .size_full()
                    .gap(px(crate::design::fixed::GAP_TIGHT))
                    .overflow_y_scrollbar()
                    .children(rows),
            );
        div()
            .w(px(crate::design::geometry::forms::SETTINGS_SIDEBAR_WIDTH))
            .flex_shrink_0()
            .h_full()
            .pl(px(space(SpaceStep::Xl, cx)))
            .pr(px(space(SpaceStep::Sm, cx)))
            .pt(px(space(SpaceStep::Xl, cx)))
            .pb(px(space(SpaceStep::Sm, cx)))
            .border_r_1()
            .border_color(line)
            .child(
                v_flex()
                    .size_full()
                    .gap(px(space(SpaceStep::Sm, cx)))
                    .key_context(CONTEXT_SECTIONS)
                    .capture_key_down(cx.listener(move |this, event: &KeyDownEvent, _, cx| {
                        let bottom = len.saturating_sub(1);
                        let target = match event.keystroke.key.as_str() {
                            "down" => (cursor + 1).min(bottom),
                            "up" => cursor.saturating_sub(1),
                            _ => return,
                        };
                        if event.keystroke.modifiers.modified() {
                            return;
                        }
                        this.settings.cursor = target;
                        cx.stop_propagation();
                        cx.notify();
                    }))
                    .on_action(cx.listener(move |this, _: &OpenSection, window, cx| {
                        if let Some(entry) = open.clone() {
                            this.settings_activate(entry, window, cx);
                        }
                    }))
                    .child(crate::design::search_field(
                        "settings-search",
                        "Search settings",
                        &kagan.settings.query,
                        window,
                        cx,
                    ))
                    .child(list),
            )
            .into_any_element()
    }
    fn row(
        index: usize,
        entry: &Entry,
        selected: bool,
        focused_here: bool,
        cx: &mut Context<Kagan>,
    ) -> AnyElement {
        let (ring, radius) = (cx.theme().ring, cx.theme().radius);
        let (hover, muted) = (cx.theme().muted, cx.theme().muted_foreground);
        let (id, label, content) = match entry {
            Entry::Category(item) => (
                format!("settings-section-{}", item.section.key()),
                item.label.clone(),
                h_flex()
                    .w_full()
                    .gap(px(space(SpaceStep::Sm, cx)))
                    .px(px(space(SpaceStep::Sm, cx)))
                    .py(px(space(SpaceStep::Xs, cx)))
                    .items_center()
                    .child(Icon::new(item.icon))
                    .child(
                        div()
                            .min_w_0()
                            .flex_1()
                            .truncate()
                            .type_body(cx)
                            .child(item.label.clone()),
                    )
                    .into_any_element(),
            ),
            Entry::Result {
                group,
                title,
                section_label,
                ..
            } => (
                format!("settings-result-{group}-{index}"),
                title.clone(),
                v_flex()
                    .min_w_0()
                    .px(px(space(SpaceStep::Sm, cx)))
                    .py(px(space(SpaceStep::Xs, cx)))
                    .child(div().truncate().type_body(cx).child(title.clone()))
                    .child(
                        div()
                            .truncate()
                            .type_caption(cx)
                            .text_color(muted)
                            .child(section_label.clone()),
                    )
                    .into_any_element(),
            ),
        };
        let activate = entry.clone();
        div()
            .id(ElementId::Name(id.into()))
            .ui_observe_as(Facts {
                selected: Some(selected),
                ..Facts::button(label.clone())
            })
            .role(Role::Button)
            .aria_label(label)
            .w_full()
            .rounded(radius)
            .cursor_pointer()
            .when(selected, |row| {
                row.bg(cx.theme().secondary)
                    .text_color(cx.theme().foreground)
            })
            .when(!selected, |row| row.hover(|row| row.bg(hover)))
            .border_1()
            .border_color(if focused_here {
                ring
            } else {
                cx.theme().transparent
            })
            .on_click(cx.listener(move |this, _, window, cx| {
                this.settings_activate(activate.clone(), window, cx);
            }))
            .child(content)
            .into_any_element()
    }
}
mod open {
    #[cfg(feature = "desktop")]
    use super::plugins;
    use crate::kagan::Kagan;
    use crate::kagan::actions::OpenSettings as OpenSettingsAction;
    use crate::kagan::settings::nav::state::Category;
    use crate::kagan::settings::state::{
        CloseSettings, EscapeSettings, NextControl, PreviousControl,
    };
    use crate::theme::ThemeState;
    use gpui::Focusable as _;
    use gpui::{Context, Window};
    pub(in crate::kagan) fn next_control(
        this: &mut Kagan,
        _: &NextControl,
        window: &mut Window,
        cx: &mut Context<Kagan>,
    ) {
        this.step_settings(true, window, cx);
    }
    pub(in crate::kagan) fn previous_control(
        this: &mut Kagan,
        _: &PreviousControl,
        window: &mut Window,
        cx: &mut Context<Kagan>,
    ) {
        this.step_settings(false, window, cx);
    }
    impl Kagan {
        pub(in crate::kagan) fn toggle_settings(
            &mut self,
            _: &OpenSettingsAction,
            window: &mut Window,
            cx: &mut Context<Self>,
        ) {
            if self.in_settings() {
                self.leave_settings(window, cx);
            } else {
                self.open_settings(window, cx);
            }
        }
        pub(crate) fn open_settings(&mut self, window: &mut Window, cx: &mut Context<Self>) {
            crate::kagan::layout::presets::refresh(cx);
            if !self.in_settings() {
                self.screen.remember_center(window, cx);
                self.return_row = self
                    .sidebar
                    .read(cx)
                    .row_for_focus(window.focused(cx).as_ref());
                self.settings.covered = self.screen.lay_aside().filter(|center| {
                    !matches!(center, crate::kagan::screen::state::Center::Review(_))
                });
            }
            self.open_center(crate::kagan::screen::state::Center::Settings, window, cx);
            self.dismiss_thread_menus(cx);
            self.settings.marked = None;
            self.forget_searches(window, cx);
            window.focus(&self.settings.list, cx);
            self.sync_panels_keeping_widths(window, cx);
            #[cfg(feature = "desktop")]
            plugins::sync(&mut self.settings.drafts, window, cx);
            let rules = self.settings.rules.clone();
            rules.update(cx, |editor, cx| editor.refresh(window, cx));
            let variables = self.settings.variables.clone();
            variables.update(cx, crate::kagan::variables::Variables::reload);
            self.load_kg_on_path(cx);
        }
        pub(in crate::kagan) fn manage_plugins(
            &mut self,
            window: &mut Window,
            cx: &mut Context<Self>,
        ) {
            self.open_settings(window, cx);
            self.select_section(Category::Installed, window, cx);
        }
        pub(in crate::kagan) fn step_settings(
            &mut self,
            next: bool,
            window: &mut Window,
            cx: &mut Context<Self>,
        ) {
            let page = self.settings.page.clone();
            for _ in 0..64 {
                if next {
                    window.focus_next(cx);
                } else {
                    window.focus_prev(cx);
                }
                if page.contains_focused(window, cx) {
                    cx.notify();
                    self.reveal_focus(window, cx);
                    return;
                }
            }
            window.focus(&self.settings.list, cx);
        }
        pub(in crate::kagan) fn close_settings(
            &mut self,
            _: &CloseSettings,
            window: &mut Window,
            cx: &mut Context<Self>,
        ) {
            self.leave_settings(window, cx);
        }
        pub(in crate::kagan) fn escape_settings(
            &mut self,
            _: &EscapeSettings,
            window: &mut Window,
            cx: &mut Context<Self>,
        ) {
            if !self.settings.query.read(cx).value().is_empty() {
                let focus = self.settings.query.read(cx).focus_handle(cx);
                self.settings
                    .query
                    .update(cx, |query, cx| query.set_value("", window, cx));
                window.focus(&focus, cx);
                cx.notify();
                return;
            }
            self.leave_settings(window, cx);
        }
        pub(in crate::kagan) fn leave_settings(
            &mut self,
            window: &mut Window,
            cx: &mut Context<Self>,
        ) {
            if !self.in_settings() {
                return;
            }
            ThemeState::global(cx).update(cx, ThemeState::end_preview);
            self.stop_recording();
            if let Some(center) = self.settings.covered.take() {
                self.open_center(center, window, cx);
            } else {
                let work = self.screen.shown().clone();
                self.open_center(crate::kagan::screen::state::Center::Work(work), window, cx);
            }
            self.announce_questions(window, cx);
            match self.return_row.take() {
                Some(row) => self.focus_row_on_paint = Some(row),
                None => self.return_focus(crate::kagan::screen::FocusReturn::Center, window, cx),
            }
            cx.notify();
        }
    }
}
mod render {
    use super::row;
    use crate::theme::TypeScale as _;
    use crate::theme::{SpaceStep, space};
    use crate::ui_observe::UiObserveExt as _;
    use crate::ui_registry::Facts;
    use gpui::prelude::FluentBuilder as _;
    use gpui::{
        AnyElement, App, ElementId, Hsla, InteractiveElement as _, IntoElement, ParentElement as _,
        StatefulInteractiveElement as _, Styled as _, div, px,
    };
    use kg_kit::component::StyledExt as _;
    use kg_kit::component::tooltip::Tooltip;
    use kg_kit::component::{ActiveTheme as _, h_flex, v_flex};
    pub(super) fn group_block(group: row::Group, cx: &App) -> AnyElement {
        let radius = cx.theme().radius;
        let line = cx.theme().border;
        let card = cx.theme().group_box;
        let muted = cx.theme().muted_foreground;
        let rows = group.rows.len();
        let anchored = group.anchored;
        let title = group.title.clone();
        let block = v_flex()
            .flex_shrink_0()
            .id(ElementId::Name(
                format!("settings-group-{}", group.key).into(),
            ))
            .ui_container()
            .gap(px(space(SpaceStep::Sm, cx)))
            .when(group.headed, |card| {
                card.child(
                    div()
                        .id(ElementId::Name(
                            format!("settings-heading-{}", group.key).into(),
                        ))
                        .ui_container()
                        .aria_label(title.clone())
                        .type_caption(cx)
                        .font_semibold()
                        .text_color(cx.theme().foreground)
                        .child(title),
                )
            })
            .child(
                v_flex()
                    .rounded(radius)
                    .border_1()
                    .border_color(line)
                    .bg(card)
                    .overflow_hidden()
                    .children(
                        group
                            .rows
                            .into_iter()
                            .enumerate()
                            .map(|(ix, row)| row_element(row, ix + 1 == rows, line, muted, cx)),
                    ),
            )
            .into_any_element();
        if anchored {
            div()
                .flex_shrink_0()
                .id("settings-group-shortcuts")
                .ui_container()
                .child(block)
                .into_any_element()
        } else {
            block
        }
    }
    fn row_text(
        row: &row::Row,
        note: AnyElement,
        show_text: bool,
        muted: Hsla,
        cx: &App,
    ) -> AnyElement {
        v_flex()
            .flex_1()
            .min_w(px(crate::design::geometry::forms::SETTINGS_ROW_TITLE_FLOOR))
            .gap(px(crate::design::fixed::GAP_TIGHT))
            .when(show_text && !row.title.is_empty(), |text| {
                let title = div()
                    .id(ElementId::Name(format!("{}-title", row.id).into()))
                    .ui_container()
                    .type_body(cx)
                    .child(row.title.clone());
                match row.alias {
                    Some(alias) => text.child(
                        div()
                            .id(ElementId::Name(format!("settings-heading-{alias}").into()))
                            .ui_container()
                            .aria_label(row.title.clone())
                            .child(title)
                            .into_any_element(),
                    ),
                    None => text.child(title.into_any_element()),
                }
            })
            .when(!row.note.is_empty(), |text| {
                text.child(
                    div()
                        .id(ElementId::Name(format!("{}-note", row.id).into()))
                        .ui_container()
                        .aria_label(row.note.clone())
                        .type_caption(cx)
                        .text_color(muted)
                        .child(note),
                )
            })
            .into_any_element()
    }
    fn row_facts(title: &gpui::SharedString, selected: Option<bool>) -> Facts {
        Facts {
            role: gpui::Role::Group,
            name: title.clone(),
            value: None,
            disabled: false,
            selected,
            focus: None,
            hint: None,
        }
    }
    fn key_line(mut row: row::Row, last: bool, line: Hsla, cx: &App) -> AnyElement {
        let muted = cx.theme().muted_foreground;
        let note = row.note_content.take().or_else(|| {
            (!row.note.is_empty()).then(|| {
                div()
                    .id(ElementId::Name(format!("{}-note", row.id).into()))
                    .ui_container()
                    .aria_label(row.note.clone())
                    .type_caption(cx)
                    .text_color(muted)
                    .child(row.note.clone())
                    .into_any_element()
            })
        });
        let slot = div()
            .w(px(crate::theme::fixed::ICON_SLOT))
            .flex()
            .flex_shrink_0()
            .items_center()
            .justify_end()
            .children(row.trailing.take());
        let marked = row.marked;
        div()
            .px(px(space(SpaceStep::Lg, cx)))
            .when(!last, |item| item.border_b_1().border_color(line))
            .when(marked, |item| item.bg(cx.theme().secondary))
            .child(
                h_flex()
                    .id(row.id.clone())
                    .group("shortcut-row")
                    .ui_observe_as(row_facts(&row.title, marked.then_some(true)))
                    .aria_label(row.title.clone())
                    .h(px(crate::theme::fixed::KEY_ROW))
                    .items_center()
                    .gap(px(space(SpaceStep::Lg, cx)))
                    .child(
                        div()
                            .id(ElementId::Name(format!("{}-title", row.id).into()))
                            .ui_container()
                            .flex_1()
                            .min_w_0()
                            .text_ellipsis()
                            .type_body(cx)
                            .when_some(row.title_tip.take(), |title, tip| {
                                title.tooltip(move |window, cx| {
                                    Tooltip::new(tip.clone()).build(window, cx)
                                })
                            })
                            .child(row.title.clone()),
                    )
                    .child(row.control)
                    .child(slot),
            )
            .children(note.map(|note| {
                div()
                    .id(ElementId::Name(format!("{}-below", row.id).into()))
                    .pb(px(space(SpaceStep::Sm, cx)))
                    .child(note)
            }))
            .into_any_element()
    }
    pub(super) fn row_element(
        mut row: row::Row,
        last: bool,
        line: Hsla,
        muted: Hsla,
        cx: &App,
    ) -> AnyElement {
        if row.line == row::Line::Key {
            return key_line(row, last, line, cx);
        }
        let show_text = !row.bare;
        let alias = row.alias;
        let note = row
            .note_content
            .take()
            .unwrap_or_else(|| row.note.clone().into_any_element());
        let text = row_text(&row, note, show_text, muted, cx);
        let mark = row.mark;
        let frame = if row.wide {
            v_flex().gap(px(space(SpaceStep::Md, cx)))
        } else {
            h_flex()
                .gap(px(space(SpaceStep::Lg, cx)))
                .justify_between()
                .items_center()
        };
        let body = frame
            .when_some(mark, gpui::ParentElement::child)
            .when(
                show_text && (!row.title.is_empty() || !row.note.is_empty()),
                |frame| {
                    if row.wide {
                        frame.child(
                            h_flex()
                                .w_full()
                                .items_start()
                                .justify_between()
                                .gap(px(space(SpaceStep::Lg, cx)))
                                .child(text)
                                .children(row.title_actions),
                        )
                    } else {
                        frame.child(text)
                    }
                },
            )
            .child(if row.wide {
                row.control
            } else {
                h_flex()
                    .min_w_0()
                    .justify_end()
                    .child(row.control)
                    .into_any_element()
            });
        let marked = row.marked;
        let item = div()
            .id(row.id)
            .ui_observe_as(row_facts(&row.title, marked.then_some(true)))
            .aria_label(row.title)
            .px(px(space(SpaceStep::Lg, cx)))
            .py(px(space(SpaceStep::Md, cx)))
            .when(!last, |item| item.border_b_1().border_color(line))
            .when(marked, |item| item.bg(cx.theme().secondary))
            .child(body)
            .into_any_element();
        match alias {
            Some(alias) => div()
                .id(ElementId::Name(format!("settings-group-{alias}").into()))
                .ui_container()
                .child(item)
                .into_any_element(),
            None => item,
        }
    }
}
pub(in crate::kagan) use open::{next_control, previous_control};
mod pages {
    use super::Kagan;
    use super::appearance::{density_row, mode_group, terminal_size, theme_group};
    use super::fonts::{FontKind, font_row};
    #[cfg(feature = "desktop")]
    use super::general::PLUGIN_STATUS_FLAG;
    use super::general::{
        CHAT_LINKS_FLAG, COPY_ON_SELECT_FLAG, TERMINAL_LINKS_FLAG, agents, branch_group,
        environment, flag_row, program_group, setup_guide_group,
    };
    #[cfg(feature = "desktop")]
    use super::installed;
    #[cfg(feature = "desktop")]
    use super::plugins;
    use super::row::{Group, group};
    use crate::kagan::settings::nav::state::Category;
    use gpui::{App, Context, Window};
    use kg_domain::PluginId;
    #[cfg(feature = "desktop")]
    use kg_plugins::{PluginHost, Setting};
    pub(super) fn groups(
        kagan: &Kagan,
        window: &mut Window,
        cx: &mut Context<Kagan>,
    ) -> Vec<Group> {
        let plugin_sections: Vec<Category> = plugin_entries(cx)
            .into_iter()
            .map(|(id, _)| Category::Plugin(id))
            .collect();
        let sections = [
            Category::General,
            Category::Appearance,
            Category::Keyboard,
            Category::Installed,
            Category::Updates,
        ]
        .into_iter()
        .chain(plugin_sections);
        let mut out = Vec::new();
        for section in sections {
            out.extend(section_groups(&section, kagan, window, cx));
        }
        headed(out)
    }
    fn appearance_group(kagan: &Kagan, window: &mut Window, cx: &mut Context<Kagan>) -> Group {
        let mut appearance = theme_group(window, cx);
        appearance.key = "appearance".into();
        appearance.title = "Appearance".into();
        appearance.rows.extend(mode_group(window, cx).rows);
        appearance.rows.push(density_row(window, cx));
        appearance.rows.push(super::layout::preset_row(window, cx));
        appearance
            .rows
            .push(font_row(FontKind::Ui, &kagan.settings.ui_font, window, cx));
        appearance.rows.push(font_row(
            FontKind::Terminal,
            &kagan.settings.terminal_font,
            window,
            cx,
        ));
        appearance.rows.push(terminal_size(kagan, cx));
        appearance
    }
    fn headed(mut out: Vec<Group>) -> Vec<Group> {
        for index in 0..out.len() {
            let section = out[index].section.clone();
            let groups = out.iter().filter(|group| group.section == section).count();
            out[index].headed = !out[index].title.is_empty() && (out[index].headed || groups > 1);
        }
        out
    }
    fn section_groups(
        section: &Category,
        kagan: &Kagan,
        window: &mut Window,
        cx: &mut Context<Kagan>,
    ) -> Vec<Group> {
        let prefs = kagan.prefs.read(cx);
        let (agent, notify) = (prefs.agent_integration, prefs.notify);
        let (confirm_archive, plugin_status) = (prefs.confirm_archive, prefs.plugin_status);
        let (copy_on_select, links_in_tab) = (prefs.copy_on_select, prefs.links_in_tab);
        let chat_links_in_tab = prefs.chat_links_in_browser;
        let mut out = match section {
            Category::General => {
                let mut out = vec![
                    agents(kagan, agent, notify, confirm_archive, window, cx),
                    super::general::archived_group(kagan, window, cx),
                    branch_group(kagan, window, cx),
                    group(
                        "terminal",
                        "Terminal",
                        vec![flag_row(COPY_ON_SELECT_FLAG, copy_on_select, window, cx)],
                    ),
                    group(
                        "links",
                        "Links",
                        vec![
                            flag_row(CHAT_LINKS_FLAG, chat_links_in_tab, window, cx),
                            flag_row(TERMINAL_LINKS_FLAG, links_in_tab, window, cx),
                        ],
                    ),
                    setup_guide_group(cx),
                    super::command::group(kagan, cx),
                    environment(kagan),
                ];
                if let Some(programs) = program_group(kagan, window, cx) {
                    out.insert(1, programs);
                }
                out
            }
            Category::Appearance => vec![appearance_group(kagan, window, cx)],
            Category::Keyboard => super::keyboard::groups(kagan, window, cx),
            Category::Installed => {
                #[cfg(feature = "desktop")]
                {
                    let mut out = vec![installed::group(kagan, window, cx)];
                    if let Some(suggested) = super::suggested::group(cx) {
                        out.push(suggested);
                    }
                    out.push(group(
                        "activity",
                        "Activity",
                        vec![flag_row(PLUGIN_STATUS_FLAG, plugin_status, window, cx)],
                    ));
                    out
                }
                #[cfg(not(feature = "desktop"))]
                {
                    let _ = (kagan, plugin_status, window, cx);
                    Vec::new()
                }
            }
            Category::Updates => vec![super::updates::group(kagan, window, cx)],
            Category::Plugin(id) => {
                #[cfg(feature = "desktop")]
                {
                    plugins::groups(kagan, id, window, cx)
                }
                #[cfg(not(feature = "desktop"))]
                {
                    let _ = (kagan, id, window, cx);
                    Vec::new()
                }
            }
        };
        for group in &mut out {
            group.section = section.clone();
        }
        out
    }
    pub(super) fn groups_for(
        section: &Category,
        kagan: &Kagan,
        window: &mut Window,
        cx: &mut Context<Kagan>,
    ) -> Vec<Group> {
        headed(section_groups(section, kagan, window, cx))
    }
    pub(super) fn plugin_entries(cx: &App) -> Vec<(PluginId, String)> {
        #[cfg(feature = "desktop")]
        {
            let Some(host) = PluginHost::try_global(cx) else {
                return Vec::new();
            };
            let host = host.read(cx);
            let actions: Vec<PluginId> = host
                .commands()
                .into_iter()
                .filter(|command| command.settings)
                .map(|command| command.plugin)
                .collect();
            host.status()
                .iter()
                .filter(|status| status.enabled)
                .filter(|status| {
                    actions.contains(&status.id)
                        || host
                            .settings(&status.id)
                            .iter()
                            .any(|(_, setting, _)| !matches!(setting, Setting::Provider { .. }))
                })
                .map(|status| (status.id.clone(), status.name.as_str().to_owned()))
                .collect()
        }
        #[cfg(not(feature = "desktop"))]
        {
            let _ = cx;
            Vec::new()
        }
    }
}
#[cfg(feature = "desktop")]
pub(super) mod plugins {
    use super::row::{Group, Row, group, row, switch};
    use crate::kagan::Kagan;
    use crate::kagan::settings::plugins::save::{forget_queued, save_value};
    use crate::kagan::settings::plugins::state::{
        Change, Drafts, Fault, FieldEvent, FieldInput, FieldKind, Kept, Lane, Save, TextField,
    };
    use crate::run_command::RunCommand;
    use gpui::{App, Context, Entity, IntoElement as _, Window};
    use kg_domain::{ConfigOp, Op, OpError, OpResult, PluginId, PluginOp};
    use kg_plugins::{CommandContribution, PluginHost, PluginHostHandle, Setting};
    use serde_json::{Value, json};
    use std::collections::{BTreeMap, BTreeSet};
    mod controls {
        use crate::design::{self, SpaceScale as _, geometry::forms};
        use crate::kagan::Kagan;
        use crate::kagan::controls::{choice_item, choice_trigger, picked_path};
        use crate::kagan::settings::plugins::save::save_value;
        use crate::kagan::settings::plugins::state::{Change, Secret};
        use crate::theme::TypeScale as _;
        use crate::ui_observe::UiObserveExt as _;
        use crate::ui_registry::Facts;
        use gpui::Role;
        use gpui::{
            AnyElement, App, AppContext as _, ClickEvent, Context, ElementId, Entity, FocusHandle,
            InteractiveElement as _, IntoElement, ParentElement as _, PathPromptOptions,
            SharedString, StatefulInteractiveElement as _, Styled as _, WeakEntity, Window, div,
            px,
        };
        use kg_domain::PluginId;
        use kg_kit::component::input::{Input, InputEvent, InputState};
        use kg_kit::component::menu::{PopupMenu, PopupMenuItem};
        use kg_kit::component::tooltip::Tooltip;
        use kg_kit::component::{Sizable as _, h_flex};
        use serde_json::{Value, json};
        pub(super) fn secret_field(
            scope: &str,
            plugin: PluginId,
            key: String,
            window: &mut Window,
            cx: &mut Context<Kagan>,
        ) -> Secret {
            let input = cx.new(|cx| {
                InputState::new(window, cx)
                    .masked(true)
                    .placeholder("Paste a new value")
            });
            let scope = scope.to_owned();
            let enter = cx.subscribe_in(&input, window, move |kagan, input, event, window, cx| {
                if let InputEvent::PressEnter { .. } = event
                    && let Some(text) = take_secret(input, window, cx)
                {
                    let (scope, plugin, key) = (scope.clone(), plugin.clone(), key.clone());
                    kagan
                        .settings
                        .drafts
                        .begin(scope, plugin, key, text, None, cx);
                }
            });
            Secret {
                input,
                _enter: enter,
            }
        }
        pub(super) fn take_secret(
            input: &Entity<InputState>,
            window: &mut Window,
            cx: &mut App,
        ) -> Option<Change> {
            let text = input.read(cx).value().to_string();
            input.update(cx, |state, cx| state.set_value("", window, cx));
            (!text.is_empty()).then(|| Change::Set(json!(text)))
        }
        pub(super) fn secret_control(
            weak: &WeakEntity<Kagan>,
            id: &PluginId,
            key: &str,
            title: &str,
            input: &Entity<InputState>,
            set: bool,
            cx: &mut Context<Kagan>,
        ) -> AnyElement {
            let scope = &format!("{}/{key}", id.0);
            let label = if set { "Replace" } else { "Set" };
            let save = {
                let (weak, scope, plugin, key, input) = (
                    weak.clone(),
                    scope.to_owned(),
                    id.clone(),
                    key.to_owned(),
                    input.clone(),
                );
                move |_: &gpui::ClickEvent, window: &mut Window, cx: &mut App| {
                    if let Some(text) = take_secret(&input, window, cx) {
                        save_value(&weak, scope.clone(), plugin.clone(), key.clone(), text, cx);
                    }
                }
            };
            let clear = set.then(|| {
                let (weak, scope, plugin, key) =
                    (weak.clone(), scope.to_owned(), id.clone(), key.to_owned());
                design::Button::secondary(format!("setting-clear-{scope}"), "Clear").on_click(
                    move |_, _, cx| {
                        let (scope, plugin, key) = (scope.clone(), plugin.clone(), key.clone());
                        save_value(&weak, scope, plugin, key, Change::Clear, cx);
                    },
                )
            });
            h_flex()
                .gap_sm(cx)
                .items_center()
                .child(
                    div()
                        .type_caption(cx)
                        .child(if set { "Set" } else { "Not set" }),
                )
                .child(
                    div()
                        .id(ElementId::Name(format!("plugin-secret-{scope}").into()))
                        .ui_observe_as(Facts::input(title, input, cx))
                        .w(px(forms::PLUGIN_FIELD_WIDTH))
                        .h(px(forms::PLUGIN_FIELD_HEIGHT))
                        .child(
                            Input::new(input)
                                .text_size(gpui::px(crate::theme::type_body(cx)))
                                .small(),
                        ),
                )
                .child(
                    design::Button::secondary(format!("setting-secret-{scope}"), label)
                        .on_click(save),
                )
                .children(clear)
                .into_any_element()
        }
        pub(super) fn project_control(
            weak: &WeakEntity<Kagan>,
            id: &PluginId,
            key: &str,
            scope: &str,
            value: &Value,
            cx: &App,
        ) -> (String, AnyElement) {
            let current = value.as_str().unwrap_or_default().to_owned();
            let projects: Vec<(String, String)> = crate::HostClient::global(cx)
                .sidebar(cx)
                .projects
                .into_iter()
                .map(|project| (project.id.0, project.name))
                .collect();
            let (label, tip, note) = if current.is_empty() {
                ("None".to_owned(), None, String::new())
            } else if let Some((_, name)) = projects.iter().find(|(project, _)| project == &current)
            {
                (short_label(name, 28), Some(name.clone()), String::new())
            } else {
                (
                    "Missing".to_owned(),
                    Some(current.clone()),
                    "That project is gone. Pick another or None.".into(),
                )
            };
            let (plugin, setting_key, scope) = (id.clone(), key.to_owned(), scope.to_owned());
            let weak = weak.clone();
            let projects_for_menu = projects;
            let mut button = design::Button::secondary(format!("setting-project-{scope}"), label);
            if let Some(tip) = tip {
                button = button.tooltip(tip);
            }
            let control = button
                .menu(move |menu, _, _| {
                    project_menu(
                        menu,
                        &weak,
                        &plugin,
                        &setting_key,
                        &scope,
                        &current,
                        &projects_for_menu,
                    )
                })
                .into_any_element();
            (note, control)
        }
        pub(super) fn short_label(text: &str, max: usize) -> String {
            if text.chars().count() <= max {
                return text.to_owned();
            }
            let mut end = 0;
            let mut last_break = 0;
            for (index, ch) in text.char_indices() {
                if text[..index].chars().count() >= max {
                    break;
                }
                end = index + ch.len_utf8();
                if ch.is_whitespace() || matches!(ch, '-' | '_' | '/' | '.') {
                    last_break = end;
                }
            }
            let cut = if last_break > max / 2 {
                last_break
            } else {
                end
            };
            format!("{}…", text[..cut].trim_end())
        }
        fn set_pick(
            weak: WeakEntity<Kagan>,
            scope: String,
            plugin: PluginId,
            key: String,
            pick: String,
        ) -> impl Fn(&ClickEvent, &mut Window, &mut App) + 'static {
            move |_, _, cx| {
                save_value(
                    &weak,
                    scope.clone(),
                    plugin.clone(),
                    key.clone(),
                    Change::Set(json!(pick.clone())),
                    cx,
                );
            }
        }
        fn project_menu(
            menu: PopupMenu,
            weak: &WeakEntity<Kagan>,
            plugin: &PluginId,
            key: &str,
            scope: &str,
            current: &str,
            projects: &[(String, String)],
        ) -> PopupMenu {
            let none_id = ElementId::Name(format!("project-none-{scope}").into());
            let none_scope = scope.to_owned();
            let none_plugin = plugin.clone();
            let none_key = key.to_owned();
            let none_weak = weak.clone();
            let none_selected = current.is_empty();
            let menu = menu.scrollable(true).item(
                PopupMenuItem::element(move |_, _| {
                    div()
                        .id(none_id.clone())
                        .ui_observe_as(Facts {
                            role: Role::MenuItem,
                            selected: Some(none_selected),
                            ..Facts::button("None")
                        })
                        .child("None")
                })
                .checked(none_selected)
                .on_click(move |_, _, cx| {
                    save_value(
                        &none_weak,
                        none_scope.clone(),
                        none_plugin.clone(),
                        none_key.clone(),
                        Change::Clear,
                        cx,
                    );
                }),
            );
            projects.iter().fold(menu, |menu, (project_id, name)| {
                let (weak, scope, plugin, key, pick, full, selected) = (
                    weak.clone(),
                    scope.to_owned(),
                    plugin.clone(),
                    key.to_owned(),
                    project_id.clone(),
                    name.clone(),
                    current == project_id,
                );
                let shown = short_label(&full, 40);
                let item_id = format!("project-pick-{scope}/{pick}");
                menu.item(
                    PopupMenuItem::element(move |_, _| {
                        div()
                            .id(ElementId::Name(item_id.clone().into()))
                            .tooltip({
                                let text = full.clone();
                                move |window, cx| Tooltip::new(text.clone()).build(window, cx)
                            })
                            .ui_observe_as(Facts {
                                role: Role::MenuItem,
                                selected: Some(selected),
                                hint: Some(full.clone().into()),
                                ..Facts::button(full.clone())
                            })
                            .child(shown.clone())
                    })
                    .checked(selected)
                    .on_click(set_pick(weak, scope, plugin, key, pick)),
                )
            })
        }
        pub(super) fn select_control(
            weak: &WeakEntity<Kagan>,
            id: &PluginId,
            key: &str,
            scope: &str,
            options: &[String],
            value: &Value,
            focus: &FocusHandle,
        ) -> AnyElement {
            let current = value.as_str().unwrap_or_default().to_owned();
            let shown = match options.iter().find(|option| *option == &current) {
                Some(option) => option.clone(),
                None if current.is_empty() => "Not chosen".to_owned(),
                None => current.clone(),
            };
            let options = options.to_vec();
            let (plugin, setting_key, scope) = (id.clone(), key.to_owned(), scope.to_owned());
            let weak = weak.clone();
            choice_trigger(
                focus,
                &format!("setting-select-{scope}"),
                shown,
                move |menu, _, _| {
                    select_menu(
                        menu,
                        &weak,
                        &plugin,
                        &setting_key,
                        &scope,
                        &current,
                        &options,
                    )
                },
            )
        }
        fn select_menu(
            menu: PopupMenu,
            weak: &WeakEntity<Kagan>,
            plugin: &PluginId,
            key: &str,
            scope: &str,
            current: &str,
            options: &[String],
        ) -> PopupMenu {
            options.iter().fold(menu.scrollable(true), |menu, option| {
                let item = choice_item(
                    format!("option-{scope}/{option}"),
                    option.clone(),
                    option == current,
                );
                let (weak, scope, plugin, key, pick) = (
                    weak.clone(),
                    scope.to_owned(),
                    plugin.clone(),
                    key.to_owned(),
                    option.clone(),
                );
                menu.item(item.on_click(set_pick(weak, scope, plugin, key, pick)))
            })
        }
        pub(super) fn folder_control(
            weak: &WeakEntity<Kagan>,
            scope: &str,
            id: &PluginId,
            key: &str,
            shown: String,
            window: &mut Window,
            cx: &mut App,
        ) -> AnyElement {
            let (plugin, setting, scope) = (id.clone(), key.to_owned(), scope.to_owned());
            let weak = weak.clone();
            let focus = crate::design::tab_stop(window, cx, format!("choose-focus-{}/{key}", id.0));
            h_flex()
                .gap_sm(cx)
                .child(div().type_caption(cx).child(SharedString::from(shown)))
                .child(
                    design::Button::secondary(format!("choose-{}/{key}", id.0), "Choose…")
                        .focus(&focus)
                        .on_click(move |_, _, cx| {
                            choose_folder(
                                weak.clone(),
                                scope.clone(),
                                plugin.clone(),
                                setting.clone(),
                                cx,
                            );
                        }),
                )
                .into_any_element()
        }
        pub(super) fn choose_folder(
            weak: WeakEntity<Kagan>,
            scope: String,
            id: PluginId,
            key: String,
            cx: &mut App,
        ) {
            let picked = cx.prompt_for_paths(PathPromptOptions {
                files: false,
                directories: true,
                multiple: false,
                prompt: Some("Choose".into()),
            });
            cx.spawn(async move |cx| {
                if let Some(path) = picked_path(picked).await {
                    cx.update(|cx| {
                        save_value(
                            &weak,
                            scope,
                            id,
                            key,
                            Change::Set(json!(path.to_string_lossy().into_owned())),
                            cx,
                        );
                    });
                }
            })
            .detach();
        }
    }
    mod save {
        use crate::kagan::{
            Kagan,
            settings::plugins::state::{Change, Drafts},
        };
        use gpui::{App, WeakEntity};
        use kg_domain::PluginId;
        pub(in crate::kagan::settings) fn save_value(
            kagan: &WeakEntity<Kagan>,
            scope: String,
            plugin: PluginId,
            key: String,
            change: Change,
            cx: &mut App,
        ) {
            let _ = kagan.update(cx, |kagan, cx| {
                kagan
                    .settings
                    .drafts
                    .begin(scope, plugin, key, change, None, cx);
            });
        }
        pub(in crate::kagan::settings) fn forget_queued(drafts: &mut Drafts, scope: &str) {
            if let Some(lane) = drafts.lane.get_mut(scope) {
                lane.queued = None;
            }
        }
    }
    pub(super) mod state {
        use gpui::{Entity, EventEmitter, Subscription};
        use kg_domain::PluginId;
        use kg_kit::component::input::InputState;
        use kg_kit::component::input::TextareaState;
        use serde_json::Value;
        use std::collections::BTreeMap;
        #[derive(Default)]
        pub(crate) struct Drafts {
            pub(super) text: BTreeMap<String, Kept>,
            pub(super) secret: BTreeMap<String, Secret>,
            pub(super) fault: BTreeMap<String, Fault>,
            pub(super) lane: BTreeMap<String, Lane>,
        }
        pub(super) struct Fault {
            pub(super) message: String,
            pub(super) life: Option<u64>,
            pub(super) saved: Value,
        }
        pub(super) struct Lane {
            pub(super) next: u64,
            pub(super) plugin: PluginId,
            pub(super) key: String,
            pub(super) flight: Option<Save>,
            pub(super) queued: Option<Save>,
        }
        pub(super) struct Save {
            pub(super) request: u64,
            pub(super) life: Option<u64>,
            pub(super) baseline: Option<String>,
            pub(super) change: Change,
        }
        pub(in crate::kagan::settings) enum Change {
            Set(Value),
            Clear,
        }
        pub(in crate::kagan::settings) struct Secret {
            pub(super) input: Entity<InputState>,
            pub(super) _enter: Subscription,
        }
        pub(super) struct Kept {
            pub(super) field: Entity<TextField>,
            pub(super) _watch: [Subscription; 2],
            pub(super) life: Option<u64>,
        }
        #[derive(Clone, Copy, Debug, PartialEq, Eq)]
        pub(super) enum FieldKind {
            Text,
            Multiline,
            Number,
        }
        #[derive(Clone)]
        pub(super) enum FieldInput {
            Line(Entity<InputState>),
            Area(Entity<TextareaState>),
        }
        pub(super) struct TextField {
            pub(super) input: FieldInput,
            pub(super) kind: FieldKind,
            pub(super) committed: String,
            pub(super) sent: Option<String>,
            pub(super) error: Option<String>,
            pub(super) request: Option<u64>,
            pub(super) plugin: PluginId,
            pub(super) key: String,
            pub(super) _save: Subscription,
        }
        pub(super) enum FieldEvent {
            Submit { value: Value, baseline: String },
            Revert,
        }
        impl EventEmitter<FieldEvent> for TextField {}
    }
    mod text {
        use crate::design::{self, SpaceScale as _, geometry::forms};
        use crate::kagan::Kagan;
        use crate::kagan::settings::plugins::state::{
            FieldEvent, FieldInput, FieldKind, TextField,
        };
        use crate::ui_observe::UiObserveExt as _;
        use crate::ui_registry::Facts;
        use gpui::Role;
        use gpui::{
            AnyElement, App, AppContext as _, Context, ElementId, Entity, Focusable as _,
            InteractiveElement as _, IntoElement, ParentElement as _, Styled as _, Window, div, px,
        };
        use kg_domain::{OpError, OpResult, PluginId};
        use kg_kit::component::input::{Input, InputEvent, InputState, Textarea, TextareaState};
        use kg_kit::component::{Sizable as _, h_flex, v_flex};
        use serde_json::{Value, json};
        #[cfg(test)]
        use std::collections::BTreeMap;
        pub(super) fn string_control(
            title: &str,
            scope: &str,
            field: &Entity<TextField>,
            cx: &mut Context<Kagan>,
        ) -> (String, AnyElement) {
            let (draft, committed, pending, error, kind, input) = {
                let field = field.read(cx);
                let draft = field.input.value(cx);
                let pending = field.sent.as_ref().is_some_and(|sent| sent == &draft);
                (
                    draft,
                    field.committed.clone(),
                    pending,
                    field.error.clone(),
                    field.kind,
                    field.input.clone(),
                )
            };
            #[cfg(test)]
            input.record_for_test(scope, cx);
            let note = if let Some(error) = error.as_ref() {
                match kind {
                    FieldKind::Text => format!("{error} Enter saves."),
                    FieldKind::Multiline | FieldKind::Number => error.clone(),
                }
            } else if pending {
                "Saving…".to_owned()
            } else if draft != committed {
                match kind {
                    FieldKind::Multiline => "Unsaved changes.".to_owned(),
                    FieldKind::Text | FieldKind::Number => "Enter saves.".to_owned(),
                }
            } else {
                String::new()
            };
            let show_revert = error.is_some() || draft != committed;
            let revert = show_revert.then(|| {
                let field = field.clone();
                design::Button::secondary(format!("setting-revert-{scope}"), "Revert")
                    .on_click(move |_, window, cx| revert(&field, window, cx))
            });
            let element = div()
                .id(ElementId::Name(format!("plugin-text-{scope}").into()))
                .ui_observe_as(input.facts(title, cx));
            let element = match &input {
                FieldInput::Line(state) => element
                    .w(px(forms::PLUGIN_FIELD_WIDTH))
                    .h(px(forms::PLUGIN_FIELD_HEIGHT))
                    .child(
                        Input::new(state)
                            .text_size(gpui::px(crate::theme::type_body(cx)))
                            .small(),
                    )
                    .into_any_element(),
                FieldInput::Area(state) => element
                    .w_full()
                    .child(
                        Textarea::new(state)
                            .text_size(gpui::px(crate::theme::type_body(cx)))
                            .small(),
                    )
                    .into_any_element(),
            };
            let control = if kind == FieldKind::Multiline {
                let save = {
                    let field = field.clone();
                    design::Button::secondary(format!("setting-save-{scope}"), "Save").on_click(
                        move |_, window, cx| {
                            field.update(cx, |field, cx| field.submit(window, cx));
                        },
                    )
                };
                v_flex()
                    .gap_sm(cx)
                    .child(element)
                    .child(h_flex().gap_sm(cx).children(revert).child(save))
                    .into_any_element()
            } else {
                h_flex()
                    .gap_sm(cx)
                    .items_center()
                    .children(revert)
                    .child(element)
                    .into_any_element()
            };
            (note, control)
        }
        impl FieldInput {
            fn value(&self, cx: &App) -> String {
                match self {
                    Self::Line(state) => state.read(cx).value().to_string(),
                    Self::Area(state) => state.read(cx).value().to_string(),
                }
            }
            fn set_value(&self, text: String, window: &mut Window, cx: &mut App) {
                match self {
                    Self::Line(state) => {
                        state.update(cx, |state, cx| state.set_value(text, window, cx));
                    }
                    Self::Area(state) => {
                        state.update(cx, |state, cx| state.set_value(text, window, cx));
                    }
                }
            }
            fn facts(&self, title: &str, cx: &App) -> Facts {
                match self {
                    Self::Line(state) => Facts::input(title, state, cx),
                    Self::Area(state) => Facts {
                        role: Role::TextInput,
                        value: Some(state.read(cx).value().to_string().into()),
                        focus: Some(state.focus_handle(cx)),
                        ..Facts::button(title)
                    },
                }
            }
            #[cfg(test)]
            fn record_for_test(&self, scope: &str, _cx: &App) {
                match self {
                    Self::Line(state) => {
                        TEXT_INPUTS.with(|inputs| {
                            inputs
                                .borrow_mut()
                                .insert(scope.to_owned(), state.downgrade());
                        });
                    }
                    Self::Area(state) => {
                        TEXTAREAS.with(|areas| {
                            areas
                                .borrow_mut()
                                .insert(scope.to_owned(), state.downgrade());
                        });
                    }
                }
            }
        }
        impl TextField {
            pub(super) fn dirty(&self, cx: &App) -> bool {
                let draft = self.input.value(cx);
                draft != self.committed || self.sent.is_some() || self.error.is_some()
            }
            pub(super) fn drop_pending(&mut self, cx: &mut Context<Self>) {
                self.error = None;
                self.sent = None;
                self.request = None;
                cx.notify();
            }
            pub(super) fn submit(&mut self, window: &mut Window, cx: &mut Context<Self>) {
                let value = self.input.value(cx);
                if value == self.committed && self.error.is_none() && self.sent.is_none() {
                    return;
                }
                let (value, sent) = match self.kind {
                    FieldKind::Text | FieldKind::Multiline => (json!(value), value),
                    FieldKind::Number => match parse_number(&value) {
                        Ok(number) => {
                            let sent = number.to_string();
                            if sent != value {
                                self.input.set_value(sent.clone(), window, cx);
                            }
                            (Value::Number(number), sent)
                        }
                        Err(message) => {
                            self.error = Some(message);
                            self.sent = None;
                            cx.notify();
                            return;
                        }
                    },
                };
                self.error = None;
                self.sent = Some(sent);
                self.request = None;
                cx.emit(FieldEvent::Submit {
                    value,
                    baseline: self.committed.clone(),
                });
                cx.notify();
            }
            pub(super) fn finish(
                &mut self,
                request: u64,
                baseline: Option<&str>,
                written: &Value,
                result: Result<OpResult, OpError>,
                cx: &mut Context<Self>,
            ) {
                if self.request != Some(request) {
                    return;
                }
                let Some(sent) = shown_value(written) else {
                    return;
                };
                let draft = self.input.value(cx);
                self.sent = None;
                let baseline = baseline.unwrap_or("");
                if draft != sent {
                    if result.is_ok() && self.committed == baseline {
                        self.committed = sent;
                    }
                    cx.notify();
                    return;
                }
                match result {
                    Ok(_) => {
                        if self.committed == baseline || self.committed == sent {
                            self.committed = sent;
                            self.error = None;
                        }
                    }
                    Err(error) => self.error = Some(error.to_string()),
                }
                cx.notify();
            }
        }
        fn parse_number(text: &str) -> Result<serde_json::Number, String> {
            let trimmed = text.trim();
            match serde_json::from_str::<Value>(trimmed) {
                Ok(Value::Number(number)) if number.as_f64().is_some_and(f64::is_finite) => {
                    Ok(number)
                }
                _ => Err("Type a number.".into()),
            }
        }
        fn shown_value(value: &Value) -> Option<String> {
            match value {
                Value::String(text) => Some(text.clone()),
                Value::Number(number) => Some(number.to_string()),
                _ => None,
            }
        }
        pub(super) fn text_field(
            id: &PluginId,
            key: &str,
            kind: FieldKind,
            text: String,
            window: &mut Window,
            cx: &mut Context<Kagan>,
        ) -> Entity<TextField> {
            let (plugin, setting) = (id.clone(), key.to_owned());
            cx.new(move |cx| {
                let (input, save) = if kind == FieldKind::Multiline {
                    let state = cx.new(|cx| {
                        TextareaState::new(window, cx)
                            .auto_grow(2, 6)
                            .default_value(text.clone())
                    });
                    let save = cx.subscribe_in(
                        &state,
                        window,
                        move |_: &mut TextField, _, event, _, cx| {
                            if matches!(event, InputEvent::Change) {
                                cx.notify();
                            }
                        },
                    );
                    (FieldInput::Area(state), save)
                } else {
                    let state =
                        cx.new(|cx| InputState::new(window, cx).default_value(text.clone()));
                    let save = cx.subscribe_in(
                        &state,
                        window,
                        move |field: &mut TextField, _, event, window, cx| match event {
                            InputEvent::Change => cx.notify(),
                            InputEvent::PressEnter { .. } => field.submit(window, cx),
                            InputEvent::Focus | InputEvent::Blur => {}
                        },
                    );
                    (FieldInput::Line(state), save)
                };
                TextField {
                    input,
                    kind,
                    committed: text,
                    sent: None,
                    error: None,
                    request: None,
                    plugin,
                    key: setting,
                    _save: save,
                }
            })
        }
        pub(super) fn sync_one(
            field: &Entity<TextField>,
            text: &str,
            window: &mut Window,
            cx: &mut App,
        ) {
            field.update(cx, |field, cx| {
                if field.committed == text && field.sent.is_none() {
                    return;
                }
                let draft = field.input.value(cx);
                if field.sent.as_deref() == Some(text) {
                    text.clone_into(&mut field.committed);
                    return;
                }
                let dirty =
                    draft != field.committed || field.sent.is_some() || field.error.is_some();
                let changed = field.committed != text;
                if dirty && draft != text {
                    text.clone_into(&mut field.committed);
                    if changed {
                        field.error = None;
                    }
                    return;
                }
                text.clone_into(&mut field.committed);
                field.error = None;
                if draft != text {
                    field.input.set_value(text.to_owned(), window, cx);
                }
            });
        }
        pub(super) fn revert(field: &Entity<TextField>, window: &mut Window, cx: &mut App) {
            field.update(cx, |field, cx| {
                field.sent = None;
                field.error = None;
                field.request = None;
                cx.emit(FieldEvent::Revert);
                let committed = field.committed.clone();
                field.input.set_value(committed, window, cx);
                cx.notify();
            });
        }
        #[cfg(test)]
        thread_local! {
            static TEXT_INPUTS: std::cell::RefCell<BTreeMap<String, gpui::WeakEntity<InputState>>> =
                const { std::cell::RefCell::new(BTreeMap::new()) };
            static TEXTAREAS: std::cell::RefCell<BTreeMap<String, gpui::WeakEntity<TextareaState>>> =
                const { std::cell::RefCell::new(BTreeMap::new()) };
        }
        #[cfg(test)]
        pub(crate) fn text_for_test(plugin: &PluginId, key: &str, cx: &App) -> String {
            let scope = format!("{}/{key}", plugin.0);
            let input = TEXT_INPUTS.with(|inputs| inputs.borrow().get(&scope).cloned());
            if let Some(text) = input
                .and_then(|input| input.upgrade())
                .map(|input| input.read(cx).value().to_string())
            {
                return text;
            }
            if let Some(text) = TEXTAREAS
                .with(|areas| areas.borrow().get(&scope).cloned())
                .and_then(|area| area.upgrade())
                .map(|area| area.read(cx).value().to_string())
            {
                return text;
            }
            super::live_setting(plugin, key, cx).map_or_else(
                String::new,
                |(_, value)| match value {
                    Value::String(text) => text,
                    Value::Number(number) => number.to_string(),
                    Value::Bool(flag) => flag.to_string(),
                    _ => String::new(),
                },
            )
        }
    }
    use controls::{folder_control, project_control, secret_control, secret_field, select_control};
    #[cfg(test)]
    pub(crate) use text::text_for_test;
    use text::{string_control, sync_one, text_field};
    pub(in crate::kagan) fn sync(
        drafts: &mut Drafts,
        window: &mut Window,
        cx: &mut Context<Kagan>,
    ) {
        let Some(host) = PluginHost::try_global(cx) else {
            return;
        };
        let secrets: Vec<(PluginId, String)> = {
            let host = host.read(cx);
            let enabled = host.status().into_iter().filter(|status| status.enabled);
            enabled
                .flat_map(|status| {
                    let id = status.id;
                    let settings = host.settings(&id).into_iter();
                    settings.filter_map(move |(key, setting, _)| {
                        matches!(setting, Setting::Secret { .. }).then(|| (id.clone(), key))
                    })
                })
                .collect()
        };
        let mut old = std::mem::take(&mut drafts.secret);
        for (id, key) in secrets {
            let scope = format!("{}/{key}", id.0);
            let field = old
                .remove(&scope)
                .unwrap_or_else(|| secret_field(&scope, id, key, window, cx));
            drafts.secret.insert(scope, field);
        }
        let scopes = live_scopes(cx);
        sync_text(drafts, &host, &scopes, window, cx);
        drafts.fault.retain(|scope, fault| {
            let Some((life, value)) = scopes.get(scope) else {
                return false;
            };
            fault.life == *life && &fault.saved == value
        });
    }
    fn text_rows(host: &PluginHost) -> Vec<(PluginId, String, FieldKind, String)> {
        host.status()
            .into_iter()
            .filter(|status| status.enabled)
            .flat_map(|status| {
                let id = status.id;
                host.settings(&id)
                    .into_iter()
                    .filter_map(|(key, setting, value)| match setting {
                        Setting::String { multiline, .. } => Some((
                            id.clone(),
                            key,
                            if multiline {
                                FieldKind::Multiline
                            } else {
                                FieldKind::Text
                            },
                            value.as_str().unwrap_or_default().to_owned(),
                        )),
                        Setting::Number { .. } => Some((
                            id.clone(),
                            key,
                            FieldKind::Number,
                            value.as_number().map_or_default(ToString::to_string),
                        )),
                        _ => None,
                    })
                    .collect::<Vec<_>>()
            })
            .collect()
    }
    fn keep(field: Entity<TextField>, life: Option<u64>, cx: &mut Context<Kagan>) -> Kept {
        let redraw = cx.observe(&field, |_, _, cx| cx.notify());
        let events = cx.subscribe(&field, |kagan, field, event, cx| {
            let drafts = &mut kagan.settings.drafts;
            let (plugin, key) = {
                let field = field.read(cx);
                (field.plugin.clone(), field.key.clone())
            };
            let scope = format!("{}/{key}", plugin.0);
            match event {
                FieldEvent::Submit { value, baseline } => {
                    let change = Change::Set(value.clone());
                    let request =
                        drafts.begin(scope, plugin, key, change, Some(baseline.clone()), cx);
                    field.update(cx, |field, _| field.request = Some(request));
                }
                FieldEvent::Revert => forget_queued(drafts, &scope),
            }
        });
        Kept {
            field,
            _watch: [redraw, events],
            life,
        }
    }
    fn sync_text(
        drafts: &mut Drafts,
        host: &PluginHostHandle,
        scopes: &BTreeMap<String, (Option<u64>, Value)>,
        window: &mut Window,
        cx: &mut Context<Kagan>,
    ) {
        let rows = {
            let host = host.read(cx);
            text_rows(&host)
        };
        let mut present = BTreeSet::new();
        for (id, key, kind, text) in rows {
            let scope = format!("{}/{key}", id.0);
            present.insert(scope.clone());
            let life = scopes.get(&scope).and_then(|(life, _)| *life);
            if let Some(kept) = drafts.text.get_mut(&scope) {
                let (field, replaced) = (kept.field.clone(), kept.life != life);
                kept.life = life;
                if replaced {
                    forget_queued(drafts, &scope);
                    let stale = match &field.read(cx).input {
                        FieldInput::Area(_) => kind != FieldKind::Multiline,
                        FieldInput::Line(_) => kind == FieldKind::Multiline,
                    };
                    if stale {
                        let field = text_field(&id, &key, kind, text, window, cx);
                        drafts.text.insert(scope, keep(field, life, cx));
                        continue;
                    }
                    field.update(cx, |field, cx| {
                        field.kind = kind;
                        field.drop_pending(cx);
                    });
                }
                sync_one(&field, &text, window, cx);
            } else {
                let field = text_field(&id, &key, kind, text, window, cx);
                drafts.text.insert(scope, keep(field, life, cx));
            }
        }
        let mut gone = Vec::new();
        drafts.text.retain(|scope, kept| {
            if present.contains(scope) {
                return true;
            }
            kept.field.update(cx, TextField::drop_pending);
            gone.push(scope.clone());
            kept.field.read(cx).dirty(cx)
        });
        for scope in gone {
            forget_queued(drafts, &scope);
        }
    }
    pub(super) fn groups(
        kagan: &Kagan,
        id: &PluginId,
        window: &mut Window,
        cx: &mut Context<Kagan>,
    ) -> Vec<Group> {
        let Some(host) = PluginHost::try_global(cx) else {
            return Vec::new();
        };
        let (settings, name, actions) = {
            let host = host.read(cx);
            let name = host
                .status()
                .into_iter()
                .find(|status| &status.id == id)
                .map_or_else(|| id.0.clone(), |status| status.name);
            let actions: Vec<CommandContribution> = host
                .commands()
                .into_iter()
                .filter(|command| &command.plugin == id && command.settings)
                .collect();
            (host.settings(id), name, actions)
        };
        let mut rows: Vec<Row> = settings
            .into_iter()
            .filter_map(|(key, setting, value)| {
                plugin_row(kagan, id, &key, &setting, &value, window, cx)
            })
            .collect();
        for command in &actions {
            rows.push(action_row(command, cx));
        }
        if rows.is_empty() {
            return Vec::new();
        }
        vec![group(format!("plugin-{}", id.0), name, rows)]
    }
    fn action_row(command: &CommandContribution, cx: &Context<Kagan>) -> Row {
        let id = format!("plugin-action-{}/{}", command.plugin.0, command.id);
        let busy = PluginHost::try_global(cx)
            .is_some_and(|host| host.read(cx).command_running(&command.plugin, &command.id));
        let description = command
            .description
            .as_deref()
            .unwrap_or("Runs this plugin's command.");
        let mut button = crate::design::Button::secondary(id.clone(), "Run")
            .accessible_name(command.title.clone())
            .tooltip(description.to_owned())
            .on_click(crate::kagan::controls::dispatch(RunCommand::new(
                command.plugin.clone(),
                command.id.clone(),
            )));
        if busy {
            button = button.loading().disabled("Running…");
        }
        let note = if busy { "Running…" } else { description };
        row(&id, &command.title, note, button.into_any_element())
    }
    fn plugin_row(
        kagan: &Kagan,
        id: &PluginId,
        key: &str,
        setting: &Setting,
        value: &Value,
        window: &mut Window,
        cx: &mut Context<Kagan>,
    ) -> Option<Row> {
        let weak = cx.entity().downgrade();
        let scope = format!("{}/{key}", id.0);
        let fault = kagan
            .settings
            .drafts
            .fault
            .get(&scope)
            .map_or_default(|fault| fault.message.clone());
        let (title, note, control) = match setting {
            Setting::Boolean { title, .. } => {
                let on = value.as_bool().unwrap_or(false);
                let (plugin, setting_key, scope) = (id.clone(), key.to_owned(), scope.clone());
                let weak = weak.clone();
                (
                    title,
                    fault,
                    switch(
                        &format!("plugin-{scope}"),
                        title,
                        on,
                        window,
                        cx,
                        move |on, _, cx| {
                            save_value(
                                &weak,
                                scope.clone(),
                                plugin.clone(),
                                setting_key.clone(),
                                Change::Set(json!(on)),
                                cx,
                            );
                        },
                    ),
                )
            }
            Setting::String { title, .. } | Setting::Number { title, .. } => {
                let field = kagan.settings.drafts.text.get(&scope)?.field.clone();
                let (note, control) = string_control(title, &scope, &field, cx);
                (title, note, control)
            }
            Setting::Select { title, options, .. } => {
                let focus =
                    crate::design::tab_stop(window, cx, format!("setting-select-{scope}-focus"));
                (
                    title,
                    fault,
                    select_control(&weak, id, key, &scope, options, value, &focus),
                )
            }
            Setting::Folder { title } => {
                let shown = value.as_str().unwrap_or("Not chosen").to_owned();
                (
                    title,
                    fault,
                    folder_control(&weak, &scope, id, key, shown, window, cx),
                )
            }
            Setting::Project { title } => {
                let (hint, control) = project_control(&weak, id, key, &scope, value, cx);
                let note = if fault.is_empty() { hint } else { fault };
                (title, note, control)
            }
            Setting::Secret { title } => {
                let input = kagan.settings.drafts.secret.get(&scope)?.input.clone();
                let warning =
                    PluginHost::try_global(cx).and_then(|host| host.read(cx).secret_warning());
                let note = Some(fault).filter(|fault| !fault.is_empty()).or(warning);
                let control = secret_control(&weak, id, key, title, &input, !value.is_null(), cx);
                (title, note.unwrap_or_default(), control)
            }
            Setting::Provider { .. } => return None,
        };
        let mut entry = row(&scope, title, &note, control);
        entry.wide = matches!(
            setting,
            Setting::String {
                multiline: true,
                ..
            }
        );
        Some(entry)
    }
    impl Drafts {
        fn begin(
            &mut self,
            scope: String,
            plugin: PluginId,
            key: String,
            change: Change,
            baseline: Option<String>,
            cx: &mut Context<Kagan>,
        ) -> u64 {
            let life = live_setting(&plugin, &key, cx).and_then(|(life, _)| life);
            let lane = self.lane.entry(scope.clone()).or_insert_with(|| Lane {
                next: 0,
                plugin: plugin.clone(),
                key: key.clone(),
                flight: None,
                queued: None,
            });
            lane.plugin = plugin;
            lane.key = key;
            lane.next += 1;
            let save = Save {
                request: lane.next,
                life,
                baseline,
                change,
            };
            let request = save.request;
            if lane.flight.is_some() {
                lane.queued = Some(Save {
                    baseline: None,
                    ..save
                });
                cx.notify();
                return request;
            }
            self.launch(scope, save, cx);
            request
        }
        fn launch(&mut self, scope: String, mut save: Save, cx: &mut Context<Kagan>) {
            save.baseline = save.baseline.or_else(|| {
                self.text
                    .get(&scope)
                    .map(|kept| kept.field.read(cx).committed.clone())
            });
            let Some(lane) = self.lane.get_mut(&scope) else {
                return;
            };
            let request = save.request;
            let key = lane.key.clone();
            let op = match &save.change {
                Change::Set(value) => ConfigOp::Set {
                    key,
                    value: Some(value.clone()),
                },
                Change::Clear => ConfigOp::Clear { key },
            };
            let op = Op::Plugin(PluginOp::Config {
                id: lane.plugin.clone(),
                op,
                thread_id: None,
            });
            lane.flight = Some(save);
            let task = crate::kagan::dispatch::send(op, cx);
            cx.spawn(async move |this, cx| {
                let result = task.await;
                let _ = this.update(cx, |kagan, cx| {
                    kagan.settings.drafts.land(scope, request, result, cx);
                });
            })
            .detach();
        }
        fn land(
            &mut self,
            scope: String,
            request: u64,
            result: Result<OpResult, OpError>,
            cx: &mut Context<Kagan>,
        ) {
            let Some(lane) = self.lane.get_mut(&scope) else {
                return;
            };
            let Some(flight) = lane.flight.take_if(|flight| flight.request == request) else {
                return;
            };
            let queued = lane.queued.take();
            let (plugin, key) = (lane.plugin.clone(), lane.key.clone());
            let now = live_setting(&plugin, &key, cx);
            if same_life(flight.life, now.as_ref()) && queued.is_none() {
                self.apply(
                    &scope,
                    request,
                    flight.baseline.as_deref(),
                    match &flight.change {
                        Change::Set(value) => value,
                        Change::Clear => &Value::Null,
                    },
                    result,
                    cx,
                );
            } else if same_life(flight.life, now.as_ref()) {
                if result.is_ok() {
                    self.fault.remove(&scope);
                }
            } else {
                self.abandon(&scope, request, cx);
            }
            if let Some(queued) = queued
                && same_life(queued.life, live_setting(&plugin, &key, cx).as_ref())
            {
                self.launch(scope, queued, cx);
            }
            cx.notify();
        }
        fn apply(
            &mut self,
            scope: &str,
            request: u64,
            baseline: Option<&str>,
            value: &Value,
            result: Result<OpResult, OpError>,
            cx: &mut Context<Kagan>,
        ) {
            if let Some(field) = self.text.get(scope).map(|kept| kept.field.clone()) {
                let saved = result.is_ok();
                field.update(cx, |field, cx| {
                    field.finish(request, baseline, value, result, cx);
                });
                if saved {
                    self.fault.remove(scope);
                }
                return;
            }
            match result {
                Ok(_) => {
                    self.fault.remove(scope);
                }
                Err(error) => self.keep_fault(scope, error.to_string(), cx),
            }
        }
        fn keep_fault(&mut self, scope: &str, message: String, cx: &App) {
            let Some(lane) = self.lane.get(scope) else {
                return;
            };
            let plugin = lane.plugin.clone();
            let key = lane.key.clone();
            let Some((life, saved)) = live_setting(&plugin, &key, cx) else {
                return;
            };
            self.fault.insert(
                scope.to_owned(),
                Fault {
                    message,
                    life,
                    saved,
                },
            );
        }
        fn abandon(&mut self, scope: &str, request: u64, cx: &mut Context<Kagan>) {
            self.fault.remove(scope);
            let Some(field) = self.text.get(scope).map(|kept| kept.field.clone()) else {
                return;
            };
            field.update(cx, |field, cx| {
                if field.request == Some(request) {
                    field.drop_pending(cx);
                }
            });
        }
    }
    fn live_scopes(cx: &App) -> BTreeMap<String, (Option<u64>, Value)> {
        let Some(host) = PluginHost::try_global(cx) else {
            return BTreeMap::new();
        };
        let host = host.read(cx);
        host.status()
            .into_iter()
            .filter(|status| status.enabled)
            .flat_map(|status| {
                let id = status.id;
                let life = host.activation(&id);
                host.settings(&id)
                    .into_iter()
                    .map(move |(key, _, value)| (format!("{}/{key}", id.0), (life, value)))
            })
            .collect()
    }
    fn live_setting(id: &PluginId, key: &str, cx: &App) -> Option<(Option<u64>, Value)> {
        let host = PluginHost::try_global(cx)?;
        let host = host.read(cx);
        let (_, _, value) = host
            .settings(id)
            .into_iter()
            .find(|(name, _, _)| name == key)?;
        Some((host.activation(id), value))
    }
    fn same_life(started: Option<u64>, live: Option<&(Option<u64>, Value)>) -> bool {
        matches!(
            (started, live),
            (Some(before), Some((Some(now), _))) if before == *now
        )
    }
}
pub(super) mod project {
    use super::group_block;
    use super::row::{Group, Row, group, row};
    use crate::design::{PageClose, PageHeader};
    use crate::kagan::Kagan;
    use crate::kagan::controls::{choice_item, choice_trigger, program_key};
    use crate::kagan::rules::RulesEditor;
    use crate::kagan::screen::FocusReturn;
    use crate::kagan::screen::state::Center;
    use crate::kagan::settings::project::state::Page;
    use crate::kagan::variables::Variables;
    use crate::theme::{SpaceStep, TypeScale as _, space};
    use crate::ui_observe::UiObserveExt as _;
    use crate::ui_registry::Facts;
    use gpui::{
        AppContext as _, Context, DismissEvent, Entity, EventEmitter, FocusHandle,
        InteractiveElement as _, IntoElement, KeyBinding, ParentElement as _, Render, Role,
        ScrollHandle, SharedString, StatefulInteractiveElement as _, Styled as _, Window, actions,
        div, px,
    };
    use kg_domain::{Op, OpResult, Program, ProgramOp, ProjectId, ProjectOp};
    use kg_kit::component::menu::PopupMenu;
    use kg_kit::component::scroll::ScrollableElement as _;
    use kg_kit::component::{ActiveTheme as _, v_flex};
    actions!(project_settings, [Close]);
    const CONTEXT: &str = "ProjectSettings";
    pub(crate) fn bindings() -> Vec<KeyBinding> {
        vec![KeyBinding::new("escape", Close, Some(CONTEXT))]
    }
    impl EventEmitter<DismissEvent> for Page {}
    impl Page {
        pub(in crate::kagan) fn new(
            project: ProjectId,
            window: &mut Window,
            cx: &mut Context<Self>,
        ) -> Self {
            let scope = project.clone();
            let variables = cx.new(|cx| Variables::new(Some(scope.clone()), window, cx));
            let rules = cx.new(|cx| RulesEditor::new(Some(scope), window, cx));
            let mut page = Self {
                frame: crate::ui_observe::FrameBounds::default(),
                project,
                covered: None,
                name: SharedString::default(),
                program: None,
                programs: Vec::new(),
                programs_loaded: false,
                focus: cx.focus_handle(),
                close_focus: cx.focus_handle().tab_stop(true),
                variables,
                rules,
                scroll: ScrollHandle::new(),
                note: None,
                load: None,
                change: None,
            };
            page.reload(cx);
            page
        }
        pub(in crate::kagan) fn project(&self) -> &ProjectId {
            &self.project
        }
        pub(in crate::kagan) fn close_focus(&self) -> FocusHandle {
            self.close_focus.clone()
        }
        fn reload(&mut self, cx: &mut Context<Self>) {
            let op = Op::Project(ProjectOp::Get {
                id: self.project.clone(),
            });
            let project = crate::kagan::dispatch::send(op, cx);
            let op = Op::Program(ProgramOp::Discover {
                project_id: Some(self.project.clone()),
            });
            let programs = crate::kagan::dispatch::send(op, cx);
            self.load = Some(cx.spawn(async move |this, cx| {
                let project = project.await;
                let programs = programs.await;
                _ = this.update(cx, |this, cx| {
                    if let Ok(OpResult::Project(project)) = project {
                        this.name = project.name.into();
                        this.program = project.program;
                    }
                    if let Ok(OpResult::Programs(list)) = programs {
                        this.programs = list
                            .programs
                            .into_iter()
                            .filter(Program::installed)
                            .collect();
                        this.programs_loaded = true;
                    }
                    cx.notify();
                });
            }));
        }
        fn pick(&mut self, program: Option<String>, cx: &mut Context<Self>) {
            let op = Op::Project(ProjectOp::SetProgram {
                id: self.project.clone(),
                program: program.clone(),
            });
            let task = crate::kagan::dispatch::send(op, cx);
            self.change = Some(cx.spawn(async move |this, cx| {
                let result = task.await;
                _ = this.update(cx, |this, cx| {
                    match result {
                        Ok(_) => {
                            this.program = program;
                            this.note = None;
                        }
                        Err(error) => this.note = Some(error.to_string().into()),
                    }
                    cx.notify();
                });
            }));
        }
        fn program_label(&self) -> String {
            match &self.program {
                Some(stored) => self
                    .programs
                    .iter()
                    .find(|program| &program.command == stored)
                    .map_or_else(|| stored.clone(), |program| program.label.clone()),
                None => "First installed".to_owned(),
            }
        }
        fn program_row(&self, window: &mut Window, cx: &mut Context<Self>) -> Row {
            let label = self.program_label();
            let page = cx.entity().downgrade();
            let current = self.program.clone();
            let (picked, programs) = (current.clone(), self.programs.clone());
            let focus = crate::design::tab_stop(window, cx, "project-program-choice-focus");
            let choice = choice_trigger(
                &focus,
                "project-program-choice",
                label,
                move |menu, _, _| program_menu(menu, &page, picked.as_ref(), &programs),
            );
            let mut column = v_flex()
                .w_full()
                .items_end()
                .gap(px(crate::design::space(crate::design::SpaceStep::Sm, cx)))
                .child(choice);
            if let Some(stored) = current.filter(|stored| {
                self.programs_loaded && !self.programs.iter().any(|p| &p.command == stored)
            }) {
                let text = format!(
                    "{stored} is not a listed program, so the first installed program is used."
                );
                column = column.child(
                    div()
                        .id("project-program-missing")
                        .type_caption(cx)
                        .text_color(cx.theme().muted_foreground)
                        .ui_observe_as(Facts {
                            role: Role::Label,
                            ..Facts::button(text.clone())
                        })
                        .child(text),
                );
            }
            row(
                "project-program",
                "Program",
                "New threads in this project start with this program. Only installed programs are listed.",
                column.into_any_element(),
            )
        }
        fn groups(&self, window: &mut Window, cx: &mut Context<Self>) -> Vec<Group> {
            let variables = row(
                "project-variables",
                "Variables",
                "Only for this project. A value here wins over the same name set in General.",
                self.variables.clone().into_any_element(),
            );
            let mut rules = row(
                "project-rules",
                "Rules",
                "Text each agent is told when it starts in this project. It comes after the global rules.",
                self.rules.clone().into_any_element(),
            );
            rules.wide = true;
            vec![
                Group {
                    headed: true,
                    ..group(
                        "project-variables",
                        "Environment variables",
                        vec![variables],
                    )
                },
                Group {
                    headed: true,
                    ..group(
                        "project-program",
                        "Default program",
                        vec![self.program_row(window, cx)],
                    )
                },
                Group {
                    headed: true,
                    ..group("project-rules", "Agent rules", vec![rules])
                },
            ]
        }
    }
    pub(crate) fn marked_program(programs: &[Program], current: Option<&String>) -> Option<usize> {
        current.and_then(|stored| {
            programs
                .iter()
                .position(|program| &program.command == stored)
        })
    }
    fn program_menu(
        menu: PopupMenu,
        page: &gpui::WeakEntity<Page>,
        current: Option<&String>,
        programs: &[Program],
    ) -> PopupMenu {
        let marked = marked_program(programs, current);
        let menu =
            programs
                .iter()
                .enumerate()
                .fold(menu.scrollable(true), |menu, (index, program)| {
                    let item = choice_item(
                        format!("project-program-menu-{}", program_key(program)),
                        program.label.clone(),
                        marked == Some(index),
                    );
                    let pick = program.command.clone();
                    let page = page.clone();
                    menu.item(item.on_click(move |_, _, cx| {
                        _ = page.update(cx, |page, cx| page.pick(Some(pick.clone()), cx));
                    }))
                });
        let page = page.clone();
        menu.item(
            choice_item(
                "project-program-menu-first".to_owned(),
                "First installed".to_owned(),
                current.is_none(),
            )
            .on_click(move |_, _, cx| {
                _ = page.update(cx, |page, cx| page.pick(None, cx));
            }),
        )
    }
    impl Render for Page {
        fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
            let groups = self.groups(window, cx);
            let header = PageHeader::new("project-settings-title", "Project settings")
                .subtitle(self.name.clone())
                .close(PageClose::action(
                    "project-settings-close",
                    self.close_focus.clone(),
                    Close,
                ));
            let page = v_flex()
                .id("project-settings-scroll")
                .size_full()
                .items_center()
                .p(px(space(SpaceStep::Xl, cx)))
                .gap(px(space(SpaceStep::Xl, cx)))
                .track_scroll(&self.scroll)
                .overflow_y_scroll()
                .children(groups.into_iter().map(|group| {
                    div()
                        .w_full()
                        .max_w(px(crate::design::geometry::forms::SETTINGS_COLUMN_WIDTH))
                        .child(group_block(group, cx))
                }));
            let content = div()
                .relative()
                .flex_1()
                .min_w_0()
                .h_full()
                .child(page)
                .vertical_scrollbar(&self.scroll);
            let root = v_flex()
                .key_context(CONTEXT)
                .track_focus(&self.focus)
                .on_action(cx.listener(|_, _: &Close, _, cx| cx.emit(DismissEvent)))
                .size_full()
                .child(
                    div()
                        .px(px(space(SpaceStep::Xl, cx)))
                        .pt(px(space(SpaceStep::Xl, cx)))
                        .child(header),
                )
                .children(self.note.clone().map(|note| {
                    div()
                        .px(px(space(SpaceStep::Xl, cx)))
                        .type_caption(cx)
                        .text_color(cx.theme().danger)
                        .child(note)
                }))
                .child(content);
            crate::ui_observe::frame_scope(root, &self.frame)
        }
    }
    impl Kagan {
        pub(in crate::kagan) fn open_project_page(
            &mut self,
            project: ProjectId,
            window: &mut Window,
            cx: &mut Context<Self>,
        ) -> Entity<Page> {
            let already_project = matches!(self.screen.current(), Center::Project { .. });
            let covered = match self.screen.current() {
                Center::Settings => Some(Center::Settings),
                Center::Work(_) => None,
                Center::Project { .. } => match self.screen.lay_aside() {
                    Some(Center::Project { page, .. }) => {
                        page.update(cx, |page, _| page.covered.take())
                    }
                    _ => None,
                },
                _ => self.screen.lay_aside(),
            };
            if !already_project {
                self.screen.remember_center(window, cx);
            }
            let page = cx.new(|cx| Page::new(project, window, cx));
            let frame = self.frame.clone();
            page.update(cx, |page, _| {
                page.covered = covered;
                page.frame = frame;
            });
            let leave = cx.subscribe_in(&page, window, |this, _, _: &DismissEvent, window, cx| {
                this.leave_project_page(window, cx);
            });
            let focus = page.read(cx).focus.clone();
            self.open_center(
                Center::Project {
                    page: page.clone(),
                    _leave: leave,
                },
                window,
                cx,
            );
            window.focus(&focus, cx);
            cx.notify();
            page
        }
        pub(in crate::kagan) fn leave_project_page(
            &mut self,
            window: &mut Window,
            cx: &mut Context<Self>,
        ) {
            let covered = match self.screen.current() {
                Center::Project { page, .. } => page.update(cx, |page, _| page.covered.take()),
                _ => None,
            };
            let center = covered.unwrap_or_else(|| Center::Work(self.screen.shown().clone()));
            self.open_center(center, window, cx);
            self.return_focus(FocusReturn::Center, window, cx);
            cx.notify();
        }
    }
    pub(in crate::kagan) mod state {
        use crate::kagan::screen::state::Center;
        use crate::kagan::{rules::RulesEditor, variables::Variables};
        use crate::ui_observe::FrameBounds;
        use gpui::{Entity, FocusHandle, ScrollHandle, SharedString, Task};
        use kg_domain::{Program, ProjectId};
        pub(in crate::kagan) struct Page {
            pub(in crate::kagan) frame: FrameBounds,
            pub(in crate::kagan) project: ProjectId,
            pub(super) covered: Option<Center>,
            pub(super) name: SharedString,
            pub(super) program: Option<String>,
            pub(in crate::kagan) programs: Vec<Program>,
            pub(super) programs_loaded: bool,
            pub(in crate::kagan) focus: FocusHandle,
            pub(in crate::kagan) close_focus: FocusHandle,
            pub(super) variables: Entity<Variables>,
            pub(super) rules: Entity<RulesEditor>,
            pub(in crate::kagan) scroll: ScrollHandle,
            pub(in crate::kagan) note: Option<SharedString>,
            pub(in crate::kagan) load: Option<Task<()>>,
            pub(in crate::kagan) change: Option<Task<()>>,
        }
    }
    #[cfg(test)]
    mod tests;
}
mod row {
    use crate::kagan::controls::reported;
    use crate::kagan::dispatch;
    use crate::kagan::settings::nav::state::Category;
    use crate::kagan::settings::state::{ActivateItem, ITEM};
    use crate::ui_registry::Facts;
    use gpui::{
        AnyElement, App, ElementId, InteractiveElement as _, IntoElement, ParentElement as _, Role,
        SharedString, StatefulInteractiveElement as _, Styled as _, Window, div, px,
    };
    use kg_domain::Op;
    use kg_domain::PreferenceOp;
    use kg_kit::component::ActiveTheme as _;
    use serde_json::json;
    pub(super) struct Row {
        pub(super) id: SharedString,
        pub(super) title: SharedString,
        pub(super) note: SharedString,
        pub(super) keywords: SharedString,
        pub(super) note_content: Option<AnyElement>,
        pub(super) title_actions: Option<AnyElement>,
        pub(super) mark: Option<AnyElement>,
        pub(super) control: AnyElement,
        pub(super) line: Line,
        pub(super) trailing: Option<AnyElement>,
        pub(super) title_tip: Option<SharedString>,
        pub(super) wide: bool,
        pub(super) alias: Option<&'static str>,
        pub(super) bare: bool,
        pub(super) marked: bool,
    }
    #[derive(Clone, Copy, PartialEq, Eq)]
    pub(super) enum Line {
        Text,
        Key,
    }
    impl Row {
        pub(super) fn matches(&self, query: &str) -> bool {
            [&self.title, &self.note, &self.keywords]
                .iter()
                .any(|text| text.to_lowercase().contains(query))
        }
    }
    pub(super) struct Group {
        pub(super) key: SharedString,
        pub(super) title: SharedString,
        pub(super) rows: Vec<Row>,
        pub(super) headed: bool,
        pub(super) anchored: bool,
        pub(super) section: Category,
    }
    pub(super) fn row(id: &str, title: &str, note: &str, control: AnyElement) -> Row {
        Row {
            id: SharedString::from(format!("setting-row-{id}")),
            title: title.to_owned().into(),
            note: note.to_owned().into(),
            keywords: SharedString::default(),
            note_content: None,
            title_actions: None,
            mark: None,
            control,
            line: Line::Text,
            trailing: None,
            title_tip: None,
            wide: false,
            alias: None,
            bare: false,
            marked: false,
        }
    }
    pub(super) fn group(
        key: impl Into<SharedString>,
        title: impl Into<SharedString>,
        rows: Vec<Row>,
    ) -> Group {
        Group {
            key: key.into(),
            title: title.into(),
            rows,
            headed: false,
            anchored: false,
            section: Category::default(),
        }
    }
    pub(super) fn switch(
        id: &str,
        title: &str,
        on: bool,
        window: &mut Window,
        cx: &mut App,
        set: impl Fn(bool, &mut Window, &mut App) + 'static,
    ) -> AnyElement {
        let focus = crate::design::tab_stop(window, cx, format!("{id}-switch-focus"));
        let ring = crate::design::FOCUS_WIDTH;
        let ring_color = cx.theme().ring;
        let set = std::rc::Rc::new(set);
        let clicked = set.clone();
        reported(
            id.to_owned(),
            Facts {
                role: Role::Switch,
                value: Some(if on { "on" } else { "off" }.into()),
                focus: Some(focus.clone()),
                ..Facts::button(title)
            },
            div()
                .id(ElementId::Name(format!("{id}-switch-frame").into()))
                .track_focus(&focus)
                .p(px(ring))
                .m(px(-ring))
                .border(px(crate::design::FOCUS_WIDTH))
                .border_color(cx.theme().transparent)
                .rounded_full()
                .focus_visible(move |frame| frame.border_color(ring_color))
                .role(Role::Switch)
                .aria_label(title)
                .key_context(ITEM)
                .on_action(move |_: &ActivateItem, window, cx| set(!on, window, cx))
                .on_click(move |_, window, cx| clicked(!on, window, cx))
                .child(crate::design::popover::switch(
                    if on {
                        crate::design::popover::Switch::On
                    } else {
                        crate::design::popover::Switch::Off
                    },
                    cx,
                )),
        )
        .into_any_element()
    }
    pub(super) fn save(op: Op, cx: &mut App) {
        dispatch::logged(op, cx);
    }
    pub(super) fn set_flag(key: &str, on: bool, cx: &mut App) {
        save(
            Op::Preference(PreferenceOp::Set {
                key: key.into(),
                value: json!(on),
            }),
            cx,
        );
    }
}
pub(super) mod state {
    use crate::kagan::screen::state::Center;
    use crate::kagan::settings::nav::state::Category;
    #[cfg(feature = "desktop")]
    use crate::kagan::settings::plugins::state::Drafts;
    use crate::kagan::{rules::RulesEditor, variables::Variables};
    use gpui::actions;
    use gpui::{Entity, FocusHandle, ScrollHandle, SharedString, Subscription, Task};
    use kg_domain::NotifyLevel;
    use kg_kit::component::input::InputState;
    use std::path::PathBuf;
    #[expect(
        clippy::struct_excessive_bools,
        reason = "each flag is an independent settings row or a read marker"
    )]
    pub(in crate::kagan) struct Prefs {
        pub(in crate::kagan) agent_integration: bool,
        pub(in crate::kagan) confirm_archive: bool,
        pub(in crate::kagan) notify: NotifyLevel,
        pub(in crate::kagan) plugin_status: bool,
        pub(in crate::kagan) update_check: bool,
        pub(in crate::kagan) copy_on_select: bool,
        pub(in crate::kagan) links_in_tab: bool,
        pub(in crate::kagan) chat_links_in_browser: bool,
        pub(in crate::kagan) setup_guide: Option<bool>,
        pub(in crate::kagan) delete_archived: bool,
        pub(in crate::kagan) agent_ready: Option<bool>,
        pub(in crate::kagan) kg_check: Option<Check>,
        pub(in crate::kagan) loaded: bool,
    }
    #[derive(Default)]
    pub(in crate::kagan) struct ShortcutFilter {
        pub(in crate::kagan) changed: bool,
    }
    pub(in crate::kagan) struct SettingsState {
        pub(in crate::kagan) scroll: ScrollHandle,
        pub(in crate::kagan) marked: Option<SharedString>,
        pub(in crate::kagan) approvals: usize,
        #[cfg(feature = "desktop")]
        pub(in crate::kagan) drafts: Drafts,
        pub(in crate::kagan) keyboard: Recorder,
        pub(super) section: Category,
        pub(in crate::kagan) covered: Option<Center>,
        pub(in crate::kagan) cursor: usize,
        pub(in crate::kagan) query: Entity<InputState>,
        pub(super) _query_watch: Subscription,
        pub(in crate::kagan) shortcuts: Entity<InputState>,
        pub(in crate::kagan) shortcuts_filter: Entity<ShortcutFilter>,
        pub(super) _shortcuts_watch: [Subscription; 2],
        pub(in crate::kagan) list: FocusHandle,
        pub(in crate::kagan) page: FocusHandle,
        pub(in crate::kagan) branch_prefix: Entity<InputState>,
        pub(super) _branch_watch: Subscription,
        pub(in crate::kagan) archive_days: Entity<InputState>,
        pub(super) _archive_days_watch: Subscription,
        pub(in crate::kagan) ui_font: Entity<FontSelect>,
        pub(in crate::kagan) terminal_font: Entity<FontSelect>,
        pub(super) _font_watch: [Subscription; 2],
        pub(in crate::kagan) variables: Entity<Variables>,
        pub(in crate::kagan) rules: Entity<RulesEditor>,
        pub(super) kg_lookup: Option<Task<()>>,
        pub(super) prefs_load: Option<Task<()>>,
        pub(super) prefs_loading: bool,
        pub(super) prefs_reload: bool,
    }
    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    pub(in crate::kagan) enum PathCheck {
        OnPath,
        Missing,
        Unknown,
    }
    #[derive(Clone, Debug, PartialEq, Eq)]
    pub(in crate::kagan) enum Located {
        Beside(PathBuf),
        AppImage,
        Nowhere,
    }
    #[derive(Clone, Debug, PartialEq, Eq)]
    pub(in crate::kagan) struct Check {
        pub(in crate::kagan) path: PathCheck,
        pub(in crate::kagan) located: Located,
    }
    #[derive(Default)]
    pub(in crate::kagan) struct FontSelect {
        pub(super) selected: String,
    }
    #[derive(Default)]
    pub(in crate::kagan) struct Recorder {
        pub(in crate::kagan::settings) recording: Option<(String, Subscription)>,
        pub(in crate::kagan::settings) first: Option<String>,
        pub(in crate::kagan::settings) epoch: u64,
        pub(in crate::kagan::settings) fault: Option<(String, String)>,
        pub(in crate::kagan::settings) replace: Option<(String, String, String)>,
        pub(in crate::kagan::settings) freed: Option<(String, String)>,
    }
    actions!(
        settings,
        [
            CloseSettings,
            EscapeSettings,
            ActivateItem,
            NextItem,
            PreviousItem,
            OpenSection,
            NextControl,
            PreviousControl
        ]
    );
    pub(in crate::kagan) const ITEM: &str = "SettingsItem";
    pub(super) const CONTEXT_SECTIONS: &str = "SettingsSections";
}
#[cfg(feature = "desktop")]
mod suggested {
    use super::Kagan;
    use super::row::{Group, Row, group as row_group, row};
    use crate::design::{self, SpaceScale as _};
    use crate::theme::{SpaceStep, TypeScale as _, space};
    use gpui::{
        AnyElement, App, Context, IntoElement as _, ParentElement as _, Styled as _, div, px,
    };
    use kg_kit::component::{ActiveTheme as _, h_flex};
    use kg_plugins::PluginHost;
    use serde::Deserialize;
    use std::sync::OnceLock;
    #[derive(Deserialize)]
    pub(super) struct Suggested {
        pub(super) id: String,
        pub(super) name: String,
        pub(super) description: String,
        pub(super) source: String,
        #[serde(default)]
        pub(super) plugin: Option<String>,
        pub(super) kagan: String,
    }
    #[derive(Deserialize)]
    struct Shipped {
        plugins: Vec<Suggested>,
    }
    pub(super) fn list() -> &'static [Suggested] {
        static LIST: OnceLock<Vec<Suggested>> = OnceLock::new();
        LIST.get_or_init(|| {
            serde_json::from_str::<Shipped>(include_str!("settings/suggested_plugins.json"))
                .map_or_default(|shipped| shipped.plugins)
        })
    }
    #[derive(Debug, PartialEq, Eq)]
    pub(super) enum Install {
        Ready,
        Needs(String),
    }
    pub(super) fn install_state(minimum: &str, running: &str) -> Install {
        match kg_plugins::kagan_at_least(minimum, running) {
            Some(true) => Install::Ready,
            _ => Install::Needs(minimum.to_owned()),
        }
    }
    pub(super) fn group(cx: &mut Context<Kagan>) -> Option<Group> {
        let host = PluginHost::try_global(cx)?;
        let host = host.read(cx);
        let installed: Vec<String> = host
            .status()
            .iter()
            .map(|status| status.id.to_string())
            .collect();
        let rows: Vec<Row> = list()
            .iter()
            .filter(|suggested| !installed.contains(&suggested.id))
            .map(|suggested| {
                let state = install_state(&suggested.kagan, kg_plugins::KAGAN_VERSION);
                Row {
                    mark: Some(plugin_mark(cx)),
                    ..row(
                        &suggested.id,
                        &suggested.name,
                        &suggested.description,
                        install_control(suggested, &state, cx),
                    )
                }
            })
            .collect();
        if rows.is_empty() {
            return None;
        }
        Some(row_group("suggested", "Suggested plugins", rows))
    }
    pub(in crate::kagan) fn plugin_mark(cx: &App) -> AnyElement {
        let size = px(space(SpaceStep::Lg, cx));
        div()
            .w(size)
            .h(size)
            .text_color(cx.theme().muted_foreground)
            .child(kg_kit::component::Icon::new(kg_kit::icons::IconName::Puzzle).size(size))
            .into_any_element()
    }
    fn install_control(
        suggested: &Suggested,
        state: &Install,
        cx: &mut Context<Kagan>,
    ) -> AnyElement {
        let source = suggested.source.clone();
        let plugin = suggested.plugin.clone();
        let mut button =
            design::Button::quiet(format!("suggested-install-{}", suggested.id), "Install")
                .on_click(cx.listener(move |this, _, _, cx| {
                    crate::kagan::person::with_person_action(|action| {
                        this.install_source(source.clone(), plugin.clone(), action, cx);
                    });
                }));
        if let Install::Needs(minimum) = state {
            button = button.disabled(format!("Needs kagan {minimum} or later"));
        }
        let mut line = h_flex().gap_sm(cx).items_center();
        if let Install::Needs(minimum) = state {
            line = line.child(
                div()
                    .type_caption(cx)
                    .text_color(cx.theme().muted_foreground)
                    .child(format!("Needs kagan {minimum} or later")),
            );
        }
        line.child(button).into_any_element()
    }
    #[cfg(test)]
    mod tests {
        use super::{Install, Suggested, install_state, list};
        #[test]
        fn a_suggested_plugin_may_name_a_subfolder_to_install() {
            let omitted: Suggested = serde_json::from_str(
                r#"{
                "id": "dev.kagan.kanban",
                "name": "Kanban",
                "description": "A ticket board over kagan threads.",
                "source": "git:https://github.com/kagan-sh/plugins@v1",
                "kagan": "0.27.0"
            }"#,
            )
            .unwrap();
            assert_eq!(omitted.plugin, None);
            let set: Suggested = serde_json::from_str(
                r#"{
                "id": "dev.kagan.kanban",
                "name": "Kanban",
                "description": "A ticket board over kagan threads.",
                "source": "git:https://github.com/kagan-sh/plugins@v1",
                "plugin": "plugins/kanban",
                "kagan": "0.27.0"
            }"#,
            )
            .unwrap();
            assert_eq!(set.plugin.as_deref(), Some("plugins/kanban"));
        }
        #[test]
        fn a_build_that_meets_the_minimum_can_install() {
            assert_eq!(install_state("0.1.3", "0.9.0"), Install::Ready);
            assert_eq!(install_state("0.1.3", "0.1.3"), Install::Ready);
        }
        #[test]
        fn a_build_below_the_minimum_shows_what_it_needs() {
            assert_eq!(
                install_state("0.1.3", "0.1.0"),
                Install::Needs("0.1.3".into())
            );
        }
        #[test]
        fn the_shipped_list_has_six_plugins_with_readable_minimums() {
            let plugins = list();
            assert_eq!(plugins.len(), 6);
            for plugin in plugins {
                assert!(plugin.id.starts_with("dev.kagan."), "{}", plugin.id);
                assert!(
                    kg_plugins::kagan_at_least(&plugin.kagan, "0.0.0").is_some(),
                    "{}: {}",
                    plugin.id,
                    plugin.kagan
                );
                assert_eq!(
                    kg_plugins::kagan_at_least("0.27.0", &plugin.kagan),
                    Some(true),
                    "{} needs kagan {} or later, newer than 0.27.0",
                    plugin.id,
                    plugin.kagan
                );
            }
        }
        #[test]
        fn every_pin_is_a_full_commit_or_a_release_tag() {
            for plugin in list() {
                let (address, pin) = plugin
                    .source
                    .rsplit_once('@')
                    .unwrap_or_else(|| panic!("{}: no pin", plugin.id));
                assert!(
                    address.starts_with("git:https://github.com/kagan-sh/"),
                    "{}",
                    plugin.source
                );
                assert!(
                    is_commit(pin) || is_release_tag(pin),
                    "{}: {pin}",
                    plugin.id
                );
            }
        }
        fn is_commit(pin: &str) -> bool {
            pin.len() == 40 && pin.bytes().all(|byte| byte.is_ascii_hexdigit())
        }
        fn is_release_tag(pin: &str) -> bool {
            let Some(version) = pin.strip_prefix('v') else {
                return false;
            };
            let parts: Vec<&str> = version.split('.').collect();
            parts.len() == 3
                && parts
                    .iter()
                    .all(|part| !part.is_empty() && part.bytes().all(|byte| byte.is_ascii_digit()))
        }
    }
}
mod updates {
    use super::Kagan;
    use super::row::{Group, group as row_group, row, save, switch};
    use crate::design;
    use crate::updater::Updater;
    use gpui::{App, IntoElement, ParentElement as _, Styled as _, Window, px};
    use kg_domain::{InstallKind, Op, PreferenceOp, UpdateState};
    use kg_kit::component::{h_flex, v_flex};
    use serde_json::json;
    fn install_line(kind: InstallKind) -> &'static str {
        match kind {
            InstallKind::Homebrew => "Installed with Homebrew.",
            InstallKind::Other => "Built from source.",
            InstallKind::App | InstallKind::Installer | InstallKind::AppImage => {
                "Installed from the installer."
            }
        }
    }
    pub(super) fn group(kagan: &Kagan, window: &mut Window, cx: &mut App) -> Group {
        let automatic = kagan.prefs.read(cx).update_check;
        let updater = Updater::global(cx).read(cx);
        let status = match updater.state() {
            UpdateState::Unchecked => "Not checked yet.".to_owned(),
            UpdateState::Checking => "Checking…".to_owned(),
            UpdateState::Current => "This is the newest version.".to_owned(),
            UpdateState::Available { version, .. } => format!("kagan {version} is available."),
            UpdateState::Failed { reason } => format!("Could not check: {reason}"),
            UpdateState::Downloading { .. } | UpdateState::Ready { .. } => {
                crate::kagan::update::progress_sentence(&updater.state()).unwrap_or_default()
            }
        };
        let state = v_flex()
            .child(install_line(updater.kind()))
            .child(status)
            .into_any_element();
        let busy = matches!(
            updater.state(),
            UpdateState::Checking | UpdateState::Downloading { .. }
        );
        let mut check = design::Button::secondary("update-check-now", "Check now")
            .on_click(|_, _, cx| crate::kagan::update::check(cx));
        if busy {
            check = check.disabled("Checking for updates");
        }
        let mut actions = h_flex()
            .items_center()
            .gap(px(design::space(design::SpaceStep::Sm, cx)))
            .child(check);
        if matches!(
            updater.state(),
            UpdateState::Available { .. } | UpdateState::Ready { .. }
        ) {
            actions = actions.child(
                design::Button::primary("update-open", "Review update…")
                    .on_click(|_, window, cx| crate::kagan::update::open_update(window, cx)),
            );
        }
        let mut group = row_group(
            "this-copy",
            "This copy",
            vec![
                super::row::Row {
                    note_content: Some(state),
                    ..row(
                        "update-version",
                        &format!("Version {}", updater.version()),
                        install_line(updater.kind()),
                        actions.into_any_element(),
                    )
                },
                row(
                    "update-check",
                    "Check automatically",
                    "Off by default. On, kagan asks GitHub for the newest release at launch and once a day. Check now always works.",
                    switch(
                        "update-check",
                        "Check automatically",
                        automatic,
                        window,
                        cx,
                        |on, _, cx| {
                            save(
                                Op::Preference(PreferenceOp::Set {
                                    key: kg_domain::prefs::UPDATE_CHECK.into(),
                                    value: json!(on),
                                }),
                                cx,
                            );
                        },
                    ),
                ),
            ],
        );
        group.headed = true;
        group
    }
}

use gpui::{
    AnyElement, App, AppContext as _, Context, Entity, Focusable as _, InteractiveElement as _,
    IntoElement, KeyBinding, ParentElement as _, ScrollHandle, StatefulInteractiveElement as _,
    Styled as _, Subscription, Window, div, px,
};
use kg_core::Approval;
use kg_domain::{NotifyLevel, PluginId};
use kg_kit::component::input::{InputEvent, InputState};
use kg_kit::component::scroll::ScrollableElement as _;
use kg_kit::component::{ActiveTheme as _, h_flex, v_flex};

use super::Kagan;
use super::question;
use super::rules::RulesEditor;
use super::variables::Variables;
use crate::ui_observe::UiObserveExt as _;

use crate::kagan::settings::nav::state::Category;
#[cfg(feature = "desktop")]
pub(super) use crate::kagan::settings::plugins::state::Drafts;
pub(super) use keyboard::Recorder;
#[cfg(feature = "desktop")]
pub(super) use keyboard::plugin_commands;
use render::group_block;

pub(super) const CONTEXT: &str = "KaganSettings";

pub(crate) fn bindings() -> Vec<KeyBinding> {
    vec![
        KeyBinding::new("escape", EscapeSettings, Some(CONTEXT)),
        KeyBinding::new("enter", ActivateItem, Some(ITEM)),
        KeyBinding::new("space", ActivateItem, Some(ITEM)),
        KeyBinding::new("down", NextItem, Some(ITEM)),
        KeyBinding::new("up", PreviousItem, Some(ITEM)),
        KeyBinding::new("enter", OpenSection, Some(CONTEXT_SECTIONS)),
        // Settings is a page: Tab walks it and never leaves it for the window's chrome.
        KeyBinding::new("tab", NextControl, Some(CONTEXT)),
        KeyBinding::new("shift-tab", PreviousControl, Some(CONTEXT)),
    ]
}

impl SettingsState {
    pub(super) fn new(window: &mut Window, cx: &mut Context<Kagan>) -> Self {
        let query = cx.new(|cx| InputState::new(window, cx).placeholder("Search settings"));
        // A new query starts at the first result; an empty one puts the cursor back on the section.
        let watch = cx.subscribe(&query, |this, query, event: &InputEvent, cx| {
            if matches!(event, InputEvent::Change) {
                this.settings.marked = None;
                this.settings.cursor = if query.read(cx).value().trim().is_empty() {
                    nav::section_position(&this.settings.section, cx)
                } else {
                    0
                };
                cx.notify();
            }
        });
        let shortcuts = cx.new(|cx| InputState::new(window, cx).placeholder("Search shortcuts"));
        let shortcuts_watch = cx.subscribe(&shortcuts, |_, _, event: &InputEvent, cx| {
            if matches!(event, InputEvent::Change) {
                cx.notify();
            }
        });
        let filter = cx.new(|_| ShortcutFilter::default());
        let filter_watch = cx.observe(&filter, |_, _, cx| cx.notify());
        // Each is saved on Enter or when the field loses focus; a bad value stays unsaved and
        // the days row's note says what it takes.
        let (branch_prefix, branch_watch) = saved_field("feat/", window, cx, |text, cx| {
            if kg_domain::prefs::valid_branch_prefix(text) {
                super::layout::save(kg_domain::prefs::BRANCH_PREFIX, text.to_owned(), cx);
            }
        });
        let (archive_days, archive_days_watch) = saved_field("30", window, cx, |text, cx| {
            if let Some(days) = text
                .parse::<u64>()
                .ok()
                .and_then(kg_domain::prefs::delete_archived_days)
            {
                super::layout::save(kg_domain::prefs::DELETE_ARCHIVED_DAYS, days, cx);
            }
        });
        let variables = cx.new(|cx| Variables::new(None, window, cx));
        let rules = cx.new(|cx| RulesEditor::new(None, window, cx));
        let ui_font = cx.new(|_| FontSelect::default());
        let terminal_font = cx.new(|_| FontSelect::default());
        let font_watch = [
            cx.observe(&ui_font, |_, _, cx| cx.notify()),
            cx.observe(&terminal_font, |_, _, cx| cx.notify()),
        ];
        Self {
            variables,
            scroll: ScrollHandle::new(),
            approvals: 0,
            #[cfg(feature = "desktop")]
            drafts: Drafts::default(),
            keyboard: Recorder::default(),
            section: Category::default(),
            covered: None,
            marked: None,
            cursor: 0,
            query,
            _query_watch: watch,
            shortcuts,
            shortcuts_filter: filter,
            _shortcuts_watch: [shortcuts_watch, filter_watch],
            list: cx.focus_handle().tab_stop(true),
            page: cx.focus_handle(),
            branch_prefix,
            _branch_watch: branch_watch,
            archive_days,
            _archive_days_watch: archive_days_watch,
            ui_font,
            terminal_font,
            _font_watch: font_watch,
            rules,
            kg_lookup: None,
            prefs_load: None,
            prefs_loading: false,
            prefs_reload: false,
        }
    }
}

fn saved_field(
    placeholder: &'static str,
    window: &mut Window,
    cx: &mut Context<Kagan>,
    save: impl Fn(&str, &mut Context<Kagan>) + 'static,
) -> (Entity<InputState>, Subscription) {
    let input = cx.new(|cx| InputState::new(window, cx).placeholder(placeholder));
    let watch = cx.subscribe_in(
        &input,
        window,
        move |_, input, event: &InputEvent, _, cx| {
            if matches!(event, InputEvent::PressEnter { .. } | InputEvent::Blur) {
                save(input.read(cx).value().trim(), cx);
            }
            if matches!(event, InputEvent::Change) {
                cx.notify();
            }
        },
    );
    (input, watch)
}

pub(super) fn state(cx: &mut App) -> Entity<Prefs> {
    cx.new(|_| Prefs {
        agent_integration: true,
        confirm_archive: false,
        notify: NotifyLevel::default(),
        plugin_status: true,
        update_check: false,
        copy_on_select: true,
        links_in_tab: false,
        chat_links_in_browser: kg_domain::prefs::CHAT_LINKS_BROWSER_DEFAULT,
        setup_guide: None,
        delete_archived: false,
        agent_ready: None,
        kg_check: None,
        loaded: false,
    })
}

pub(super) fn watch(prefs: &Entity<Prefs>, cx: &mut Context<Kagan>) -> [Subscription; 4] {
    let presets = super::layout::presets::entity(cx);
    [
        cx.observe(&Updater::global(cx), |_, _, cx| cx.notify()),
        cx.observe(prefs, |_, _, cx| cx.notify()),
        cx.observe(&ThemeState::global(cx), |_, _, cx| cx.notify()),
        cx.observe(&presets, |_, _, cx| cx.notify()),
    ]
}

impl Kagan {
    pub(super) fn load_settings(&mut self, cx: &mut Context<Self>) {
        Self::load_layout(cx);
        self.load_prefs(cx);
        self.load_terminal_size(cx);
    }

    // Looks for kg on the login PATH and beside kagan. Runs off the main thread, and gives up after a few seconds.
    pub(super) fn load_kg_on_path(&mut self, cx: &mut Context<Self>) {
        let prefs = self.prefs.clone();
        let appimage = std::env::var_os("APPIMAGE").is_some();
        self.settings.kg_lookup = Some(cx.spawn(async move |_, cx| {
            let check = cx
                .background_executor()
                .spawn(async move { command::probe(appimage) })
                .await;
            prefs.update(cx, |prefs, cx| {
                prefs.kg_check = Some(check);
                cx.notify();
            });
        }));
    }

    pub(super) fn load_prefs(&mut self, cx: &mut Context<Self>) {
        if self.settings.prefs_loading {
            self.settings.prefs_reload = true;
            return;
        }
        self.settings.prefs_loading = true;
        let agent = super::layout::read::<bool>(kg_domain::prefs::AGENT_INTEGRATION, cx);
        let notify = super::layout::read::<NotifyLevel>(kg_domain::prefs::NOTIFY, cx);
        let plugin_status = super::layout::read::<bool>(kg_domain::prefs::PLUGIN_STATUS, cx);
        let update = super::layout::read::<bool>(kg_domain::prefs::UPDATE_CHECK, cx);
        let confirm = super::layout::read::<bool>(kg_domain::prefs::CONFIRM_ARCHIVE, cx);
        let branch = super::layout::read::<String>(kg_domain::prefs::BRANCH_PREFIX, cx);
        let delete_archived = super::layout::read::<bool>(kg_domain::prefs::DELETE_ARCHIVED, cx);
        let archive_days = super::layout::read::<u32>(kg_domain::prefs::DELETE_ARCHIVED_DAYS, cx);
        let ui_name = super::layout::read::<String>(kg_domain::prefs::FONT_UI, cx);
        let terminal_name = super::layout::read::<String>(kg_domain::prefs::FONT_TERMINAL, cx);
        let ui_font = self.settings.ui_font.clone();
        let terminal_font = self.settings.terminal_font.clone();
        let copy = super::layout::read::<bool>(kg_domain::prefs::TERMINAL_COPY_ON_SELECT, cx);
        let links = super::layout::read::<bool>(kg_domain::prefs::TERMINAL_LINKS_BROWSER, cx);
        let chat_links = super::layout::read::<bool>(kg_domain::prefs::CHAT_LINKS_BROWSER, cx);
        let branch_input = self.settings.branch_prefix.clone();
        let archive_days_input = self.settings.archive_days.clone();
        let window = self.window;
        let setup = super::layout::read::<bool>(kg_domain::prefs::SETUP_GUIDE, cx);
        let list_order = super::layout::read::<String>(kg_domain::prefs::SIDEBAR_ORDER, cx);
        let hide_empty =
            super::layout::read::<bool>(kg_domain::prefs::SIDEBAR_HIDE_EMPTY_PROJECTS, cx);
        let unread = super::layout::read::<bool>(kg_domain::prefs::SIDEBAR_UNREAD_FIRST, cx);
        let hidden_rail = super::layout::read::<Vec<PluginId>>(kg_domain::prefs::RAIL_HIDDEN, cx);
        let sidebar = self.sidebar.clone();
        let kagan = cx.weak_entity();
        let prefs = self.prefs.clone();
        self.settings.prefs_load = Some(cx.spawn(async move |this, cx| {
            let list_order = list_order.await.ok().flatten();
            let hide_empty_projects = hide_empty.await.ok().flatten().unwrap_or(false);
            let unread_first = unread.await.ok().flatten().unwrap_or(false);
            let hidden_rail = hidden_rail.await.ok().flatten().unwrap_or_default();
            sidebar.update(cx, |sidebar, cx| {
                sidebar.apply_options(list_order.as_deref(), hide_empty_projects, unread_first, cx);
                sidebar.apply_hidden_rail(hidden_rail, cx);
            });
            let branch_prefix = branch.await.ok().flatten().unwrap_or_default();
            let delete_archived = delete_archived.await.ok().flatten().unwrap_or(false);
            let archive_days = archive_days
                .await
                .ok()
                .flatten()
                .unwrap_or(kg_domain::prefs::DELETE_ARCHIVED_DAYS_DEFAULT);
            let ui_name = ui_name.await.ok().flatten().unwrap_or_default();
            let terminal_name = terminal_name.await.ok().flatten().unwrap_or_default();
            let inputs = (&branch_input, &archive_days_input, &ui_font, &terminal_font);
            let values = (branch_prefix, archive_days, ui_name, terminal_name);
            _ = cx.update_window(window, move |_, window, cx| {
                sync_pref_inputs(inputs, values, window, cx);
            });
            let on = agent.await.ok().flatten().unwrap_or(true);
            let notifications = notify.await.ok().flatten().unwrap_or_default();
            let status = plugin_status.await.ok().flatten().unwrap_or(true);
            let update_check = update.await.ok().flatten().unwrap_or(false);
            let confirm_archive = confirm.await.ok().flatten().unwrap_or(true);
            let copy_on_select = copy.await.ok().flatten().unwrap_or(true);
            let links_in_tab = links.await.ok().flatten().unwrap_or(false);
            let chat_links_in_browser = chat_links
                .await
                .ok()
                .flatten()
                .unwrap_or(kg_domain::prefs::CHAT_LINKS_BROWSER_DEFAULT);
            let setup_guide = setup.await.ok().flatten();
            prefs.update(cx, |prefs, cx| {
                prefs.confirm_archive = confirm_archive;
                prefs.agent_integration = on;
                prefs.notify = notifications;
                prefs.plugin_status = status;
                prefs.update_check = update_check;
                prefs.copy_on_select = copy_on_select;
                prefs.links_in_tab = links_in_tab;
                prefs.chat_links_in_browser = chat_links_in_browser;
                prefs.setup_guide = setup_guide;
                prefs.delete_archived = delete_archived;
                prefs.loaded = true;
                cx.notify();
            });
            _ = kagan.update(cx, Kagan::settle_setup_guide);
            let again = this
                .update(cx, |this, _| {
                    this.settings.prefs_loading = false;
                    std::mem::take(&mut this.settings.prefs_reload)
                })
                .unwrap_or(false);
            if again {
                _ = this.update(cx, Kagan::load_prefs);
            }
        }));
    }
}

fn sync_pref_inputs(
    inputs: (
        &Entity<InputState>,
        &Entity<InputState>,
        &Entity<FontSelect>,
        &Entity<FontSelect>,
    ),
    values: (String, u32, String, String),
    window: &mut Window,
    cx: &mut App,
) {
    let (branch_input, archive_days_input, ui_font, terminal_font) = inputs;
    let (branch_prefix, archive_days, ui_name, terminal_name) = values;
    if !branch_input.focus_handle(cx).is_focused(window)
        && branch_input.read(cx).value() != branch_prefix
    {
        branch_input.update(cx, |state, cx| {
            state.set_value(branch_prefix, window, cx);
        });
    }
    let days = archive_days.to_string();
    if !archive_days_input.focus_handle(cx).is_focused(window)
        && archive_days_input.read(cx).value() != days
    {
        archive_days_input.update(cx, |state, cx| {
            state.set_value(days, window, cx);
        });
    }
    ui_font.update(cx, |state, cx| {
        state.set_selected(&ui_name);
        cx.notify();
    });
    terminal_font.update(cx, |state, cx| {
        state.set_selected(&terminal_name);
        cx.notify();
    });
}

pub(super) fn main(kagan: &Kagan, window: &mut Window, cx: &mut Context<Kagan>) -> AnyElement {
    let searching = !kagan.settings.query.read(cx).value().trim().is_empty();
    let mut groups = if searching {
        pages::groups(kagan, window, cx)
    } else {
        let section = nav::shown(&kagan.settings.section, cx);
        pages::groups_for(&section, kagan, window, cx)
    };
    let entries = nav::entries(kagan, &groups, cx);
    if let Some(marked) = &kagan.settings.marked {
        for row in groups.iter_mut().flat_map(|group| group.rows.iter_mut()) {
            row.marked = row.id == *marked;
        }
    }
    let sidebar = nav::sidebar(kagan, &entries, window, cx);
    let approvals: Vec<Approval> = crate::HostClient::global(cx).approvals(cx);
    let weak = cx.weak_entity();
    let cards: Vec<AnyElement> = approvals
        .iter()
        .map(|approval| {
            question::card(question::standalone(approval), &weak, window, cx).into_any_element()
        })
        .collect();
    // Questions is the first child only while a question waits; a new approval scrolls to the top.
    let mut items = Vec::new();
    if !cards.is_empty() {
        items.push(
            v_flex()
                .gap(px(space(SpaceStep::Sm, cx)))
                .child("Questions")
                .children(cards)
                .into_any_element(),
        );
    }
    let section = nav::preview(kagan, &entries, cx);
    items.push(settings_section_heading(&section, window, cx));
    if section == Category::Keyboard {
        items.push(keyboard::tools(kagan, window, cx));
    }
    items.extend(
        groups
            .into_iter()
            .filter(|group| group.section == section)
            .map(|group| group_block(group, cx)),
    );
    let page = v_flex()
        .id("settings-page")
        .size_full()
        .items_center()
        .p(px(space(SpaceStep::Xl, cx)))
        .gap(px(space(SpaceStep::Xl, cx)))
        .track_scroll(&kagan.settings.scroll)
        .overflow_y_scroll()
        .children(items.into_iter().map(|item| {
            div()
                .w_full()
                .max_w(px(forms::SETTINGS_COLUMN_WIDTH))
                .child(item)
        }))
        .ui_container();
    let content = div()
        .relative()
        .flex_1()
        .min_w_0()
        .h_full()
        .child(page)
        .vertical_scrollbar(&kagan.settings.scroll);
    v_flex()
        .size_full()
        .track_focus(&kagan.settings.page)
        .child(
            div()
                .px(px(space(SpaceStep::Xl, cx)))
                .pt(px(space(SpaceStep::Xl, cx)))
                .child(settings_header(window, cx)),
        )
        .child(
            h_flex()
                .flex_1()
                .min_h_0()
                .w_full()
                .child(sidebar)
                .child(content),
        )
        .into_any_element()
}

fn settings_section_heading(
    section: &Category,
    window: &mut Window,
    cx: &mut Context<Kagan>,
) -> AnyElement {
    let action = (*section == Category::Installed).then(|| {
        let focus = crate::design::tab_stop(window, cx, "settings-new-plugin-focus");
        design::Button::quiet("settings-new-plugin", "New plugin…")
            .tooltip("New plugin…")
            .focus(&focus)
            .on_click(cx.listener(|this, _, window, cx| this.add_plugin(window, cx)))
            .into_any_element()
    });
    h_flex()
        .w_full()
        .items_center()
        .justify_between()
        .gap_sm(cx)
        .child(
            div()
                .id("settings-section-heading")
                .ui_container()
                .type_body(cx)
                .font_weight(gpui::FontWeight::SEMIBOLD)
                .text_color(cx.theme().foreground)
                .child(nav::label_of(section, cx)),
        )
        .children(action)
        .into_any_element()
}

fn settings_header(window: &mut Window, cx: &mut Context<Kagan>) -> AnyElement {
    let close = crate::design::tab_stop(window, cx, "settings-close-focus");
    PageHeader::new("settings-title", "Settings")
        .close(PageClose::action("settings-close", close, CloseSettings))
        .into_any_element()
}

#[cfg(test)]
impl SettingsState {
    pub(crate) fn section_key(&self) -> String {
        self.section.key()
    }
}

#[cfg(test)]
pub(crate) fn text_for_test(plugin: &PluginId, key: &str, cx: &App) -> String {
    plugins::text_for_test(plugin, key, cx)
}
