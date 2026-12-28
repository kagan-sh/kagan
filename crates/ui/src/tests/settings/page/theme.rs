use std::time::Duration;

use gpui::{
    AnyWindowHandle, AppContext as _, ElementId, Pixels, Point, TestAppContext, point, px, size,
};
use kg_core::{Color, ThemeFile};
use kg_domain::{Op, OpResult, PluginId, PluginOp, ThemeOp};
use kg_kit::component::ActiveTheme as _;
use serde_json::json;

use super::{
    THEMES, TIDE, aria_label, get_theme, install_theme_plugin, painted_bg, run_op, saved,
    set_theme, try_op,
};
use crate::tests::kagan::{
    bounds_of, click, draw_frame, focused_of, hover_to, label, open, open_settings,
    open_with_plugins_then, present, selected_of, setup, shows, value_of, wait_until,
};
use crate::theme::ThemeState;

fn theme_entry(cx: &mut TestAppContext, id: &str) -> Option<bool> {
    cx.update(|cx| {
        let state = ThemeState::global(cx);
        let state = state.read(cx);
        state
            .catalog
            .iter()
            .find(|entry| entry.id == id)
            .map(|entry| entry.file.is_ok())
    })
}

fn wait_for_theme(cx: &mut TestAppContext, id: &str, loads: bool) {
    wait_until(cx, |cx| theme_entry(cx, id) == Some(loads));
}

fn wait_for_themes(cx: &mut TestAppContext, ids: &[&str]) {
    wait_until(cx, |cx| {
        cx.update(|cx| {
            let state = ThemeState::global(cx);
            let state = state.read(cx);
            ids.iter()
                .all(|id| state.catalog.iter().any(|entry| entry.id == *id))
        })
    });
}

#[gpui::test]
fn a_fresh_window_paints_night_before_the_saved_theme_loads(cx: &mut TestAppContext) {
    let _data = setup(cx);
    assert_eq!(
        painted_bg(cx),
        Color::new(0x12_1a_28),
        "the first frame is Night Engraving's dark window, not Ember Fjord's"
    );
}

#[gpui::test]
fn a_fresh_app_starts_on_night_and_settings_shows_it(cx: &mut TestAppContext) {
    let (_kagan, window, _data) = open(cx);
    assert_eq!(get_theme(cx).theme, "night");
    open_settings(cx, window);
    click(cx, window, "settings-section-appearance");
    assert_eq!(selected_of(cx, window, "theme-night"), Some(true));
}

// The chosen tile is the quiet choice: it carries the same ink check as every other chosen thing,
// and a theme nobody chose carries none. The fill and hairline are the shared `choice` component,
// drawn and checked in the gallery.
#[gpui::test]
fn the_chosen_theme_tile_is_a_quiet_choice(cx: &mut TestAppContext) {
    let (_kagan, window, _data) = open(cx);
    open_settings(cx, window);
    click(cx, window, "settings-section-appearance");
    assert!(shows(cx, window, "theme-check-night"));
    assert!(
        !shows(cx, window, "theme-check-ember"),
        "a theme nobody chose has no check"
    );
}

// The tiles fill the row: four share the first row at this width, and a fifth wraps to the first
// tile's spine; every tile is 72 high and the same width.
// The two theme doors sit on the Theme row's title line, at its right, above the notice and grid.
#[gpui::test]
fn the_theme_doors_sit_on_the_title_line(cx: &mut TestAppContext) {
    let (_kagan, window, _data) = open(cx);
    open_settings(cx, window);
    click(cx, window, "settings-section-appearance");
    let title = bounds_of(cx, window, "setting-row-theme-title");
    let new = bounds_of(cx, window, "theme-new");
    let folder = bounds_of(cx, window, "theme-folder");
    let grid = bounds_of(cx, window, "theme-fjord");
    let y = |b: &gpui::Bounds<gpui::Pixels>| f32::from(b.origin.y);
    assert!(
        (y(&new) - y(&title)).abs() < 8.,
        "Copy theme sits on the title line"
    );
    assert!((y(&folder) - y(&new)).abs() < 0.5);
    assert!(
        y(&new) + f32::from(new.size.height) <= y(&grid),
        "the doors sit above the grid"
    );
    assert!(
        f32::from(folder.origin.x + folder.size.width)
            >= f32::from(title.origin.x + title.size.width) - 1.,
        "the doors end on the row's right edge"
    );
}

