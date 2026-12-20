use std::time::Duration;

use gpui::{AnyWindowHandle, AppContext as _, ElementId, TestAppContext, px, size};

use serde_json::json;

use kg_domain::{Op, PluginId, PluginOp};
use kg_plugins::PluginHost;

use super::{install_plugins, run_op, saved, tab_to};
use crate::kagan::screen_read;
use crate::tests::kagan::{
    click, label, open, open_settings, open_with_plugins_then, present, press_key, selected_of,
    shows, value_of, wait_until,
};

#[gpui::test]
fn picking_a_section_shows_only_its_rows(cx: &mut TestAppContext) {
    let (_kagan, window, _data) = open(cx);
    open_settings(cx, window);
    click(cx, window, "settings-section-appearance");
    assert_eq!(
        selected_of(cx, window, "settings-section-appearance"),
        Some(true)
    );
    assert!(present(cx, window, "setting-row-theme"));
    assert!(present(cx, window, "setting-row-mode"));
    assert!(!present(cx, window, "setting-row-notify"));

    click(cx, window, "settings-section-general");
    assert!(present(cx, window, "setting-row-notify"));
    assert!(!present(cx, window, "setting-row-theme"));
}

#[gpui::test]
fn search_finds_a_row_in_another_section_and_jumps_there(cx: &mut TestAppContext) {
    let (_kagan, window, _data) = open(cx);
    open_settings(cx, window);
    tab_to(cx, window, "settings-search");
    cx.simulate_input(window, "text size");
    cx.run_until_parked();
    assert!(present(cx, window, "settings-result-appearance-0"));
    assert!(!present(cx, window, "settings-section-general"));
    assert!(
        present(cx, window, "setting-row-terminal-font-size"),
        "the content follows the highlighted result's page"
    );

    click(cx, window, "settings-result-appearance-0");
    cx.run_until_parked();
    assert_eq!(
        selected_of(cx, window, "settings-section-appearance"),
        Some(true)
    );
    assert!(present(cx, window, "setting-row-terminal-font-size"));
    assert!(present(cx, window, "settings-section-general"));
}

// A shortcut's result names the page that draws the control, not the Keyboard page it is listed
// on, and opens that page.
#[gpui::test]
fn a_settings_shortcut_names_the_page_that_draws_it(cx: &mut TestAppContext) {
    let (_kagan, window, _data) = open(cx);
    open_settings(cx, window);
    tab_to(cx, window, "settings-search");
    cx.simulate_input(window, "copy theme");
    cx.run_until_parked();
    let result = "settings-result-appearance-0";
    assert_eq!(label(cx, window, result), "Copy theme…");
    assert!(
        shows(cx, window, "setting-row-theme"),
        "the preview shows Appearance"
    );
    click(cx, window, result);
    cx.run_until_parked();
    assert_eq!(
        selected_of(cx, window, "settings-section-appearance"),
        Some(true)
    );
    assert!(present(cx, window, "setting-row-theme"));
}

#[gpui::test]
fn a_search_with_no_match_says_so_and_keeps_the_page(cx: &mut TestAppContext) {
    let (_kagan, window, _data) = open(cx);
    open_settings(cx, window);
    tab_to(cx, window, "settings-search");
    cx.simulate_input(window, "zzzz");
    cx.run_until_parked();
    assert!(present(cx, window, "settings-search-none"));
    assert!(
        present(cx, window, "setting-row-agent-integration"),
        "the covered page stays while no result is highlighted"
    );
}

#[gpui::test]
fn escape_clears_the_search_then_leaves_settings_wherever_focus_is(cx: &mut TestAppContext) {
    let (kagan, window, _data) = open(cx);
    open_settings(cx, window);
    tab_to(cx, window, "settings-search");
    cx.simulate_input(window, "theme");
    cx.run_until_parked();
    // The first Escape clears even after the keyboard has left the search box.
    cx.simulate_keystrokes(window, "tab");
    cx.simulate_keystrokes(window, "tab");
    cx.run_until_parked();
    press_key(cx, window, "escape");
    cx.run_until_parked();
    assert_eq!(
        value_of(cx, window, "settings-search").as_deref(),
        Some(""),
        "the first Escape clears the search"
    );
    assert!(
        cx.update(|cx| screen_read::in_settings(kagan.read(cx))),
        "the first Escape keeps Settings open"
    );
    press_key(cx, window, "escape");
    cx.run_until_parked();
    assert!(
        !cx.update(|cx| screen_read::in_settings(kagan.read(cx))),
        "the second Escape closes Settings"
    );

    // A reopen starts on the sections, never on the search the person left behind.
    open_settings(cx, window);
    cx.run_until_parked();
    assert_eq!(value_of(cx, window, "settings-search").as_deref(), Some(""));
    assert!(present(cx, window, "settings-section-general"));
    assert!(!present(cx, window, "settings-result-appearance-0"));
}

