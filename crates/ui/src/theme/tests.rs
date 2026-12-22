use gpui::TestAppContext;
use kg_core::{Ansi, Workspace};
use kg_domain::{
    Appearance, Link, Op, ProjectId, ThemeOp, Thread, ThreadId, ThreadIndicator, ThreadMark,
    ThreadNotify, ThreadStatus, Timestamp, Visibility,
};
use kg_kit::component::theme::HighlightTheme;
use kg_plugins::HostUi;

use super::colors::highlight;
use super::*;
use crate::tests::kagan::{host_then, wait_until};
use crate::theme::state::Families;
use kg_domain::Color;

const NAMES: [Ansi; 16] = [
    Ansi::Black,
    Ansi::Red,
    Ansi::Green,
    Ansi::Yellow,
    Ansi::Blue,
    Ansi::Magenta,
    Ansi::Cyan,
    Ansi::White,
    Ansi::BrightBlack,
    Ansi::BrightRed,
    Ansi::BrightGreen,
    Ansi::BrightYellow,
    Ansi::BrightBlue,
    Ansi::BrightMagenta,
    Ansi::BrightCyan,
    Ansi::BrightWhite,
];

// The themes kagan ships: the four built-ins, plus the `ocean` example this lane also sets, so a
// theme file added here cannot skip the checks below.
fn shipped() -> Vec<(String, ThemeFile)> {
    let mut themes: Vec<(String, ThemeFile)> = builtins()
        .into_iter()
        .map(|entry| (entry.id, entry.file.expect("a built-in theme parses")))
        .collect();
    themes.push((
        "ocean".to_owned(),
        ThemeFile::parse(include_bytes!("../../../../docs/themes/ocean.json"))
            .expect("the ocean example parses"),
    ));
    themes
}

fn catalog_file(id: &str) -> ThemeFile {
    let catalog = builtins();
    let entry = catalog.iter().find(|entry| entry.id == id).unwrap();
    entry.file.clone().unwrap()
}

#[test]
fn the_built_in_themes_all_load() {
    let catalog = builtins();
    let ids: Vec<&str> = catalog.iter().map(|entry| entry.id.as_str()).collect();
    assert_eq!(ids, ["fjord", "ember", "grey", "night"]);
    for entry in &catalog {
        assert!(
            entry.file.is_ok(),
            "{}: {:?}",
            entry.id,
            entry.file.as_ref().err()
        );
    }
}

#[test]
fn the_default_theme_is_night_engraving() {
    assert_eq!(default_theme().name, "Night Engraving");
}

#[test]
fn the_busy_spinner_runs_at_a_linear_rate() {
    let spin = super::spin();
    assert_eq!(spin.duration, std::time::Duration::from_millis(800));
    assert!(((spin.easing)(0.25) - 0.25).abs() < 1e-6);
    assert!(((spin.easing)(0.5) - 0.5).abs() < 1e-6);
}

#[test]
fn popovers_are_raised_above_the_surfaces_they_cover() {
    for entry in builtins() {
        let file = entry.file.unwrap();
        for mode in [ThemeMode::Light, ThemeMode::Dark] {
            let p = palette(&file, mode);
            let colors = config(&file, mode, &Families::default()).colors;
            assert_eq!(
                colors.popover.as_deref(),
                Some(p.raised.hex().as_str()),
                "{} {mode:?}",
                entry.id
            );
            assert_ne!(p.raised, p.surface, "{} {mode:?}", entry.id);
        }
    }
}

#[test]
fn night_light_component_edges_read_at_three_to_one() {
    let night = catalog_file("night");
    let p = palette(&night, ThemeMode::Light);
    for (name, ground) in [("bg", p.bg), ("surface", p.surface), ("raised", p.raised)] {
        let ratio = contrast(p.line, ground);
        assert!(ratio >= 3., "night light line on {name} is {ratio:.2}:1");
    }
    let ratio = contrast(p.muted, p.surface);
    assert!(
        ratio >= 3.,
        "night light chosen edge on surface is {ratio:.2}:1"
    );
}