// A long theme name is one line with an ellipsis inside its tile; the whole name stays in its
// accessible name and tooltip.
#[gpui::test]
fn a_long_theme_name_keeps_one_line_inside_its_tile(cx: &mut TestAppContext) {
    let (_kagan, window, data) = open(cx);
    let path = data.path().join("themes");
    std::fs::create_dir_all(&path).unwrap();
    let name = "Quiet Morning by the Window";
    std::fs::write(
        path.join("long.json"),
        TIDE.replace("\"Tide\"", &format!("\"{name}\"")),
    )
    .unwrap();
    wait_for_theme(cx, "long", true);
    open_settings(cx, window);
    click(cx, window, "settings-section-appearance");
    let tile = bounds_of(cx, window, "theme-long");
    let label = bounds_of(cx, window, "theme-name-long");
    assert!((f32::from(tile.size.height) - 72.).abs() < 0.5);
    assert!(
        f32::from(label.size.height) < 20.,
        "the name wrapped out of its tile"
    );
    assert!(
        f32::from(label.origin.y) + f32::from(label.size.height)
            <= f32::from(tile.origin.y) + f32::from(tile.size.height),
        "the name sits inside the tile"
    );
    assert!(
        aria_label(cx, window, "theme-long")
            .unwrap_or_default()
            .contains(name),
        "the whole name stays in the accessible name"
    );
}

// A name at the documented 64 characters shrinks the copy door's label; it never pushes the
// folder door past the row.
#[gpui::test]
fn a_long_theme_name_leaves_the_folder_door_on_screen(cx: &mut TestAppContext) {
    let (_kagan, window, data) = open(cx);
    let path = data.path().join("themes");
    std::fs::create_dir_all(&path).unwrap();
    let name = "Twilight Engraving of the Long Northern Winter Sky Before Dawn X";
    assert_eq!(name.chars().count(), 64);
    std::fs::write(
        path.join("long.json"),
        TIDE.replace("\"Tide\"", &format!("\"{name}\"")),
    )
    .unwrap();
    wait_for_theme(cx, "long", true);
    set_theme(cx, "long");
    cx.simulate_window_resize(window, size(px(1120.), px(721.)));
    cx.run_until_parked();
    open_settings(cx, window);
    click(cx, window, "settings-section-appearance");
    let row = bounds_of(cx, window, "setting-row-theme");
    let copy = bounds_of(cx, window, "theme-new");
    let folder = bounds_of(cx, window, "theme-folder");
    assert_eq!(label(cx, window, "theme-new"), format!("Copy {name}"));
    assert!(
        shows(cx, window, "theme-folder"),
        "the folder door is drawn"
    );
    assert!(
        f32::from(copy.origin.x + copy.size.width) <= f32::from(folder.origin.x),
        "the copy door was not bounded, so it covers the folder door"
    );
    assert!(
        f32::from(folder.origin.x + folder.size.width)
            <= f32::from(row.origin.x + row.size.width) + 1.,
        "the folder door ran past the row"
    );
}