#[gpui::test]
fn the_close_button_also_clears_the_search(cx: &mut TestAppContext) {
    let (kagan, window, _data) = open(cx);
    open_settings(cx, window);
    tab_to(cx, window, "settings-search");
    cx.simulate_input(window, "theme");
    cx.run_until_parked();
    click(cx, window, "settings-close");
    cx.run_until_parked();
    assert!(!cx.update(|cx| screen_read::in_settings(kagan.read(cx))));
    open_settings(cx, window);
    cx.run_until_parked();
    assert_eq!(value_of(cx, window, "settings-search").as_deref(), Some(""));
    assert!(present(cx, window, "settings-section-general"));
}

#[gpui::test]
fn a_plugin_with_settings_is_listed_under_plugins(cx: &mut TestAppContext) {
    let (_kagan, window, _data) = open_with_plugins_then(cx, install_plugins);
    cx.run_until_parked();
    open_settings(cx, window);
    assert!(present(
        cx,
        window,
        "settings-section-plugin-dev.test.prefs"
    ));

    click(cx, window, "settings-section-plugin-dev.test.prefs");
    assert!(present(cx, window, "setting-row-dev.test.prefs/sounds"));
    assert!(!present(cx, window, "setting-row-notify"));
}

#[gpui::test]
fn the_ask_before_archiving_switch_saves_the_preference(cx: &mut TestAppContext) {
    let (_kagan, window, _data) = open(cx);
    open_settings(cx, window);
    click(cx, window, "settings-section-general");
    assert!(present(cx, window, "setting-row-confirm-archive"));
    cx.run_until_parked();
    assert_eq!(saved(cx, "confirm-archive"), json!(null));
    assert_eq!(
        value_of(cx, window, "confirm-archive").as_deref(),
        Some("on"),
        "a parent asks before its children leave"
    );
    click(cx, window, "confirm-archive");
    assert_eq!(saved(cx, "confirm-archive"), json!(false));
    click(cx, window, "confirm-archive");
    assert_eq!(saved(cx, "confirm-archive"), json!(true));
}

#[gpui::test]
fn the_chat_links_switch_starts_on_and_saves_the_preference(cx: &mut TestAppContext) {
    let (_kagan, window, _data) = open(cx);
    open_settings(cx, window);
    click(cx, window, "settings-section-general");
    assert!(present(cx, window, "setting-row-chat-links"));
    cx.run_until_parked();
    assert_eq!(saved(cx, "chat-links-browser"), json!(null));
    assert_eq!(
        value_of(cx, window, "chat-links").as_deref(),
        Some("on"),
        "chat links open in the built-in browser until turned off"
    );
    click(cx, window, "chat-links");
    assert_eq!(saved(cx, "chat-links-browser"), json!(false));
    wait_until(cx, |cx| {
        value_of(cx, window, "chat-links").as_deref() == Some("off")
    });
    click(cx, window, "chat-links");
    assert_eq!(saved(cx, "chat-links-browser"), json!(true));
    wait_until(cx, |cx| {
        value_of(cx, window, "chat-links").as_deref() == Some("on")
    });
}

#[gpui::test]
fn the_copy_on_select_switch_starts_on_when_nothing_is_saved(cx: &mut TestAppContext) {
    let (_kagan, window, _data) = open(cx);
    open_settings(cx, window);
    click(cx, window, "settings-section-general");
    cx.run_until_parked();
    assert_eq!(saved(cx, "terminal-copy-on-select"), json!(null));
    assert_eq!(
        value_of(cx, window, "copy-on-select").as_deref(),
        Some("on")
    );
}

#[gpui::test]
fn enter_after_typing_opens_the_first_result_not_the_old_cursor(cx: &mut TestAppContext) {
    let (_kagan, window, _data) = open(cx);
    open_settings(cx, window);
    click(cx, window, "settings-section-updates");
    tab_to(cx, window, "settings-search");
    cx.simulate_input(window, "a");
    cx.run_until_parked();
    cx.simulate_keystrokes(window, "enter");
    cx.run_until_parked();
    assert_eq!(
        selected_of(cx, window, "settings-section-general"),
        Some(true)
    );
}