#[test]
fn fjord_light_and_dark_carry_their_own_terminal_sets() {
    let fjord = fjord();
    let light = palette(&fjord, ThemeMode::Light).terminal();
    let dark = palette(&fjord, ThemeMode::Dark).terminal();
    assert_eq!(light, FJORD_LIGHT);
    assert_eq!(dark, FJORD_DARK);
    assert_ne!(light.bg, dark.bg);
}

fn relative_luminance(color: Color) -> f64 {
    let channel = |shift: u32| {
        let value = f64::from((color.rgb() >> shift) & 0xff) / 255.;
        if value <= 0.039_28 {
            value / 12.92
        } else {
            ((value + 0.055) / 1.055).powf(2.4)
        }
    };
    0.2126 * channel(16) + 0.7152 * channel(8) + 0.0722 * channel(0)
}

fn contrast(a: Color, b: Color) -> f64 {
    let (a, b) = (relative_luminance(a), relative_luminance(b));
    (a.max(b) + 0.05) / (a.min(b) + 0.05)
}

#[test]
fn the_night_theme_ships_and_is_reserved() {
    assert!(super::palette::reserved("night"));
    let night = catalog_file("night");
    assert_eq!(night.name, "Night Engraving");
}

#[test]
fn every_built_in_theme_has_a_sky_a_step_below_its_ground() {
    for entry in builtins() {
        let file = entry.file.clone().unwrap();
        for mode in [ThemeMode::Light, ThemeMode::Dark] {
            let p = palette(&file, mode);
            let sky = p
                .sky
                .unwrap_or_else(|| panic!("{} has no sky in {mode:?}", entry.id));
            assert_ne!(sky, p.bg, "{} sky is its bg in {mode:?}", entry.id);
            for (name, token) in [
                ("ink", p.ink),
                ("muted", p.muted),
                ("accent", p.accent),
                ("needs", p.needs),
                ("failed", p.failed),
                ("added()", p.added()),
                ("working", p.working),
            ] {
                let ratio = contrast(token, sky);
                assert!(
                    ratio >= 4.5,
                    "{} {mode:?}: {name} {ratio:.2}:1 on sky",
                    entry.id
                );
            }
        }
    }
}

#[test]
fn night_text_tokens_measure_at_least_4_5_to_1() {
    let night = catalog_file("night");
    for mode in [ThemeMode::Light, ThemeMode::Dark] {
        let p = palette(&night, mode);
        for (name, token) in [
            ("ink", p.ink),
            ("muted", p.muted),
            ("accent", p.accent),
            ("needs", p.needs),
            ("failed", p.failed),
            ("added()", p.added()),
            ("working", p.working),
        ] {
            for (ground, bg) in [("bg", p.bg), ("surface", p.surface), ("raised", p.raised)] {
                let ratio = contrast(token, bg);
                assert!(ratio >= 4.5, "{mode:?} {name} on {ground} is {ratio:.2}:1");
            }
        }
    }
}

#[test]
fn every_shipped_theme_fills_the_commit_button_with_its_action() {
    for (id, file) in shipped() {
        for mode in [ThemeMode::Light, ThemeMode::Dark] {
            let p = palette(&file, mode);
            let action = p.action.unwrap_or_else(|| panic!("{id} has no action"));
            let config = config(&file, mode, &Families::default());
            assert_eq!(
                config.colors.button_primary.as_deref(),
                Some(action.hex().as_str()),
                "{id} {mode:?}"
            );
            assert_eq!(
                config.colors.button_primary_foreground.as_deref(),
                Some(p.primary_foreground.hex().as_str()),
                "{id} {mode:?}"
            );
            let ratio = contrast(p.primary_foreground, action);
            assert!(
                ratio >= 4.5,
                "{id} {mode:?}: the commit label on its fill is {ratio:.2}:1"
            );
        }
    }
}

// A chosen row and a hovered row are different fills in every theme kagan ships, so a working
// pointer never reads as a choice.
#[test]
fn a_hovered_row_and_a_chosen_row_differ_in_every_shipped_theme() {
    for (id, file) in shipped() {
        for mode in [ThemeMode::Light, ThemeMode::Dark] {
            let p = palette(&file, mode);
            let hover = p.hover.unwrap_or(p.raised);
            assert_ne!(hover, p.raised, "{id} {mode:?}");
        }
    }
}