#[gpui::test]
fn the_theme_grid_wraps_at_the_fifth_tile(cx: &mut TestAppContext) {
    let (_kagan, window, data) = open(cx);
    let path = data.path().join("themes");
    std::fs::create_dir_all(&path).unwrap();
    std::fs::write(path.join("tide.json"), TIDE).unwrap();
    wait_for_theme(cx, "tide", true);
    open_settings(cx, window);
    click(cx, window, "settings-section-appearance");
    let first = bounds_of(cx, window, "theme-fjord");
    let second = bounds_of(cx, window, "theme-ember");
    let third = bounds_of(cx, window, "theme-grey");
    let fourth = bounds_of(cx, window, "theme-night");
    let fifth = bounds_of(cx, window, "theme-tide");
    let x = |b: &gpui::Bounds<gpui::Pixels>| f32::from(b.origin.x);
    let y = |b: &gpui::Bounds<gpui::Pixels>| f32::from(b.origin.y);
    let w = |b: &gpui::Bounds<gpui::Pixels>| f32::from(b.size.width);
    for tile in [&second, &third, &fourth] {
        assert!(
            (y(tile) - y(&first)).abs() < 0.5,
            "the built-in themes share one row: first {:?} tile {:?}",
            (x(&first), y(&first), w(&first)),
            (x(tile), y(tile), w(tile))
        );
        assert!((w(tile) - w(&first)).abs() < 1., "the tiles are one width");
    }
    assert!((f32::from(first.size.height) - 72.).abs() < 0.5);
    assert!(x(&second) > x(&first) && x(&third) > x(&second) && x(&fourth) > x(&third));
    // Choosing a tile reserves the check's whole box, so choosing moves nothing.
    let chosen_name = bounds_of(cx, window, "theme-name-night");
    let rest_name = bounds_of(cx, window, "theme-name-fjord");
    assert_eq!(
        f32::from(chosen_name.origin.y),
        f32::from(rest_name.origin.y),
        "choosing a theme does not move its name"
    );
    let source = bounds_of(cx, window, "theme-source-night");
    assert!(
        f32::from(source.bottom()) <= f32::from(fourth.bottom()) + 0.5,
        "the tile's source sits inside its border"
    );
    assert!(
        (x(&fifth) - x(&first)).abs() < 0.5,
        "a fifth tile wraps to the left"
    );
    assert!(y(&fifth) > y(&first), "and starts a second row");
}

#[gpui::test]
fn a_saved_theme_missing_at_start_says_nothing_and_paints_night(cx: &mut TestAppContext) {
    let _data = setup(cx);
    set_theme(cx, "ocean");
    let task = cx.update(crate::kagan::open);
    let _kagan = cx.foreground_executor().block_test(task).unwrap();
    cx.run_until_parked();
    let window = cx.update(|cx| cx.windows()[0]);
    assert_eq!(
        painted_bg(cx),
        Color::new(0xf4_f1e8),
        "Night Engraving paints"
    );
    assert!(!shows(cx, window, "toast"), "a theme never loaded is quiet");
    assert_eq!(get_theme(cx).theme, "ocean", "the saved id is kept");
}

#[gpui::test]
fn appearance_shows_a_missing_theme_and_keeps_its_id(cx: &mut TestAppContext) {
    let (_kagan, window, _data) = open(cx);
    set_theme(cx, "ocean");
    open_settings(cx, window);
    click(cx, window, "settings-section-appearance");
    assert_eq!(
        aria_label(cx, window, "theme-error").as_deref(),
        Some("Theme ocean is missing. Using Night Engraving until it returns.")
    );
    assert_eq!(get_theme(cx).theme, "ocean");
    assert_eq!(selected_of(cx, window, "theme-fjord"), Some(false));
    assert_eq!(
        selected_of(cx, window, "theme-night"),
        Some(true),
        "the fallback theme card is the active one"
    );
}

#[gpui::test]
fn a_broken_configured_theme_is_named_before_other_broken_themes(cx: &mut TestAppContext) {
    let data = setup(cx);
    let path = data.path().join("themes");
    std::fs::create_dir_all(&path).unwrap();
    std::fs::write(path.join("alpha.json"), "{").unwrap();
    std::fs::write(path.join("worn.json"), "{").unwrap();
    set_theme(cx, "worn");
    let task = cx.update(crate::kagan::open);
    let _kagan = cx.foreground_executor().block_test(task).unwrap();
    cx.run_until_parked();
    let window = cx.update(|cx| cx.windows()[0]);
    wait_for_theme(cx, "alpha", false);
    wait_for_theme(cx, "worn", false);
    wait_until(cx, |cx| {
        cx.update(|cx| ThemeState::global(cx).read(cx).settings.theme == "worn")
    });
    open_settings(cx, window);
    click(cx, window, "settings-section-appearance");
    assert_eq!(
        aria_label(cx, window, "theme-broken-notice").as_deref(),
        Some("worn could not be read.")
    );
}