#[gpui::test]
fn down_in_the_search_box_moves_to_the_next_result(cx: &mut TestAppContext) {
    let (_kagan, window, _data) = open(cx);
    open_settings(cx, window);
    tab_to(cx, window, "settings-search");
    cx.simulate_input(window, "text size");
    cx.run_until_parked();
    cx.simulate_keystrokes(window, "down");
    cx.run_until_parked();
    cx.simulate_keystrokes(window, "enter");
    cx.run_until_parked();
    assert_eq!(
        selected_of(cx, window, "settings-section-keyboard"),
        Some(true)
    );
}

#[gpui::test]
fn a_plugin_section_comes_back_after_its_plugin_reloads(cx: &mut TestAppContext) {
    let (_kagan, window, _data) = open_with_plugins_then(cx, install_plugins);
    cx.run_until_parked();
    open_settings(cx, window);
    click(cx, window, "settings-section-plugin-dev.test.prefs");
    cx.update(|cx| {
        PluginHost::global(cx).update(cx, |host, cx| {
            host.disable_loaded(&PluginId("dev.test.prefs".into()), cx);
        });
    });
    cx.run_until_parked();
    assert!(present(cx, window, "setting-row-notify"));

    run_op(
        cx,
        Op::Plugin(PluginOp::Reload {
            id: PluginId("dev.test.prefs".into()),
            thread_id: None,
        }),
    );
    cx.run_until_parked();
    assert!(present(cx, window, "setting-row-dev.test.prefs/sounds"));
}

#[gpui::test]
fn a_result_in_a_lower_group_scrolls_into_view(cx: &mut TestAppContext) {
    let (_kagan, window, _data) = open(cx);
    open_settings(cx, window);
    click(cx, window, "settings-section-keyboard");
    assert!(!shows(cx, window, "setting-row-FindInDiff"));
    click(cx, window, "settings-search");
    cx.simulate_input(window, "find in diff");
    cx.run_until_parked();
    click(cx, window, "settings-result-shortcuts-review-0");
    cx.run_until_parked();
    assert!(shows(cx, window, "setting-row-FindInDiff"));
}

#[gpui::test]
fn search_finds_a_keyboard_row_by_its_key(cx: &mut TestAppContext) {
    let (_kagan, window, _data) = open(cx);
    open_settings(cx, window);
    click(cx, window, "settings-search");
    let key = if cfg!(target_os = "macos") {
        "cmd-shift-j"
    } else {
        "ctrl-shift-j"
    };
    cx.simulate_input(window, key);
    cx.run_until_parked();
    assert!(present(cx, window, "settings-result-shortcuts-window-0"));
    click(cx, window, "settings-result-shortcuts-window-0");
    cx.run_until_parked();
    assert_eq!(
        selected_of(cx, window, "settings-section-keyboard"),
        Some(true)
    );
    assert!(present(cx, window, "setting-row-NextThreadNeedingYou"));
}

#[gpui::test]
fn the_chosen_section_is_kept_when_settings_reopens(cx: &mut TestAppContext) {
    let (_kagan, window, _data) = open(cx);
    open_settings(cx, window);
    click(cx, window, "settings-section-appearance");
    cx.simulate_keystrokes(window, "escape");
    cx.run_until_parked();
    open_settings(cx, window);
    cx.run_until_parked();
    assert_eq!(
        selected_of(cx, window, "settings-section-appearance"),
        Some(true)
    );
}

fn height_of(cx: &mut TestAppContext, window: AnyWindowHandle, id: &str) -> f32 {
    cx.update_window(window, |_, window, _| {
        crate::ui_registry::find(window, &ElementId::Name(id.into()))
            .map(|element| f32::from(element.bounds.size.height))
    })
    .unwrap()
    .unwrap()
}

#[gpui::test]
fn the_cursor_ring_does_not_change_a_row_height(cx: &mut TestAppContext) {
    let (_kagan, window, _data) = open(cx);
    open_settings(cx, window);
    tab_to(cx, window, "settings-search");
    cx.simulate_keystrokes(window, "tab");
    cx.run_until_parked();
    let at_rest = height_of(cx, window, "settings-section-appearance");
    cx.simulate_keystrokes(window, "down");
    cx.run_until_parked();
    let with_ring = height_of(cx, window, "settings-section-appearance");
    assert_eq!(at_rest, with_ring, "the ring moved the row");
}