#[test]
fn the_on_switch_keeps_the_ink_fill() {
    let night = catalog_file("night");
    for mode in [ThemeMode::Light, ThemeMode::Dark] {
        let p = palette(&night, mode);
        let config = config(&night, mode, &Families::default());
        let ink = p.ink.hex();
        assert_eq!(config.colors.primary.as_deref(), Some(ink.as_str()));
    }
}

#[test]
fn a_light_theme_fills_a_light_terminal_on_its_page() {
    for (id, file) in shipped() {
        let p = palette(&file, ThemeMode::Light);
        let terminal = p.terminal();
        assert_eq!(
            terminal.bg, p.bg,
            "{id}: the light terminal's ground is not its page"
        );
        assert_eq!(
            terminal.fg, p.ink,
            "{id}: the light terminal's text is not the theme's ink"
        );
        assert_eq!(
            terminal.cursor, p.ink,
            "{id}: the light cursor is not the theme's ink"
        );
        assert!(
            relative_luminance(terminal.bg) > 0.5,
            "{id}: the light terminal still stands on a dark ground"
        );
        if p.terminal.is_none() {
            continue; // the xterm fallback: its fixed colours are not a theme's to tune
        }
        for name in NAMES {
            let color = terminal::ansi(&terminal, name);
            if matches!(name, Ansi::Black) {
                continue; // the dark set's background tone, which the light set keeps too
            }
            // `white` is text that a program may print; `brightWhite` may stay lighter as paper.
            let floor = if matches!(name, Ansi::BrightWhite) {
                3.
            } else {
                4.5
            };
            let ratio = contrast(color, terminal.bg);
            assert!(
                ratio >= floor,
                "{id} light: {name:?} is {ratio:.2}:1 on the terminal ground"
            );
        }
    }
}

#[test]
fn the_dark_terminal_sets_stay_exactly_as_they_were() {
    let night = palette(&catalog_file("night"), ThemeMode::Dark).terminal();
    assert_eq!(night.bg, Color::new(0x0d_141f));
    assert_eq!(night.fg, Color::new(0xe5_e9f0));
    for name in NAMES {
        assert_eq!(
            terminal::ansi(&night, name),
            terminal::ansi(&FJORD_DARK, name),
            "night dark: {name:?} changed"
        );
    }
    assert_eq!(palette(&fjord(), ThemeMode::Dark).terminal(), FJORD_DARK);
}

#[test]
fn a_full_page_terminal_stands_on_the_page_ground_in_both_modes() {
    for (id, file) in shipped() {
        for mode in [ThemeMode::Light, ThemeMode::Dark] {
            let p = palette(&file, mode);
            assert_eq!(
                super::colors::terminal_ground_of(p),
                p.bg,
                "{id} {mode:?}: the terminal does not stand on the page ground"
            );
        }
    }
}

#[test]
fn every_named_terminal_set_has_sixteen_different_colours() {
    let night = catalog_file("night");
    for (id, terminal) in [
        ("fjord light", FJORD_LIGHT),
        ("fjord dark", FJORD_DARK),
        ("night light", palette(&night, ThemeMode::Light).terminal()),
        ("night dark", palette(&night, ThemeMode::Dark).terminal()),
    ] {
        let mut seen = Vec::new();
        for name in NAMES {
            let color = terminal::ansi(&terminal, name);
            assert!(!seen.contains(&color), "{id}: {name:?} repeats a color");
            seen.push(color);
        }
        assert_ne!(
            terminal.bg, terminal.black,
            "{id}: black is a background tone"
        );
        assert_ne!(terminal.fg, terminal.white, "{id}: white is not the text");
    }
}