#[gpui::test]
fn a_broken_theme_file_shows_one_notice_and_no_raw_parser_text(cx: &mut TestAppContext) {
    let (_kagan, window, data) = open(cx);
    let path = data.path().join("themes");
    std::fs::create_dir_all(&path).unwrap();
    std::fs::write(path.join("tide.json"), "{").unwrap();
    wait_for_theme(cx, "tide", false);
    open_settings(cx, window);
    click(cx, window, "settings-section-appearance");
    let notice = aria_label(cx, window, "theme-broken-notice").unwrap_or_default();
    assert_eq!(notice, "tide could not be read.", "{notice}");
    assert_eq!(selected_of(cx, window, "theme-night"), Some(true));
    assert!(
        !shows(cx, window, "toast"),
        "a broken file does not toast as well as its notice"
    );
    let label = aria_label(cx, window, "theme-tide").unwrap_or_default();
    assert!(label.starts_with("tide theme, does not load: "), "{label}");

    std::fs::write(path.join("tide.json"), TIDE).unwrap();
    wait_for_theme(cx, "tide", true);
    assert!(!shows(cx, window, "theme-broken-notice"));
    assert_eq!(
        aria_label(cx, window, "theme-tide").as_deref(),
        Some("Tide theme")
    );
    click(cx, window, "theme-tide");
    assert_eq!(selected_of(cx, window, "theme-tide"), Some(true));
}

#[gpui::test]
fn an_oversized_odd_or_special_theme_file_shows_on_its_card(cx: &mut TestAppContext) {
    let (_kagan, window, data) = open(cx);
    let path = data.path().join("themes");
    std::fs::create_dir_all(&path).unwrap();
    std::fs::write(
        path.join("big.json"),
        format!("{TIDE}{}", " ".repeat(64 * 1024)),
    )
    .unwrap();
    let long = TIDE.replace("\"Tide\"", &format!("\"{}\"", "t".repeat(65)));
    std::fs::write(path.join("long.json"), long).unwrap();
    #[cfg(unix)]
    assert!(
        std::process::Command::new("mkfifo")
            .arg(path.join("pipe.json"))
            .status()
            .unwrap()
            .success()
    );
    std::fs::write(path.join("tide.json"), TIDE).unwrap();
    let ids: Vec<&str> = if cfg!(unix) {
        vec!["big", "long", "pipe", "tide"]
    } else {
        vec!["big", "long", "tide"]
    };
    wait_for_themes(cx, &ids);
    open_settings(cx, window);
    click(cx, window, "settings-section-appearance");
    let mut cards = vec![
        ("theme-big", "big theme, does not load: larger than 64 KiB"),
        (
            "theme-long",
            "long theme, does not load: theme name must be one line of at most 64 characters",
        ),
    ];
    if cfg!(unix) {
        cards.push((
            "theme-pipe",
            "pipe theme, does not load: not a regular file",
        ));
    }
    for (card, label) in cards {
        assert_eq!(aria_label(cx, window, card).as_deref(), Some(label));
    }
    assert_eq!(
        aria_label(cx, window, "theme-tide").as_deref(),
        Some("Tide theme"),
        "the folder still loads"
    );
}

#[gpui::test]
fn an_invalid_edit_keeps_the_last_good_theme_and_says_so_once(cx: &mut TestAppContext) {
    let (_kagan, window, data) = open(cx);
    open_settings(cx, window);
    let path = data.path().join("themes");
    std::fs::create_dir_all(&path).unwrap();
    std::fs::write(path.join("tide.json"), TIDE).unwrap();
    wait_for_theme(cx, "tide", true);
    set_theme(cx, "tide");
    let tide = painted_bg(cx);
    assert_eq!(tide, Color::new(0xf2_f2f2));

    std::fs::write(path.join("tide.json"), TIDE.replace("#f2f2f2", "nope")).unwrap();
    wait_for_theme(cx, "tide", false);
    assert_eq!(painted_bg(cx), tide, "the last good colors stay");
    assert!(
        !shows(cx, window, "toast"),
        "a broken file says so in its notice, not in a toast"
    );
    click(cx, window, "settings-section-appearance");
    assert_eq!(
        aria_label(cx, window, "theme-broken-notice").as_deref(),
        Some("tide could not be read.")
    );

    std::fs::write(path.join("tide.json"), TIDE.replace("#f2f2f2", "#fafafa")).unwrap();
    wait_until(cx, |cx| painted_bg(cx) == Color::new(0xfa_fafa));
}