fn bounds_of(cx: &mut TestAppContext, window: AnyWindowHandle, id: &str) -> (f32, f32, f32, f32) {
    crate::tests::kagan::bounds_found(cx, window, id).unwrap()
}

#[gpui::test]
fn the_section_heading_starts_one_page_gap_below_the_top(cx: &mut TestAppContext) {
    let (_kagan, window, _data) = open(cx);
    open_settings(cx, window);
    let (_, page_top, _, _) = bounds_of(cx, window, "settings-page");
    let (_, heading_top, _, heading_height) = bounds_of(cx, window, "settings-section-heading");
    let (_, group_top, _, _) = bounds_of(cx, window, "settings-group-agents");
    let gap = cx.update(|cx| crate::theme::space(crate::theme::SpaceStep::Xl, cx));
    assert!(
        (heading_top - page_top - gap).abs() < 0.5,
        "the heading at {} below the top, expected {gap}",
        heading_top - page_top
    );
    assert!(
        group_top >= heading_top + heading_height,
        "the first group starts over the heading"
    );
}

#[gpui::test]
fn a_note_runs_past_half_the_row(cx: &mut TestAppContext) {
    let (_kagan, window, _data) = open(cx);
    open_settings(cx, window);
    click(cx, window, "settings-section-general");
    let (_, _, row_width, _) = bounds_of(cx, window, "setting-row-agent-rules");
    let (_, _, note_width, _) = bounds_of(cx, window, "setting-row-agent-rules-note");
    assert!(
        note_width > row_width * 0.6,
        "the note is {note_width} px of a {row_width} px row"
    );
}

#[gpui::test]
fn a_plain_row_is_inset_16_by_12(cx: &mut TestAppContext) {
    let (_kagan, window, _data) = open(cx);
    open_settings(cx, window);
    click(cx, window, "settings-section-general");
    let (row_x, row_y, _, _) = bounds_of(cx, window, "setting-row-notify");
    let (title_x, title_y, _, _) = bounds_of(cx, window, "setting-row-notify-title");
    let (across, down) = cx.update(|cx| {
        (
            crate::theme::space(crate::theme::SpaceStep::Lg, cx),
            crate::theme::space(crate::theme::SpaceStep::Md, cx),
        )
    });
    assert!(
        (title_x - row_x - across).abs() < 0.5,
        "across {}",
        title_x - row_x
    );
    assert!(
        (title_y - row_y - down).abs() < 0.5,
        "down {}",
        title_y - row_y
    );
}

#[gpui::test]
fn the_title_and_the_search_box_share_a_left_edge(cx: &mut TestAppContext) {
    let (_kagan, window, _data) = open(cx);
    open_settings(cx, window);
    let (title_x, _, _, _) = bounds_of(cx, window, "settings-title");
    let (search_x, _, _, _) = bounds_of(cx, window, "settings-search");
    assert!(
        (title_x - search_x).abs() < 0.5,
        "title {title_x}, search {search_x}"
    );
}

#[gpui::test]
fn the_nav_search_and_the_section_heading_share_a_top_edge(cx: &mut TestAppContext) {
    let (_kagan, window, _data) = open(cx);
    open_settings(cx, window);
    click(cx, window, "settings-section-installed");
    let (_, heading_y, _, _) = bounds_of(cx, window, "settings-section-heading");
    let (_, search_y, _, _) = bounds_of(cx, window, "settings-search");
    assert!(
        (heading_y - search_y).abs() < 2.,
        "heading {heading_y}, search {search_y}"
    );
    assert_eq!(label(cx, window, "settings-section-installed"), "Plugins");
    assert!(present(cx, window, "settings-new-plugin"));
    click(cx, window, "settings-section-general");
    assert!(!present(cx, window, "settings-new-plugin"));
}

#[gpui::test]
fn a_one_group_section_has_no_repeated_heading(cx: &mut TestAppContext) {
    let (_kagan, window, _data) = open(cx);
    open_settings(cx, window);
    click(cx, window, "settings-section-updates");
    assert!(!present(cx, window, "settings-heading-updates"));
}

#[gpui::test]
fn the_settings_list_and_search_report_their_roles(cx: &mut TestAppContext) {
    let (_kagan, window, _data) = open(cx);
    open_settings(cx, window);
    let role = cx
        .update_window(window, |_, window, _| {
            crate::ui_registry::find(window, &ElementId::Name("settings-sections".into()))
                .and_then(|element| element.role)
        })
        .unwrap();
    assert_eq!(role, Some(gpui::Role::List));
}