#[test]
fn a_theme_without_a_terminal_keeps_the_xterm_colors() {
    let ember = palette(&catalog_file("ember"), ThemeMode::Dark).terminal();
    assert_eq!(ember.bg, Color::new(0x17_1614));
    assert_eq!(ember.fg, Color::new(0xec_e8e0));
    assert_eq!(ember.cursor, Color::new(0xec_e8e0));
    assert_eq!(terminal::ansi(&ember, Ansi::Red), Color::new(0xcd_0000));
    assert_eq!(
        terminal::ansi(&ember, Ansi::BrightBlue),
        Color::new(0x5c_5cff)
    );
}

#[test]
fn a_folder_file_cannot_replace_a_built_in_theme() {
    let dir = tempfile::tempdir().unwrap();
    let ocean = include_str!("../../../../docs/themes/ocean.json");
    std::fs::write(dir.path().join("ember.json"), ocean).unwrap();
    std::fs::write(dir.path().join("fjord.json"), ocean).unwrap();
    std::fs::write(dir.path().join("ocean.json"), ocean).unwrap();
    let user = read_user(dir.path());
    let ids: Vec<&str> = user.iter().map(|entry| entry.id.as_str()).collect();
    assert_eq!(ids, ["ocean"]);
    assert_eq!(user[0].source, Source::User);
}

#[test]
fn a_written_theme_reads_back_the_same() {
    let fjord = fjord();
    let text = serde_json::to_vec_pretty(&fjord).unwrap();
    assert_eq!(ThemeFile::parse(&text).unwrap(), fjord);
    let ocean = include_bytes!("../../../../docs/themes/ocean.json");
    let ocean = ThemeFile::parse(ocean).unwrap();
    let text = serde_json::to_vec_pretty(&ocean).unwrap();
    assert_eq!(ThemeFile::parse(&text).unwrap(), ocean);
}

#[test]
fn a_default_look_projects_the_numbers_the_window_had_before() {
    let config = config(&fjord(), ThemeMode::Light, &Families::default());
    assert_eq!(config.font_size, Some(16.));
    assert_eq!(config.mono_font_size, Some(12.));
    assert_eq!(config.radius, Some(8));
    assert_eq!(config.radius_lg, Some(8));
    assert_eq!(config.colors.selection.as_deref(), Some("#9a4116"));
    assert_eq!(config.colors.input.as_deref(), Some("#d3d9e2"));
}

// The kit paints a selection at 30% alpha. A selection that matches the fill under it is not a
// highlight: the draft's selection used to draw in `raised` over the box's own `raised`.
#[test]
fn a_selection_differs_from_the_fills_it_is_drawn_on() {
    fn rgb(hex: &str) -> [f32; 3] {
        let hex = hex.trim_start_matches('#');
        let byte = |at: usize| f32::from(u8::from_str_radix(&hex[at..at + 2], 16).unwrap());
        [byte(0), byte(2), byte(4)]
    }
    fn wash(selection: &str, under: &str) -> f32 {
        let (selection, under) = (rgb(selection), rgb(under));
        (0..3)
            .map(|channel| (selection[channel] - under[channel]).abs() * 0.3)
            .sum()
    }
    fn over(selection: [f32; 3], under: [f32; 3], alpha: f32) -> [f32; 3] {
        [0, 1, 2].map(|channel| selection[channel] * alpha + under[channel] * (1. - alpha))
    }
    fn luminance(color: [f32; 3]) -> f32 {
        let linear = |value: f32| {
            let value = value / 255.;
            if value <= 0.04045 {
                value / 12.92
            } else {
                ((value + 0.055) / 1.055).powf(2.4)
            }
        };
        linear(color[0]) * 0.2126 + linear(color[1]) * 0.7152 + linear(color[2]) * 0.0722
    }
    fn contrast(one: [f32; 3], other: [f32; 3]) -> f32 {
        let (one, other) = (luminance(one), luminance(other));
        (one.max(other) + 0.05) / (one.min(other) + 0.05)
    }
    let file = fjord();
    for mode in [ThemeMode::Light, ThemeMode::Dark] {
        let colors = config(&file, mode, &Families::default()).colors;
        let selection = colors.selection.as_deref().unwrap();
        for beneath in [colors.secondary.as_deref(), colors.background.as_deref()] {
            let beneath = beneath.unwrap();
            assert!(
                wash(selection, beneath) >= 24.,
                "{mode:?}: {selection} over {beneath} changes too little"
            );
        }
        let background = rgb(colors.background.as_deref().unwrap());
        let washed = over(rgb(selection), background, 0.3);
        let [_, red, green, blue] = super::colors::quiet_ink_of(palette(&file, mode))
            .rgb()
            .to_be_bytes();
        let quiet = [f32::from(red), f32::from(green), f32::from(blue)];
        assert!(
            contrast(quiet, washed) >= 4.5,
            "{mode:?}: quiet ink on the selection reads too low"
        );
    }
}