#[gpui::test]
fn appearance_lists_built_in_user_and_plugin_themes(cx: &mut TestAppContext) {
    let (_kagan, window, data) = open_with_plugins_then(cx, install_theme_plugin);
    let path = data.path().join("themes");
    std::fs::create_dir_all(&path).unwrap();
    std::fs::write(path.join("tide.json"), TIDE).unwrap();
    wait_for_theme(cx, "tide", true);
    open_settings(cx, window);
    click(cx, window, "settings-section-appearance");
    for (card, label) in [
        ("theme-night", "Night Engraving theme, in use"),
        ("theme-tide", "Tide theme"),
        ("theme-dev.test.themes/midnight", "Midnight theme"),
    ] {
        assert_eq!(aria_label(cx, window, card).as_deref(), Some(label));
    }

    click(cx, window, "theme-dev.test.themes/midnight");
    assert_eq!(get_theme(cx).theme, "dev.test.themes/midnight");
    assert_eq!(painted_bg(cx), Color::new(0x10_1010));
}

#[gpui::test]
fn disabling_a_plugin_drops_its_theme_and_says_so_once(cx: &mut TestAppContext) {
    let (_kagan, window, _data) = open_with_plugins_then(cx, install_theme_plugin);
    set_theme(cx, "dev.test.themes/midnight");
    assert_eq!(painted_bg(cx), Color::new(0x10_1010));

    run_op(
        cx,
        Op::Plugin(PluginOp::Disable {
            id: PluginId(THEMES.into()),
        }),
    );
    open_settings(cx, window);
    assert!(!present(cx, window, "theme-dev.test.themes/midnight"));
    assert_eq!(
        aria_label(cx, window, "toast-message").as_deref(),
        Some("Theme dev.test.themes/midnight went away, so the window uses Night Engraving.")
    );
    assert_eq!(painted_bg(cx), Color::new(0xf4_f1e8), "the default paints");
    assert_eq!(get_theme(cx).theme, "dev.test.themes/midnight");

    run_op(
        cx,
        Op::Plugin(PluginOp::Enable {
            id: PluginId(THEMES.into()),
        }),
    );
    assert_eq!(
        painted_bg(cx),
        Color::new(0x10_1010),
        "it returns with the plugin"
    );
}

#[gpui::test]
fn new_theme_copies_the_theme_in_use_and_opens_it(cx: &mut TestAppContext) {
    let (_kagan, window, data) = open(cx);
    open_settings(cx, window);
    click(cx, window, "settings-section-appearance");
    click(cx, window, "theme-new");
    let path = data.path().join("themes").join("night-copy.json");
    let file = ThemeFile::parse(&std::fs::read(&path).unwrap()).unwrap();
    assert_eq!(file.name, "Night Engraving copy");
    let url = cx.opened_url().unwrap_or_default();
    assert!(
        url.starts_with("file://") && url.ends_with("/themes/night-copy.json"),
        "{url}"
    );

    wait_for_theme(cx, "night-copy", true);
    assert_eq!(
        aria_label(cx, window, "theme-night-copy").as_deref(),
        Some("Night Engraving copy theme")
    );
    click(cx, window, "theme-new");
    assert!(data.path().join("themes/night-copy-2.json").is_file());
}

#[gpui::test]
fn kg_theme_new_copies_a_named_theme_and_keeps_existing_files(cx: &mut TestAppContext) {
    let (_kagan, _window, data) = open(cx);
    let new = |id: &str, from: Option<&str>| {
        Op::Theme(ThemeOp::New {
            id: id.into(),
            from: from.map(Into::into),
        })
    };
    let made = try_op(cx, new("warm", Some("ember")));
    let path = dunce::canonicalize(data.path())
        .unwrap()
        .join("themes/warm.json");
    assert_eq!(made.unwrap(), OpResult::Files(vec![path.clone()]));
    let file = ThemeFile::parse(&std::fs::read(&path).unwrap()).unwrap();
    assert_eq!(file.name, "Ember copy");

    let again = try_op(cx, new("warm", Some("grey")))
        .unwrap_err()
        .to_string();
    assert!(again.ends_with("warm.json already exists"), "{again}");
    let built_in = try_op(cx, new("ember", None)).unwrap_err().to_string();
    assert_eq!(built_in, "theme ember is built in; choose another id");
    let missing = try_op(cx, new("cold", Some("ocean")))
        .unwrap_err()
        .to_string();
    assert_eq!(missing, "theme ocean");
}