#[gpui::test]
fn the_row_a_search_result_opens_is_marked(cx: &mut TestAppContext) {
    let (_kagan, window, _data) = open(cx);
    open_settings(cx, window);
    tab_to(cx, window, "settings-search");
    cx.simulate_input(window, "text size");
    cx.run_until_parked();
    cx.simulate_keystrokes(window, "enter");
    cx.run_until_parked();
    assert_eq!(
        selected_of(cx, window, "setting-row-terminal-font-size"),
        Some(true)
    );
}

#[gpui::test]
fn a_title_match_leads_and_the_plugins_heading_lists_its_sections(cx: &mut TestAppContext) {
    let (_kagan, window, _data) = open_with_plugins_then(cx, install_plugins);
    cx.run_until_parked();
    open_settings(cx, window);
    click(cx, window, "settings-search");
    cx.simulate_input(window, "plugin");
    cx.run_until_parked();
    assert_eq!(
        label(cx, window, "settings-result-installed-0"),
        "Install a plugin",
        "the first result is a title that says plugin, not a note that holds the word"
    );
    assert_eq!(
        label(cx, window, "settings-result-activity-1"),
        "Plugin status"
    );
    assert!(
        present(cx, window, "settings-section-plugin-dev.test.prefs"),
        "the Plugins heading did not list the sections under it"
    );
}

// UX-2: a Tab stop below the fold is scrolled into view, so the ring and the caret are never off
// the page.
#[gpui::test]
fn tabbing_to_a_control_below_the_fold_brings_it_into_view(cx: &mut TestAppContext) {
    let (_kagan, window, _data) = open(cx);
    open_settings(cx, window);
    click(cx, window, "settings-section-general");
    assert!(
        !shows(cx, window, "delete-archived-days"),
        "the days field is already on screen, so this test proves nothing"
    );
    tab_to(cx, window, "delete-archived-days");
    assert!(
        shows(cx, window, "delete-archived-days"),
        "Tab landed on a control below the fold without scrolling to it"
    );
}

// C-1: a plugin page's Select and Choose… report their own focus, so the reveal sees them.
#[gpui::test]
fn tabbing_to_a_plugin_select_and_choose_brings_them_into_view(cx: &mut TestAppContext) {
    let (_kagan, window, _data) = open_with_plugins_then(cx, install_plugins);
    cx.run_until_parked();
    open_settings(cx, window);
    click(cx, window, "settings-section-plugin-dev.test.prefs");
    cx.simulate_window_resize(window, size(px(640.), px(220.)));
    cx.run_until_parked();
    let select = "setting-select-dev.test.prefs/tier";
    let choose = "choose-dev.test.prefs/folder";
    assert!(
        !shows(cx, window, select),
        "the select is already on screen, so this test proves nothing"
    );
    tab_to(cx, window, select);
    assert!(
        shows(cx, window, select),
        "Tab landed on the plugin's select below the fold without scrolling to it"
    );
    tab_to(cx, window, choose);
    assert!(
        shows(cx, window, choose),
        "Tab landed on the plugin's Choose… below the fold without scrolling to it"
    );
}

#[gpui::test]
fn a_search_result_brings_its_row_into_view_and_marks_it_for_a_moment(cx: &mut TestAppContext) {
    let (_kagan, window, _data) = open(cx);
    open_settings(cx, window);
    click(cx, window, "settings-search");
    cx.simulate_input(window, "skill");
    cx.run_until_parked();
    let result = "settings-result-shortcuts-window-0";
    assert_eq!(label(cx, window, result), "Skills");
    click(cx, window, result);
    cx.run_until_parked();
    assert!(
        shows(cx, window, "setting-row-OpenSkills"),
        "the matched row stayed below the fold"
    );
    assert_eq!(
        selected_of(cx, window, "setting-row-OpenSkills"),
        Some(true),
        "the matched row was not marked"
    );
    cx.executor().advance_clock(Duration::from_millis(2100));
    cx.run_until_parked();
    assert_ne!(
        selected_of(cx, window, "setting-row-OpenSkills"),
        Some(true),
        "the mark outlived the jump"
    );
}