// A terminal block fills with the terminal's own colour in its mode, so a selection there wears
// the terminal's foreground rather than the accent, which barely moves that fill.
#[test]
fn a_terminal_selection_changes_the_terminal_fill() {
    for (id, set) in [("fjord light", FJORD_LIGHT), ("fjord dark", FJORD_DARK)] {
        let tone: gpui::Rgba = super::colors::terminal_selection_of(&set).into();
        let [_, red, green, blue] = set.bg.rgb().to_be_bytes();
        let fill = [f32::from(red), f32::from(green), f32::from(blue)];
        let wash: f32 = [tone.r, tone.g, tone.b]
            .iter()
            .zip(fill)
            .map(|(channel, beneath)| (channel * 255. - beneath).abs() * tone.a)
            .sum();
        assert!(
            wash >= 96.,
            "{id}: the terminal's foreground changes its fill by {wash}"
        );
    }
}

#[test]
fn a_custom_look_projects_its_numbers() {
    let mut file = fjord();
    file.look = kg_domain::Look {
        radius: kg_domain::Radius { radius: 4 },
        type_sizes: kg_domain::TypeSizes {
            caption: 10,
            body: 12,
            title: 14,
            display: 26,
            mono: 11,
        },
        row: 24,
        control: 20,
        ..kg_domain::Look::default()
    };
    let config = config(&file, ThemeMode::Dark, &Families::default());
    assert_eq!(config.mono_font_size, Some(11.));
    assert_eq!(file.look.radius.radius, 4);
    assert_eq!(config.radius, Some(4));
}

#[test]
fn a_theme_without_highlight_keeps_the_gpui_default_syntax() {
    let file = fjord();
    assert_eq!(
        *highlight(&file, ThemeMode::Light),
        *HighlightTheme::default_light()
    );
    assert_eq!(
        *highlight(&file, ThemeMode::Dark),
        *HighlightTheme::default_dark()
    );
}

#[test]
fn a_theme_picks_its_own_highlight_for_each_mode() {
    let mut file = fjord();
    file.highlight = Some(kg_domain::Highlight {
        light: Some(serde_json::json!({
            "name": "Light ink",
            "appearance": "light",
            "style": {"syntax": {"keyword": {"color": "#112233", "font_weight": 700}}},
        })),
        dark: Some(serde_json::json!({
            "name": "Dark ink",
            "style": {"syntax": {"keyword": {"color": "#445566"}}},
        })),
    });
    let light = highlight(&file, ThemeMode::Light);
    assert_eq!(light.name, "Light ink");
    assert_eq!(
        light
            .style
            .syntax
            .style("keyword")
            .and_then(|style| style.color),
        Some(token_color(Color::new(0x11_2233)))
    );
    let dark = highlight(&file, ThemeMode::Dark);
    assert_eq!(dark.name, "Dark ink");
    assert_eq!(
        dark.style
            .syntax
            .style("keyword")
            .and_then(|style| style.color),
        Some(token_color(Color::new(0x44_5566)))
    );
    file.highlight.as_mut().unwrap().light = None;
    assert_eq!(
        *highlight(&file, ThemeMode::Light),
        *HighlightTheme::default_light(),
        "a mode without its own syntax keeps the default"
    );
}