#[gpui::test]
fn open_themes_folder_makes_the_folder_and_opens_it(cx: &mut TestAppContext) {
    let (_kagan, window, data) = open(cx);
    let path = data.path().join("themes");
    assert!(!path.exists());
    open_settings(cx, window);
    click(cx, window, "settings-section-appearance");
    click(cx, window, "theme-folder");
    assert!(path.is_dir());
    let url = cx.opened_url().unwrap_or_default();
    assert!(
        url.starts_with("file://") && url.ends_with("/themes"),
        "{url}"
    );
}

#[gpui::test]
fn density_scales_the_look_and_is_saved(cx: &mut TestAppContext) {
    let (_kagan, window, _data) = open(cx);
    let default = cx.update(|cx| crate::theme::look(cx).space.xs);
    open_settings(cx, window);
    click(cx, window, "settings-section-appearance");
    click(cx, window, "density-roomy");
    wait_until(cx, |cx| {
        cx.update(|cx| crate::theme::look(cx).space.xs) != default
    });
    assert_eq!(
        cx.update(|cx| crate::theme::look(cx).space.xs),
        default * 125 / 100
    );
    let roomy = cx.update(|cx| crate::theme::look(cx));
    assert_eq!(
        (roomy.row, roomy.control),
        (35, 30),
        "row and control do not scale"
    );
    assert_eq!(
        try_op(
            cx,
            Op::Preference(kg_domain::PreferenceOp::Get {
                key: "density".into()
            })
        )
        .unwrap(),
        OpResult::Setting(json!("roomy"))
    );
    click(cx, window, "density-compact");
    wait_until(cx, |cx| {
        cx.update(|cx| crate::theme::look(cx).space.xs) != default * 125 / 100
    });
    assert_eq!(
        cx.update(|cx| crate::theme::look(cx).space.xs),
        default * 75 / 100
    );
}

#[gpui::test]
fn a_theme_card_rings_only_for_the_keyboard(cx: &mut TestAppContext) {
    let (_kagan, window, _data) = open(cx);
    open_settings(cx, window);
    click(cx, window, "settings-section-appearance");
    click(cx, window, "theme-night");
    draw_frame(cx, window);
    assert_eq!(
        focused_of(cx, window, "theme-night"),
        Some(true),
        "the pointer focused the chosen card"
    );
    assert!(
        !shows(cx, window, "theme-ring-night"),
        "pointer focus drew a ring around the card"
    );
    cx.simulate_keystrokes(window, "tab");
    cx.run_until_parked();
    cx.simulate_keystrokes(window, "shift-tab");
    cx.run_until_parked();
    draw_frame(cx, window);
    assert_eq!(focused_of(cx, window, "theme-night"), Some(true));
    assert!(
        shows(cx, window, "theme-ring-night"),
        "keyboard focus drew no ring around the card"
    );
}

#[gpui::test]
fn a_previewed_theme_is_put_back_when_it_ends(cx: &mut TestAppContext) {
    let (_kagan, _window, _data) = open(cx);
    cx.run_until_parked();
    let saved = painted_bg(cx);
    cx.update(|cx| {
        ThemeState::global(cx).update(cx, |state, cx| state.preview("ember", cx));
    });
    cx.run_until_parked();
    assert_ne!(painted_bg(cx), saved, "the preview did not show");
    cx.update(|cx| {
        ThemeState::global(cx).update(cx, ThemeState::end_preview);
    });
    cx.run_until_parked();
    assert_eq!(painted_bg(cx), saved);
}