#[gpui::test]
fn closing_settings_returns_to_the_skills_page_it_covered(cx: &mut TestAppContext) {
    let (kagan, window, _data) = open(cx);
    cx.simulate_keystrokes(window, &crate::tests::kagan::chord("OpenSkills"));
    cx.run_until_parked();
    assert!(shows(cx, window, "skills-search"));
    cx.simulate_keystrokes(window, &crate::tests::kagan::chord("OpenSettings"));
    cx.run_until_parked();
    assert!(cx.update(|cx| screen_read::in_settings(kagan.read(cx))));
    cx.simulate_keystrokes(window, "escape");
    cx.run_until_parked();
    assert!(!cx.update(|cx| screen_read::in_settings(kagan.read(cx))));
    assert!(
        shows(cx, window, "skills-search"),
        "Close threw away the page Settings covered"
    );
}

// R15: the default program lives on the project's page, so Settings search leads to
// the door that opens it, for the words a person would try.
#[gpui::test]
fn the_settings_search_finds_the_program_door(cx: &mut TestAppContext) {
    let (_kagan, window, _data) = open(cx);
    open_settings(cx, window);
    for query in ["program", "programs", "agent", "default program"] {
        click(cx, window, "settings-search");
        cx.simulate_input(window, query);
        cx.run_until_parked();
        let found = cx
            .update_window(window, |_, window, _| {
                crate::ui_registry::snapshots(window)
                    .into_iter()
                    .any(|element| {
                        element.label.as_deref() == Some("Default program")
                            && element.path.last().is_some_and(|id| {
                                matches!(id, ElementId::Name(name) if name.starts_with("settings-result-"))
                            })
                    })
            })
            .unwrap();
        assert!(found, "no Default program result for {query:?}");
        press_key(cx, window, "escape");
        cx.run_until_parked();
    }
    click(cx, window, "program-door");
    cx.run_until_parked();
    assert!(
        present(cx, window, "setting-row-project-program"),
        "the door did not open the project's own Default program row"
    );
}

// The Programs group follows Agents on General, as docs/look.md lists the page.
#[gpui::test]
fn the_programs_group_follows_agents(cx: &mut TestAppContext) {
    let (_kagan, window, _data) = open(cx);
    open_settings(cx, window);
    click(cx, window, "settings-section-general");
    let (_, agents, _, _) = bounds_of(cx, window, "settings-group-agents");
    let (_, programs, _, _) = bounds_of(cx, window, "settings-group-program");
    let (_, archived, _, _) = bounds_of(cx, window, "settings-group-archived");
    assert!(
        agents < programs && programs < archived,
        "General draws Agents at {agents}, Programs at {programs}, Archived at {archived}"
    );
}

// The Notifications choice is a settings row's control like Mode and Density: its segmented frame
// sits at the row's right end and centres on the row's title and note, not under them.
#[gpui::test]
fn the_notifications_choice_sits_at_its_rows_end_like_density(cx: &mut TestAppContext) {
    let (_kagan, window, _data) = open(cx);
    open_settings(cx, window);
    // The narrowest content width Settings is asked to hold.
    cx.simulate_window_resize(window, size(px(696.), px(720.)));
    cx.run_until_parked();
    click(cx, window, "settings-section-appearance");
    let density = control_over_text(cx, window, "setting-row-density", "density");
    click(cx, window, "settings-section-general");
    let notify = control_over_text(cx, window, "setting-row-notify", "notify");
    assert!(
        (notify - density).abs() < 0.5,
        "the Notifications choice sits {notify} points off its text, where Density sits {density}"
    );
    let (row_x, _, row_width, _) = bounds_of(cx, window, "setting-row-notify");
    let (x, _, width, _) = bounds_of(cx, window, "notify");
    assert!(
        x + width <= row_x + row_width + 0.5,
        "the choice runs past its row: {} against {}",
        x + width,
        row_x + row_width
    );
    assert_eq!(label(cx, window, "notify-all"), "All");
    assert_eq!(label(cx, window, "notify-asks"), "Questions");
    assert_eq!(label(cx, window, "notify-off"), "Off");
}

// How far the control's centre sits below its row's title-and-note block.
fn control_over_text(
    cx: &mut TestAppContext,
    window: AnyWindowHandle,
    row: &str,
    control: &str,
) -> f32 {
    let (_, title, _, _) = bounds_of(cx, window, &format!("{row}-title"));
    let (_, note, _, note_height) = bounds_of(cx, window, &format!("{row}-note"));
    let text = (title + note + note_height) / 2.;
    let (_, top, _, height) = bounds_of(cx, window, control);
    top + height / 2. - text
}