fn thread(status: ThreadStatus, read: bool) -> Thread {
    Thread {
        id: ThreadId("thr".into()),
        project_id: ProjectId("prj".into()),
        environment_id: None,
        title: "Thread".into(),
        title_locked: false,
        provider: "opencode".into(),
        link: Link::Acp,
        status,
        visibility: Visibility::Visible,
        parent_thread_id: None,
        quiet: false,
        notify: ThreadNotify::Default,
        lifecycle_owner_thread_id: None,
        section_id: None,
        pinned: false,
        last_read_at: read.then_some(Timestamp(1)),
        latest_attention_at: Timestamp(1),
        mark: ThreadMark::None,
        archived_at: None,
        created_at: Timestamp(0),
        updated_at: Timestamp(0),
    }
}

#[test]
fn a_turn_held_on_a_permission_request_is_needs_you_while_its_turn_is_busy() {
    assert_eq!(
        ThreadIndicator::of(
            &thread(ThreadStatus::Active, false),
            kg_domain::ThreadActivity {
                busy: true,
                ..Default::default()
            },
        ),
        ThreadIndicator::Working,
        "an unread busy turn nobody is waiting on is working"
    );
    assert_eq!(
        ThreadIndicator::of(
            &thread(ThreadStatus::Active, true),
            kg_domain::ThreadActivity {
                busy: true,
                asked: true,
                ..Default::default()
            },
        ),
        ThreadIndicator::Needs,
        "a busy turn held open on a permission request needs the person"
    );
    assert_eq!(
        ThreadIndicator::of(
            &thread(ThreadStatus::Active, true),
            kg_domain::ThreadActivity {
                busy: true,
                ..Default::default()
            },
        ),
        ThreadIndicator::Working,
        "a busy turn nobody is waiting on is working"
    );
}

#[test]
fn each_thread_state_draws_its_own_shape() {
    let shapes: Vec<_> = [
        Tone::Busy,
        Tone::Needs,
        Tone::Failed,
        Tone::Done,
        Tone::Idle,
        Tone::Ended,
    ]
    .into_iter()
    .map(Tone::shape)
    .collect();
    for (index, shape) in shapes.iter().enumerate() {
        assert!(
            !shapes[..index].contains(shape),
            "{shape:?} is drawn for two thread states"
        );
    }
}

const LIVE_THEME: &str = r##"{
  "name": "Tide",
  "light": {
    "bg": "#f2f2f2", "sky": "#f0f0f0", "surface": "#e7eaf2", "raised": "#dae0ef", "ink": "#0f1c57",
    "muted": "#4c5775", "line": "#b4bdd3", "accent": "#1b2f86", "primaryForeground": "#ffffff",
    "working": "#1b2f86", "needs": "#755200", "failed": "#a32938", "idle": "#4c5775"
  },
  "dark": {
    "bg": "#0a1238", "sky": "#060c28", "surface": "#0f1c57", "raised": "#1b2f86", "ink": "#c5cde3",
    "muted": "#a4b2d6", "line": "#384b82", "accent": "#9bb5ff", "primaryForeground": "#ffffff",
    "working": "#9bb5ff", "needs": "#e8cf80", "failed": "#ffa1ad", "idle": "#a4b2d6"
  }
}"##;

fn user_theme_state(cx: &mut TestAppContext, id: &str) -> Option<bool> {
    cx.update(|cx| {
        let state = ThemeState::global(cx);
        let state = state.read(cx);
        state
            .catalog
            .iter()
            .find(|entry| entry.id == id && entry.source == Source::User)
            .map(|entry| entry.file.is_ok())
    })
}

fn set_theme_op(cx: &mut TestAppContext, id: &str, mode: Appearance) {
    let task = cx.update(|cx| {
        Workspace::dispatch(
            Op::Theme(ThemeOp::Set {
                theme: id.into(),
                mode,
            }),
            cx,
        )
    });
    cx.foreground_executor().block_test(task).unwrap();
}

fn applied(cx: &mut TestAppContext, id: &str, bg: u32) -> bool {
    cx.update(|cx| {
        let state = ThemeState::global(cx);
        let state = state.read(cx);
        state.theme_id() == id && state.palette.bg == Color::new(bg)
    })
}

fn unloaded(cx: &mut TestAppContext) -> bool {
    cx.update(|cx| {
        let state = ThemeState::global(cx);
        let state = state.read(cx);
        state
            .catalog
            .iter()
            .all(|entry| !(entry.id == "tide" && entry.source == Source::User))
    })
}