#[gpui::test]
fn keyboard_focus_on_a_card_previews_and_leaving_it_restores(cx: &mut TestAppContext) {
    let (_kagan, _window, _data) = open(cx);
    cx.run_until_parked();
    let saved = painted_bg(cx);
    cx.update(|cx| {
        ThemeState::global(cx).update(cx, |state, cx| state.follow_focus(Some("ember"), cx));
    });
    cx.run_until_parked();
    assert_ne!(painted_bg(cx), saved, "focus did not preview");
    cx.update(|cx| {
        ThemeState::global(cx).update(cx, |state, cx| state.follow_focus(None, cx));
    });
    cx.run_until_parked();
    assert_eq!(painted_bg(cx), saved);
}

#[gpui::test]
fn a_saved_font_is_used_when_installed_and_the_default_otherwise(cx: &mut TestAppContext) {
    let (_kagan, window, _data) = open(cx);
    open_settings(cx, window);
    click(cx, window, "settings-section-appearance");
    assert!(present(cx, window, "setting-row-terminal-font"));
    let set = |cx: &mut TestAppContext, name: &str| {
        let task = cx.update(|cx| {
            kg_core::Workspace::dispatch(
                Op::Preference(kg_domain::PreferenceOp::Set {
                    key: "font-terminal".into(),
                    value: json!(name),
                }),
                cx,
            )
        });
        cx.foreground_executor().block_test(task).unwrap();
        cx.run_until_parked();
    };
    let mono = |cx: &mut TestAppContext| cx.update(|cx| cx.theme().mono_font_family.to_string());
    set(cx, "No Such Family Anywhere");
    assert_eq!(mono(cx), "JetBrains Mono", "a missing font falls back");
    let installed = cx.update(|cx| {
        crate::theme::ThemeState::global(cx)
            .read(cx)
            .installed_fonts
            .clone()
    });
    if let Some(name) = installed.first() {
        set(cx, name);
        assert_eq!(&mono(cx), name, "an installed font is used");
    }
}

fn center_of(cx: &mut TestAppContext, window: AnyWindowHandle, id: &str) -> Point<Pixels> {
    cx.update_window(window, |_, window, _| {
        crate::ui_registry::find(window, &ElementId::Name(id.into()))
            .map(|element| element.bounds.center())
    })
    .unwrap()
    .unwrap_or_else(|| panic!("{id} is not on screen"))
}

fn preview_ember(cx: &mut TestAppContext) {
    cx.update(|cx| {
        ThemeState::global(cx).update(cx, |state, cx| state.preview("ember", cx));
    });
    cx.run_until_parked();
}

#[gpui::test]
fn a_preview_survives_the_store_refresh_tick(cx: &mut TestAppContext) {
    let (_kagan, _window, _data) = open(cx);
    cx.run_until_parked();
    let saved = painted_bg(cx);
    preview_ember(cx);
    let shown = painted_bg(cx);
    assert_ne!(shown, saved, "the preview did not show");
    cx.executor().advance_clock(Duration::from_millis(600));
    cx.run_until_parked();
    assert_eq!(
        painted_bg(cx),
        shown,
        "the 500 ms refresh put the saved theme back over the preview"
    );
}

#[gpui::test]
fn closing_settings_ends_a_preview(cx: &mut TestAppContext) {
    let (_kagan, window, _data) = open(cx);
    open_settings(cx, window);
    click(cx, window, "settings-section-appearance");
    cx.run_until_parked();
    let saved = painted_bg(cx);
    preview_ember(cx);
    assert_ne!(painted_bg(cx), saved);
    cx.simulate_keystrokes(window, "escape");
    cx.run_until_parked();
    assert!(
        !shows(cx, window, "settings-page"),
        "escape kept settings open"
    );
    assert_eq!(painted_bg(cx), saved, "the preview outlived settings");
}