#[gpui::test]
fn a_theme_created_after_start_reloads_gpui_css_and_host_theme(cx: &mut TestAppContext) {
    cx.executor().allow_parking();
    let data = host_then(cx, |_| {});
    let path = data.path().join("themes");
    assert!(!path.exists());
    set_theme_op(cx, "tide", Appearance::Dark);
    wait_until(cx, |cx| {
        cx.update(|cx| {
            ThemeState::global(cx)
                .read(cx)
                .error
                .as_deref()
                .is_some_and(|error| error.contains("tide"))
        })
    });
    std::fs::create_dir_all(&path).unwrap();
    std::fs::write(path.join("tide.json"), LIVE_THEME).unwrap();
    wait_until(cx, |cx| applied(cx, "tide", 0x0a_1238));
    let theme = cx.update(|cx| crate::web::workbench_theme(cx));
    assert_eq!(theme.id, "tide");
    assert_eq!(theme.mode, "dark");
    assert_eq!(theme.colors.bg, "#0a1238");
    assert_eq!(theme.colors.sky, "#060c28");
    assert_eq!(theme.colors.idle, "#a4b2d6");
    assert_eq!(theme.colors.action_ink, "#ffffff");
    let css = cx.update(|cx| crate::web::theme_css(cx));
    for declaration in [
        "--bg:#0a1238;",
        "--sky:#060c28;",
        "--idle:#a4b2d6;",
        "--action-ink:#ffffff;",
    ] {
        assert!(
            css.contains(declaration),
            "{declaration} missing from {css}"
        );
    }
    let host =
        cx.update(|cx| HostUi::global(cx).and_then(|ui| ui.read(cx).workbench_theme().cloned()));
    assert_eq!(host.as_ref(), Some(&theme));
}

#[gpui::test]
fn editing_and_removing_a_theme_file_reloads_live_and_rearms_when_the_folder_returns(
    cx: &mut TestAppContext,
) {
    cx.executor().allow_parking();
    let data = host_then(cx, |_| {});
    let path = data.path().join("themes");
    std::fs::create_dir_all(&path).unwrap();
    std::fs::write(path.join("tide.json"), LIVE_THEME).unwrap();
    wait_until(cx, |cx| user_theme_state(cx, "tide") == Some(true));
    set_theme_op(cx, "tide", Appearance::Dark);
    wait_until(cx, |cx| applied(cx, "tide", 0x0a_1238));
    let edited = LIVE_THEME.replace("\"bg\": \"#0a1238\"", "\"bg\": \"#010203\"");
    std::fs::write(path.join("tide.json"), &edited).unwrap();
    wait_until(cx, |cx| applied(cx, "tide", 0x01_02_03));
    assert!(
        cx.update(|cx| crate::web::theme_css(cx))
            .contains("--bg:#010203;")
    );
    assert_eq!(
        cx.update(|cx| crate::web::workbench_theme(cx)).colors.bg,
        "#010203"
    );
    std::fs::remove_file(path.join("tide.json")).unwrap();
    wait_until(cx, |cx| {
        unloaded(cx)
            && cx.update(|cx| {
                let state = ThemeState::global(cx);
                let state = state.read(cx);
                state.theme_id() == "night"
                    && state
                        .error
                        .as_deref()
                        .is_some_and(|error| error.contains("tide"))
            })
    });
    assert_eq!(cx.update(|cx| crate::web::workbench_theme(cx)).id, "night");
    std::fs::write(path.join("tide.json"), &edited).unwrap();
    wait_until(cx, |cx| applied(cx, "tide", 0x01_02_03));
    std::fs::remove_dir_all(&path).unwrap();
    wait_until(cx, |cx| {
        unloaded(cx) && cx.update(|cx| ThemeState::global(cx).read(cx).theme_id() == "night")
    });
    std::fs::create_dir_all(&path).unwrap();
    std::fs::write(path.join("tide.json"), LIVE_THEME).unwrap();
    wait_until(cx, |cx| applied(cx, "tide", 0x0a_1238));
}