#[gpui::test]
fn a_hovered_card_previews_until_the_pointer_leaves(cx: &mut TestAppContext) {
    let (_kagan, window, _data) = open(cx);
    open_settings(cx, window);
    click(cx, window, "settings-section-appearance");
    cx.run_until_parked();
    let saved = painted_bg(cx);
    let on_card = center_of(cx, window, "theme-ember");
    hover_to(cx, window, on_card);
    cx.run_until_parked();
    assert_eq!(
        painted_bg(cx),
        saved,
        "hover previews only after the pointer rests"
    );
    cx.executor().advance_clock(Duration::from_millis(130));
    cx.run_until_parked();
    let shown = painted_bg(cx);
    assert_ne!(shown, saved, "hover did not preview");
    cx.executor().advance_clock(Duration::from_millis(600));
    cx.run_until_parked();
    assert_eq!(painted_bg(cx), shown, "the tick ended a hover preview");
    hover_to(cx, window, point(px(2.), px(2.)));
    cx.run_until_parked();
    assert_eq!(painted_bg(cx), saved, "leaving the card did not restore");
    hover_to(cx, window, on_card);
    cx.run_until_parked();
    cx.executor().advance_clock(Duration::from_millis(60));
    hover_to(cx, window, point(px(2.), px(2.)));
    cx.run_until_parked();
    cx.executor().advance_clock(Duration::from_millis(130));
    cx.run_until_parked();
    assert_eq!(
        painted_bg(cx),
        saved,
        "leaving before the hover intent cancels the preview"
    );
}

#[gpui::test]
fn a_saved_font_is_shown_by_its_picker_once_it_is_installed(cx: &mut TestAppContext) {
    let (_kagan, window, _data) = open(cx);
    cx.update(|cx| {
        ThemeState::global(cx).update(cx, |state, _| {
            state.set_installed_fonts_for_test(vec!["Alpha Mono".into(), "Beta Sans".into()]);
        });
    });
    let task = cx.update(|cx| {
        kg_core::Workspace::dispatch(
            Op::Preference(kg_domain::PreferenceOp::Set {
                key: "font-ui".into(),
                value: json!("Beta Sans"),
            }),
            cx,
        )
    });
    cx.foreground_executor().block_test(task).unwrap();
    open_settings(cx, window);
    click(cx, window, "settings-section-appearance");
    cx.run_until_parked();
    assert!(
        present(cx, window, "ui-font"),
        "the UI font picker is not on screen"
    );
    assert_eq!(
        value_of(cx, window, "ui-font").as_deref(),
        Some("Beta Sans")
    );
    assert_eq!(
        value_of(cx, window, "terminal-font").as_deref(),
        Some("Default")
    );
}

#[gpui::test]
fn choosing_a_font_persists_it_and_updates_its_picker(cx: &mut TestAppContext) {
    let (_kagan, window, _data) = open(cx);
    cx.update(|cx| {
        ThemeState::global(cx).update(cx, |state, _| {
            state.set_installed_fonts_for_test(vec!["Alpha Mono".into(), "Beta Sans".into()]);
        });
    });
    open_settings(cx, window);
    click(cx, window, "settings-section-appearance");
    cx.run_until_parked();
    click(cx, window, "ui-font");
    wait_until(cx, |cx| shows(cx, window, "ui-font-1"));
    click(cx, window, "ui-font-1");
    wait_until(cx, |cx| {
        saved(cx, kg_domain::prefs::FONT_UI) == json!("Alpha Mono")
    });
    wait_until(cx, |cx| {
        value_of(cx, window, "ui-font").as_deref() == Some("Alpha Mono")
    });
}

#[gpui::test]
fn a_click_keeps_the_previewed_theme_on_screen_before_the_save_lands(cx: &mut TestAppContext) {
    let (_kagan, _window, _data) = open(cx);
    cx.run_until_parked();
    preview_ember(cx);
    let ember = painted_bg(cx);
    cx.update(|cx| {
        ThemeState::global(cx).update(cx, ThemeState::commit_preview);
    });
    assert_eq!(
        painted_bg(cx),
        ember,
        "the click put the saved theme back on screen before the save"
    );
}

#[gpui::test]
fn the_new_theme_door_says_it_copies_the_theme_in_use(cx: &mut TestAppContext) {
    let (_kagan, window, _data) = open(cx);
    open_settings(cx, window);
    click(cx, window, "settings-section-appearance");
    assert_eq!(
        label(cx, window, "theme-new"),
        "Copy Night Engraving",
        "the door writes a copy at once, so it says Copy"
    );
}
