use gpui_kit::{AnyWindowHandle, AppContext as _, Entity, TestAppContext, px, size};
use kg_core::Workspace;

use crate::kagan::Kagan;
use crate::tests::kagan::{
    bounds_of, chord, click, focused_name, focused_of, grid_text, hint_of, label, open,
    open_kagan_menu, present, press_key, scroll_form_to_end, shell, shows, value_of,
    wait_for_screen, wait_until,
};
use kg_domain::{Op, OpResult, SkillOp};

#[cfg(unix)]
use crate::tests::kagan::thread_record;
#[cfg(unix)]
use crate::tests::plugin::plugin_agent;
use crate::tests::plugin::run;

fn show_skills(cx: &mut TestAppContext, kagan: &Entity<Kagan>, window: AnyWindowHandle) {
    cx.update_window(window, |_, window, cx| {
        kagan.update(cx, |kagan, cx| kagan.show_skills(window, cx));
    })
    .unwrap();
    cx.run_until_parked();
}

fn write_user_skill(data: &std::path::Path, name: &str) {
    let folder = data.join("skills").join(name);
    std::fs::create_dir_all(&folder).unwrap();
    std::fs::write(
        folder.join("SKILL.md"),
        format!("---\nname: {name}\ndescription: A user skill.\n---\n\nDo it.\n"),
    )
    .unwrap();
}

fn tab_to(cx: &mut TestAppContext, window: AnyWindowHandle, control: &str) {
    for _ in 0..8 {
        if focused_of(cx, window, control) == Some(true) {
            return;
        }
        cx.simulate_keystrokes(window, "tab");
        cx.run_until_parked();
    }
    panic!("Tab never reached {control}");
}

#[gpui_kit::test]
fn the_skills_page_opens_on_its_search(cx: &mut TestAppContext) {
    let (kagan, window, _data) = open(cx);
    show_skills(cx, &kagan, window);
    assert_eq!(focused_of(cx, window, "skills-search"), Some(true));
}

// Escape with nothing open leaves the page, as Automations and Settings do, and the keyboard goes
// back to the control the page opened from.
#[gpui_kit::test]
fn escape_on_the_skill_list_leaves_the_page_and_gives_the_keyboard_back(cx: &mut TestAppContext) {
    let (kagan, window, _data) = open(cx);
    let opener = focused_name(cx, window);
    assert!(opener.is_some(), "the window opens on a named control");
    show_skills(cx, &kagan, window);
    assert!(present(cx, window, "skills-title"), "the page did not open");

    cx.simulate_keystrokes(window, "escape");
    cx.run_until_parked();

    assert!(
        !present(cx, window, "skills-title"),
        "Escape did not leave the page"
    );
    assert_eq!(
        focused_name(cx, window),
        opener,
        "the keyboard did not return to the control the page opened from"
    );
}

// Opening a skill puts the keyboard on the page's first control, and Tab reports each of its own
// controls in turn, so no stop on the page is unnamed (decision 324).
#[gpui_kit::test]
fn a_skill_page_lands_on_its_back_link_and_reports_each_control(cx: &mut TestAppContext) {
    let (kagan, window, data) = open(cx);
    // Fork needs a project, and a disabled button takes no Tab stop.
    click(cx, window, "project-prj_kagan");
    cx.run_until_parked();
    write_user_skill(data.path(), "mine");
    show_skills(cx, &kagan, window);
    click(cx, window, "skill-row-mine");
    wait_until(cx, |cx| focused_of(cx, window, "skills-back") == Some(true));

    for control in ["skills-edit", "skills-delete", "skills-fork"] {
        cx.simulate_keystrokes(window, "tab");
        cx.run_until_parked();
        assert_eq!(
            focused_of(cx, window, control),
            Some(true),
            "{control} does not report the focus Tab lands on"
        );
    }
}

// The back link is a control as tall as the page's others and its ring keeps four points of air on
// each side of the word, so it reads as a control rather than a line of glyphs.
#[gpui_kit::test]
fn the_skills_back_link_rings_four_points_clear_of_its_word(cx: &mut TestAppContext) {
    let (kagan, window, _data) = open(cx);
    show_skills(cx, &kagan, window);
    click(cx, window, "skill-row-kg-cli");
    wait_until(cx, |cx| focused_of(cx, window, "skills-back") == Some(true));

    let back = bounds_of(cx, window, "skills-back");
    let word = bounds_of(cx, window, "skills-back-word");
    let control = cx.update(|cx| crate::theme::control_height(cx));
    let air = cx.update(|cx| crate::theme::space(crate::theme::SpaceStep::Xs, cx));
    assert!(
        back.size.height.as_f32() >= control,
        "the back link is {} points tall, under the {control}-point control its ring should match",
        back.size.height.as_f32()
    );
    let left = (word.origin.x - back.origin.x).as_f32();
    let right = (back.origin.x + back.size.width - word.origin.x - word.size.width).as_f32();
    assert!(
        (left - air).abs() < 0.5 && (right - air).abs() < 0.5,
        "the ring keeps {left} and {right} points around the word, not {air} each side"
    );
}

// The back link's word starts on the page's spine, the line the title and every row share; only
// its ring reaches back into the page's inset.
#[gpui_kit::test]
fn the_skills_back_word_starts_on_the_pages_spine(cx: &mut TestAppContext) {
    let (kagan, window, _data) = open(cx);
    show_skills(cx, &kagan, window);
    click(cx, window, "skill-row-kg-cli");
    wait_until(cx, |cx| focused_of(cx, window, "skills-back") == Some(true));

    let word = bounds_of(cx, window, "skills-back-word");
    let title = bounds_of(cx, window, "skills-detail-title");
    assert!(
        (word.origin.x - title.origin.x).abs() < gpui_kit::px(0.5),
        "the back link starts at {} and the title at {}",
        word.origin.x.as_f32(),
        title.origin.x.as_f32()
    );
}

// A read-only skill has no Edit or Delete, so its own control after the back link is Fork.
#[gpui_kit::test]
fn a_read_only_skill_page_tabs_from_its_back_link_to_fork(cx: &mut TestAppContext) {
    let (kagan, window, _data) = open(cx);
    click(cx, window, "project-prj_kagan");
    cx.run_until_parked();
    show_skills(cx, &kagan, window);
    click(cx, window, "skill-row-kg-cli");
    wait_until(cx, |cx| focused_of(cx, window, "skills-back") == Some(true));

    cx.simulate_keystrokes(window, "tab");
    cx.run_until_parked();

    assert_eq!(
        focused_of(cx, window, "skills-fork"),
        Some(true),
        "Fork does not report the focus Tab lands on"
    );
}

// A page's subtitle is one line that ends in an ellipsis rather than growing the header, even
// when the window is narrower than the sentence.
#[gpui_kit::test]
fn a_long_page_subtitle_keeps_one_line(cx: &mut TestAppContext) {
    let (kagan, window, _data) = open(cx);
    show_skills(cx, &kagan, window);
    cx.simulate_window_resize(window, size(px(680.), px(720.)));
    cx.run_until_parked();
    let subtitle = bounds_of(cx, window, "skills-title-subtitle");
    assert!(
        subtitle.size.height.as_f32() < 24.,
        "the subtitle took {} points, more than one caption line",
        subtitle.size.height.as_f32()
    );
}

#[gpui_kit::test]
fn the_skills_page_lists_the_built_in_skills(cx: &mut TestAppContext) {
    let (kagan, window, _data) = open(cx);
    show_skills(cx, &kagan, window);
    assert!(shows(cx, window, "skill-row-kg-cli"));
}

// A skill's description is cut to its one caption line, and the whole of it is the row's tooltip.
#[gpui_kit::test]
fn a_skill_rows_long_description_is_whole_in_its_tooltip(cx: &mut TestAppContext) {
    let (kagan, window, _data) = open(cx);
    show_skills(cx, &kagan, window);
    let listed =
        cx.update(|cx| Workspace::dispatch(Op::Skill(SkillOp::List { project_id: None }), cx));
    let OpResult::Skills { skills, .. } = cx.foreground_executor().block_test(listed).unwrap()
    else {
        panic!("skills");
    };
    let skill = skills
        .iter()
        .find(|skill| skill.name == "kg-prototype")
        .expect("the bundled kg-prototype skill");
    let tip = hint_of(cx, window, "skill-row-kg-prototype").unwrap_or_default();
    assert_eq!(
        tip, skill.description,
        "the row's tooltip is not its whole description"
    );
    assert!(
        skill.description.contains("show me"),
        "the description's trigger words are the part a cut would lose: {}",
        skill.description
    );
}

#[gpui_kit::test]
fn the_skills_shortcut_opens_the_page(cx: &mut TestAppContext) {
    let (_kagan, window, _data) = open(cx);
    cx.simulate_keystrokes(window, &chord("OpenSkills"));
    cx.run_until_parked();
    assert!(shows(cx, window, "skill-row-kg-cli"));
}

#[gpui_kit::test]
fn a_built_in_skill_opens_read_only(cx: &mut TestAppContext) {
    let (kagan, window, _data) = open(cx);
    show_skills(cx, &kagan, window);
    click(cx, window, "skill-row-kg-cli");
    cx.run_until_parked();
    assert!(shows(cx, window, "skills-read-only"));
    assert!(!shows(cx, window, "skills-edit"));
    assert!(!shows(cx, window, "skills-delete"));
}

#[gpui_kit::test]
fn a_user_skill_can_be_deleted_after_confirming(cx: &mut TestAppContext) {
    let (kagan, window, data) = open(cx);
    write_user_skill(data.path(), "mine");
    show_skills(cx, &kagan, window);
    click(cx, window, "skill-row-mine");
    cx.run_until_parked();
    click(cx, window, "skills-delete");
    assert!(shows(cx, window, "skills-confirm-delete"));
    assert!(data.path().join("skills/mine/SKILL.md").exists());
    click(cx, window, "skills-confirm-delete");
    cx.run_until_parked();
    assert!(!data.path().join("skills/mine").exists());
    assert!(!shows(cx, window, "skill-row-mine"));
    wait_until(cx, |cx| {
        focused_of(cx, window, "skills-search") == Some(true)
    });
}

// The question replaces the actions row, so the keyboard follows it: it lands on the safe answer,
// Escape cancels the question before the page, and Cancel hands the keyboard back to Delete.
#[gpui_kit::test]
fn the_delete_question_lands_on_cancel_and_hands_the_keyboard_back(cx: &mut TestAppContext) {
    let (kagan, window, data) = open(cx);
    write_user_skill(data.path(), "mine");
    show_skills(cx, &kagan, window);
    click(cx, window, "skill-row-mine");
    wait_until(cx, |cx| focused_of(cx, window, "skills-back") == Some(true));

    tab_to(cx, window, "skills-delete");
    press_key(cx, window, "enter");
    wait_until(cx, |cx| shows(cx, window, "skills-confirm-delete"));
    wait_until(cx, |cx| {
        focused_of(cx, window, "skills-confirm-cancel") == Some(true)
    });

    press_key(cx, window, "escape");
    wait_until(cx, |cx| !shows(cx, window, "skills-confirm-delete"));
    assert!(
        shows(cx, window, "skills-back"),
        "Escape closed the skill page instead of the question"
    );
    assert_eq!(
        focused_of(cx, window, "skills-delete"),
        Some(true),
        "Escape did not give the keyboard back to Delete"
    );

    press_key(cx, window, "enter");
    wait_until(cx, |cx| shows(cx, window, "skills-confirm-delete"));
    wait_until(cx, |cx| {
        focused_of(cx, window, "skills-confirm-cancel") == Some(true)
    });
    press_key(cx, window, "enter");
    wait_until(cx, |cx| !shows(cx, window, "skills-confirm-delete"));
    assert_eq!(
        focused_of(cx, window, "skills-delete"),
        Some(true),
        "Cancel did not give the keyboard back to Delete"
    );
}

// Cancel under the editor closes it and leaves the keyboard on the back link, as Save does.
#[gpui_kit::test]
fn cancelling_an_edit_returns_the_keyboard_to_the_back_link(cx: &mut TestAppContext) {
    let (kagan, window, data) = open(cx);
    write_user_skill(data.path(), "mine");
    show_skills(cx, &kagan, window);
    click(cx, window, "skill-row-mine");
    wait_until(cx, |cx| focused_of(cx, window, "skills-back") == Some(true));

    tab_to(cx, window, "skills-edit");
    press_key(cx, window, "enter");
    wait_until(cx, |cx| shows(cx, window, "skills-cancel-edit"));
    tab_to(cx, window, "skills-cancel-edit");

    press_key(cx, window, "enter");
    wait_until(cx, |cx| !shows(cx, window, "skills-cancel-edit"));
    assert_eq!(
        focused_of(cx, window, "skills-back"),
        Some(true),
        "Cancel left the keyboard on nothing"
    );
}

// A delete that fails closes the question and keeps the keyboard on the Delete it came from.
#[cfg(unix)]
#[gpui_kit::test]
fn a_delete_that_fails_keeps_the_keyboard_on_delete(cx: &mut TestAppContext) {
    use std::os::unix::fs::PermissionsExt as _;

    let (kagan, window, data) = open(cx);
    write_user_skill(data.path(), "mine");
    show_skills(cx, &kagan, window);
    click(cx, window, "skill-row-mine");
    wait_until(cx, |cx| focused_of(cx, window, "skills-back") == Some(true));

    tab_to(cx, window, "skills-delete");
    press_key(cx, window, "enter");
    wait_until(cx, |cx| {
        focused_of(cx, window, "skills-confirm-cancel") == Some(true)
    });
    // The skills folder refuses the removal, so Remove fails.
    let root = data.path().join("skills");
    std::fs::set_permissions(&root, std::fs::Permissions::from_mode(0o500)).unwrap();
    press_key(cx, window, "tab");
    press_key(cx, window, "enter");
    wait_until(cx, |cx| shows(cx, window, "skills-detail-notice"));
    std::fs::set_permissions(&root, std::fs::Permissions::from_mode(0o700)).unwrap();

    assert!(!shows(cx, window, "skills-confirm-delete"));
    assert_eq!(
        focused_of(cx, window, "skills-delete"),
        Some(true),
        "a failed delete left the keyboard on nothing"
    );
}

#[gpui_kit::test]
fn a_user_skill_opens_an_editor(cx: &mut TestAppContext) {
    let (kagan, window, data) = open(cx);
    write_user_skill(data.path(), "mine");
    show_skills(cx, &kagan, window);
    click(cx, window, "skill-row-mine");
    cx.run_until_parked();
    click(cx, window, "skills-edit");
    cx.run_until_parked();
    assert!(shows(cx, window, "skills-save"));
}

#[gpui_kit::test]
fn fork_opens_the_new_thread_screen_with_the_prompt_line(cx: &mut TestAppContext) {
    let (kagan, window, data) = open(cx);
    click(cx, window, "project-prj_kagan");
    cx.run_until_parked();
    write_user_skill(data.path(), "mine");
    show_skills(cx, &kagan, window);
    click(cx, window, "skill-row-mine");
    cx.run_until_parked();
    click(cx, window, "skills-fork");
    cx.run_until_parked();
    // The note is the last child of a form that scrolls; a chat agent's Run as row puts it below
    // the fold in this window.
    scroll_form_to_end(cx, window);
    assert!(shows(cx, window, "start-fork-note"));
}

#[gpui_kit::test]
fn saving_an_edit_shows_the_new_description(cx: &mut TestAppContext) {
    let (kagan, window, data) = open(cx);
    write_user_skill(data.path(), "mine");
    show_skills(cx, &kagan, window);
    click(cx, window, "skill-row-mine");
    cx.run_until_parked();
    click(cx, window, "skills-edit");
    cx.run_until_parked();
    let select_all = if cfg!(target_os = "macos") {
        "cmd-a"
    } else {
        "ctrl-a"
    };
    cx.simulate_keystrokes(window, select_all);
    cx.simulate_input(
        window,
        "---\nname: mine\ndescription: Edited now.\n---\n\nNew body.\n",
    );
    cx.run_until_parked();
    click(cx, window, "skills-save");
    wait_until(cx, |cx| {
        label(cx, window, "skills-field-description") == "Edited now."
    });
    assert!(!shows(cx, window, "skills-save"));
}

#[gpui_kit::test]
fn a_blank_skill_is_in_the_list_after_going_back(cx: &mut TestAppContext) {
    let (kagan, window, data) = open(cx);
    show_skills(cx, &kagan, window);
    click(cx, window, "skills-new");
    cx.run_until_parked();
    click(cx, window, "skills-blank");
    cx.run_until_parked();
    cx.simulate_input(window, "fresh-one");
    cx.run_until_parked();
    click(cx, window, "skills-create");
    wait_until(cx, |cx| shows(cx, window, "skills-back"));
    assert!(data.path().join("skills/fresh-one/SKILL.md").exists());
    click(cx, window, "skills-back");
    cx.run_until_parked();
    assert!(shows(cx, window, "skill-row-fresh-one"));
}

#[gpui_kit::test]
fn a_skill_row_opens_from_the_keyboard_and_escape_goes_back(cx: &mut TestAppContext) {
    let (kagan, window, _data) = open(cx);
    show_skills(cx, &kagan, window);
    for _ in 0..40 {
        if focused_of(cx, window, "skill-row-kg-cli") == Some(true) {
            break;
        }
        cx.simulate_keystrokes(window, "tab");
        cx.run_until_parked();
    }
    assert_eq!(focused_of(cx, window, "skill-row-kg-cli"), Some(true));
    cx.simulate_keystrokes(window, "enter");
    cx.run_until_parked();
    assert!(shows(cx, window, "skills-read-only"));
    cx.simulate_keystrokes(window, "escape");
    cx.run_until_parked();
    assert!(shows(cx, window, "skill-row-kg-cli"));
}

fn fork_to_start(
    cx: &mut TestAppContext,
    kagan: &Entity<Kagan>,
    window: AnyWindowHandle,
    data: &std::path::Path,
) {
    click(cx, window, "project-prj_kagan");
    cx.run_until_parked();
    write_user_skill(data, "mine");
    show_skills(cx, kagan, window);
    click(cx, window, "skill-row-mine");
    cx.run_until_parked();
    click(cx, window, "skills-fork");
    cx.run_until_parked();
}

fn start_with_program(
    cx: &mut TestAppContext,
    kagan: &Entity<Kagan>,
    window: AnyWindowHandle,
    program: &str,
) {
    cx.update_window(window, |_, window, cx| {
        let picker = kagan.read(cx).picker_entity();
        picker.update(cx, |picker, cx| {
            picker.use_custom(program, "", window, cx);
        });
    })
    .unwrap();
    click(cx, window, "start");
}

#[gpui_kit::test]
fn a_forked_thread_gets_the_prompt_typed_in(cx: &mut TestAppContext) {
    let (kagan, window, data) = open(cx);
    fork_to_start(cx, &kagan, window, data.path());
    start_with_program(cx, &kagan, window, shell());
    wait_for_screen(cx, &kagan, |cx| {
        grid_text(cx, &kagan).contains("Make a new skill")
    });
}

#[gpui_kit::test]
fn a_fork_types_nothing_when_its_thread_does_not_start(cx: &mut TestAppContext) {
    let (kagan, window, data) = open(cx);
    fork_to_start(cx, &kagan, window, data.path());
    start_with_program(cx, &kagan, window, "/nonexistent/kagan-no-such-program");
    cx.run_until_parked();
    assert!(!grid_text(cx, &kagan).contains("Make a new skill"));
    assert!(!shows(cx, window, "prompt-notice"));
}

#[gpui_kit::test]
fn asking_for_the_open_page_again_keeps_its_place(cx: &mut TestAppContext) {
    let (kagan, window, _data) = open(cx);
    show_skills(cx, &kagan, window);
    click(cx, window, "skill-row-kg-cli");
    cx.run_until_parked();
    show_skills(cx, &kagan, window);
    assert!(shows(cx, window, "skills-read-only"));
}

#[gpui_kit::test]
fn the_filter_menu_narrows_the_list_to_one_source(cx: &mut TestAppContext) {
    let (kagan, window, data) = open(cx);
    write_user_skill(data.path(), "mine");
    show_skills(cx, &kagan, window);
    click(cx, window, "skills-filter");
    cx.run_until_parked();
    click(cx, window, "skills-filter-3");
    cx.run_until_parked();
    assert!(shows(cx, window, "skill-row-mine"));
    assert!(!shows(cx, window, "skill-row-kg-cli"));
}

fn first_row_by_tab(cx: &mut TestAppContext, window: AnyWindowHandle) -> Option<&'static str> {
    for _ in 0..80 {
        if focused_of(cx, window, "skill-row-mine") == Some(true) {
            return Some("mine");
        }
        if focused_of(cx, window, "skill-row-kg-cli") == Some(true) {
            return Some("kg-cli");
        }
        cx.simulate_keystrokes(window, "tab");
        cx.run_until_parked();
    }
    None
}

#[gpui_kit::test]
fn the_default_sort_lists_by_name(cx: &mut TestAppContext) {
    let (kagan, window, data) = open(cx);
    write_user_skill(data.path(), "mine");
    show_skills(cx, &kagan, window);
    assert_eq!(first_row_by_tab(cx, window), Some("kg-cli"));
}

#[gpui_kit::test]
fn the_sort_menu_reverses_the_order(cx: &mut TestAppContext) {
    let (kagan, window, data) = open(cx);
    write_user_skill(data.path(), "mine");
    show_skills(cx, &kagan, window);
    click(cx, window, "skills-sort");
    cx.run_until_parked();
    click(cx, window, "skills-sort-1");
    cx.run_until_parked();
    assert_eq!(first_row_by_tab(cx, window), Some("mine"));
}

#[gpui_kit::test]
fn a_new_skill_starts_from_the_template_picked_in_the_menu(cx: &mut TestAppContext) {
    let (kagan, window, _data) = open(cx);
    show_skills(cx, &kagan, window);
    click(cx, window, "skills-new");
    cx.run_until_parked();
    click(cx, window, "skills-blank");
    cx.run_until_parked();
    cx.simulate_input(window, "review-me");
    cx.run_until_parked();
    click(cx, window, "skills-template");
    cx.run_until_parked();
    click(cx, window, "skills-template-ReviewPr");
    cx.run_until_parked();
    click(cx, window, "skills-create");
    wait_until(cx, |cx| shows(cx, window, "skills-back"));
    assert!(label(cx, window, "skills-field-description").starts_with("Review a pull request"));
}

fn first_row_among(
    cx: &mut TestAppContext,
    window: AnyWindowHandle,
    names: &[&str],
) -> Option<String> {
    for _ in 0..80 {
        for name in names {
            if focused_of(cx, window, &format!("skill-row-{name}")) == Some(true) {
                return Some((*name).to_owned());
            }
        }
        cx.simulate_keystrokes(window, "tab");
        cx.run_until_parked();
    }
    None
}

#[gpui_kit::test]
fn project_first_keeps_names_in_order_inside_each_source(cx: &mut TestAppContext) {
    let (kagan, window, data) = open(cx);
    write_user_skill(data.path(), "beta-skill");
    write_user_skill(data.path(), "alpha-skill");
    show_skills(cx, &kagan, window);
    click(cx, window, "skills-sort");
    cx.run_until_parked();
    click(cx, window, "skills-sort-3");
    cx.run_until_parked();
    assert_eq!(
        first_row_among(cx, window, &["alpha-skill", "beta-skill"]).as_deref(),
        Some("alpha-skill")
    );
}

#[gpui_kit::test]
fn yours_with_no_skills_says_so_and_points_at_new_skill(cx: &mut TestAppContext) {
    let (kagan, window, _data) = open(cx);
    show_skills(cx, &kagan, window);
    click(cx, window, "skills-filter");
    cx.run_until_parked();
    click(cx, window, "skills-filter-3");
    wait_until(cx, |cx| shows(cx, window, "skills-empty"));
    assert_eq!(
        label(cx, window, "skills-empty"),
        "No skills of your own yet."
    );
    assert_eq!(
        label(cx, window, "skills-empty-line"),
        "Make one with New skill."
    );
    click(cx, window, "skills-new");
    wait_until(cx, |cx| {
        label(cx, window, "skills-empty-line") == "Describe the first one above."
    });
}

#[gpui_kit::test]
fn kagans_menu_marks_the_room_that_is_open(cx: &mut TestAppContext) {
    let (kagan, window, _data) = open(cx);
    show_skills(cx, &kagan, window);
    open_kagan_menu(cx, window);
    assert_eq!(
        value_of(cx, window, "kagan-menu-skills").as_deref(),
        Some("shown")
    );
    assert_eq!(value_of(cx, window, "kagan-menu-automations"), None);
}

#[gpui_kit::test]
fn a_name_error_clears_once_the_person_types_again(cx: &mut TestAppContext) {
    let (kagan, window, _data) = open(cx);
    show_skills(cx, &kagan, window);
    click(cx, window, "skills-new");
    cx.run_until_parked();
    click(cx, window, "skills-blank");
    cx.run_until_parked();
    cx.simulate_input(window, "Bad Name!");
    click(cx, window, "skills-create");
    wait_until(cx, |cx| shows(cx, window, "skills-notice"));
    click(cx, window, "skills-name");
    cx.simulate_input(window, "x");
    wait_until(cx, |cx| !shows(cx, window, "skills-notice"));
}

#[gpui_kit::test]
fn save_in_project_says_why_it_is_unavailable_without_a_project(cx: &mut TestAppContext) {
    let (kagan, window, _data) = open(cx);
    show_skills(cx, &kagan, window);
    click(cx, window, "skills-new");
    wait_until(cx, |cx| shows(cx, window, "skills-scope-reason"));
}

#[gpui_kit::test]
fn the_start_op_opens_the_new_skill_box(cx: &mut TestAppContext) {
    let (_kagan, window, _data) = open(cx);
    run(cx, Op::Skill(SkillOp::Start)).unwrap();
    wait_until(cx, |cx| shows(cx, window, "skills-ask"));
    assert_eq!(focused_of(cx, window, "skills-ask"), Some(true));
}

#[gpui_kit::test]
fn build_skill_without_a_description_says_what_to_type(cx: &mut TestAppContext) {
    let (kagan, window, _data) = open(cx);
    show_skills(cx, &kagan, window);
    click(cx, window, "skills-new");
    cx.run_until_parked();
    click(cx, window, "skills-build");
    wait_until(cx, |cx| {
        label(cx, window, "skills-notice") == "Say what the skill should do first."
    });
}

#[gpui_kit::test]
fn tab_across_the_new_skill_row_never_leaves_nothing_focused(cx: &mut TestAppContext) {
    let (_kagan, window, _data) = open(cx);
    run(cx, Op::Skill(SkillOp::Start)).unwrap();
    wait_until(cx, |cx| shows(cx, window, "skills-ask"));
    for step in 0..3 {
        cx.simulate_keystrokes(window, "tab");
        cx.run_until_parked();
        assert!(
            focused_name(cx, window).is_some(),
            "tab {step} left nothing focused"
        );
    }
}

#[gpui_kit::test]
fn escape_from_the_new_skill_box_returns_to_its_search(cx: &mut TestAppContext) {
    let (kagan, window, _data) = open(cx);
    show_skills(cx, &kagan, window);
    click(cx, window, "skills-new");
    wait_until(cx, |cx| shows(cx, window, "skills-ask"));
    cx.simulate_keystrokes(window, "escape");
    wait_until(cx, |cx| !shows(cx, window, "skills-ask"));
    assert_eq!(focused_of(cx, window, "skills-search"), Some(true));
}

#[gpui_kit::test]
fn escape_in_a_skill_detail_closes_it_after_the_new_skill_box_was_open(cx: &mut TestAppContext) {
    let (kagan, window, _data) = open(cx);
    show_skills(cx, &kagan, window);
    click(cx, window, "skills-new");
    wait_until(cx, |cx| shows(cx, window, "skills-ask"));
    click(cx, window, "skill-row-kg-cli");
    wait_until(cx, |cx| shows(cx, window, "skills-back"));
    cx.simulate_keystrokes(window, "escape");
    wait_until(cx, |cx| !shows(cx, window, "skills-back"));
    assert!(shows(cx, window, "skills-ask"));
    assert_eq!(focused_of(cx, window, "skills-ask"), Some(true));
}

#[gpui_kit::test]
fn enter_in_the_blank_row_creates_the_skill(cx: &mut TestAppContext) {
    let (kagan, window, data) = open(cx);
    show_skills(cx, &kagan, window);
    click(cx, window, "skills-new");
    cx.run_until_parked();
    click(cx, window, "skills-blank");
    cx.run_until_parked();
    cx.simulate_input(window, "enter-made");
    cx.simulate_keystrokes(window, "enter");
    wait_until(cx, |cx| shows(cx, window, "skills-back"));
    assert!(data.path().join("skills/enter-made/SKILL.md").exists());
}

#[gpui_kit::test]
fn a_second_create_submit_while_the_first_is_in_flight_is_ignored(cx: &mut TestAppContext) {
    let (kagan, window, data) = open(cx);
    show_skills(cx, &kagan, window);
    click(cx, window, "skills-new");
    cx.run_until_parked();
    click(cx, window, "skills-blank");
    cx.run_until_parked();
    cx.simulate_input(window, "fresh-one");
    cx.dispatch_keystroke(window, kg_core::parse_key("enter").unwrap());
    cx.dispatch_keystroke(window, kg_core::parse_key("x").unwrap());
    cx.dispatch_keystroke(window, kg_core::parse_key("enter").unwrap());
    wait_until(cx, |cx| shows(cx, window, "skills-back"));
    assert!(data.path().join("skills/fresh-one/SKILL.md").exists());
    assert!(!data.path().join("skills/fresh-onex").exists());
}

#[cfg(unix)]
#[gpui_kit::test]
fn enter_in_the_ask_row_builds_the_skill(cx: &mut TestAppContext) {
    let (kagan, window, data) = open(cx);
    plugin_agent(
        cx,
        data.path(),
        "printf 'Ready> '\nread line\nprintf 'SUBMITTED:%s' \"$line\"\nsleep 30",
    );
    show_skills(cx, &kagan, window);
    click(cx, window, "skills-new");
    wait_until(cx, |cx| shows(cx, window, "skills-ask"));
    cx.simulate_input(window, "review pull requests");
    cx.simulate_keystrokes(window, "enter");
    wait_until(cx, |cx| grid_text(cx, &kagan).contains("kg-skill-creator"));
    assert!(!grid_text(cx, &kagan).contains("SUBMITTED:"));
}

#[cfg(unix)]
#[gpui_kit::test]
fn build_skill_starts_a_personal_thread_with_the_creator_skill(cx: &mut TestAppContext) {
    let (kagan, window, data) = open(cx);
    plugin_agent(
        cx,
        data.path(),
        "printf 'Ready> '\nread line\nprintf 'SUBMITTED:%s' \"$line\"\nsleep 30",
    );
    show_skills(cx, &kagan, window);
    click(cx, window, "skills-new");
    cx.run_until_parked();
    cx.simulate_input(window, "review pull requests and name the files to check");
    cx.run_until_parked();
    click(cx, window, "skills-build");
    wait_until(cx, |cx| {
        grid_text(cx, &kagan).contains(
            "Build a kagan skill that does this: review pull requests and name the files to check",
        )
    });
    let id = cx.update(|cx| kagan.read(cx).shown_thread(cx)).unwrap();
    let thread = thread_record(cx, &id);
    assert_eq!(thread.title, "New skill");
    assert_eq!(thread.project_id.0, "personal");
    assert_eq!(thread.provider, "aider");
    let text = grid_text(cx, &kagan);
    assert!(text.contains("kg-skill-creator"));
    assert!(text.contains("kg skill new <name>"));
    assert!(!text.contains("--project"));
    assert!(!text.contains("SUBMITTED:"));
}

#[cfg(unix)]
#[gpui_kit::test]
fn build_skill_saves_in_the_project_when_the_person_picks_it(cx: &mut TestAppContext) {
    let (kagan, window, data) = open(cx);
    plugin_agent(cx, data.path(), "printf 'Ready> '\nread line\nsleep 30");
    click(cx, window, "project-prj_kagan");
    cx.run_until_parked();
    show_skills(cx, &kagan, window);
    click(cx, window, "skills-new");
    cx.run_until_parked();
    cx.simulate_input(window, "write release notes");
    cx.run_until_parked();
    click(cx, window, "skills-scope");
    cx.run_until_parked();
    click(cx, window, "skills-scope-Project");
    cx.run_until_parked();
    click(cx, window, "skills-build");
    wait_until(cx, |cx| grid_text(cx, &kagan).contains("prj_kagan"));
    assert!(grid_text(cx, &kagan).contains("--project"));
}

#[gpui_kit::test]
fn the_header_close_leaves_the_skills_page(cx: &mut TestAppContext) {
    let (kagan, window, _data) = open(cx);
    show_skills(cx, &kagan, window);
    assert!(shows(cx, window, "skills-title"), "the page did not open");
    click(cx, window, "skills-close");
    cx.run_until_parked();
    assert!(!present(cx, window, "skills-title"), "Close did not leave");
}

#[gpui_kit::test]
fn the_header_close_leaves_the_skills_page_from_the_keyboard(cx: &mut TestAppContext) {
    let (kagan, window, _data) = open(cx);
    show_skills(cx, &kagan, window);
    cx.simulate_keystrokes(window, "shift-tab");
    cx.run_until_parked();
    assert_eq!(
        focused_of(cx, window, "skills-close"),
        Some(true),
        "Shift-Tab did not reach the Skills close"
    );
    assert!(shows(cx, window, "skills-title"), "the page did not open");
    cx.simulate_keystrokes(window, "enter");
    cx.run_until_parked();
    assert!(!present(cx, window, "skills-title"), "Enter did not leave");
}

// C18: the new-skill box is the one inline form: its fields sit in the form, and its actions end
// that form at the right edge.
#[gpui_kit::test]
fn the_new_skill_box_is_one_inline_form(cx: &mut TestAppContext) {
    let (kagan, window, _data) = open(cx);
    show_skills(cx, &kagan, window);
    click(cx, window, "skills-new");
    cx.run_until_parked();
    assert!(shows(cx, window, "skills-ask-form"));
    assert!(shows(cx, window, "skills-ask"));
    assert!(shows(cx, window, "skills-scope"));
    assert!(shows(cx, window, "skills-build"));
    let form = bounds_of(cx, window, "skills-ask-form");
    let build = bounds_of(cx, window, "skills-build");
    assert_eq!(
        build.right(),
        form.right(),
        "the form's actions end at the form's right edge"
    );
    click(cx, window, "skills-blank");
    cx.run_until_parked();
    assert!(shows(cx, window, "skills-create-form"));
    assert!(shows(cx, window, "skills-name"));
    assert!(shows(cx, window, "skills-template"));
    assert!(shows(cx, window, "skills-create"));
}

// C18: the source is said once, by the filter, with what each one holds; a row says its name.
#[gpui_kit::test]
fn the_filter_names_each_source_with_its_count(cx: &mut TestAppContext) {
    let (kagan, window, data) = open(cx);
    write_user_skill(data.path(), "mine");
    show_skills(cx, &kagan, window);
    click(cx, window, "skills-filter");
    cx.run_until_parked();
    let built_in = label(cx, window, "skills-filter-1");
    assert!(built_in.starts_with("Built in ("), "{built_in}");
    assert_eq!(label(cx, window, "skills-filter-3"), "Yours (1)");
}

// Pages #4: Save closes the editor at once, so the frame before the reloaded skill arrives already
// hands the keyboard to the back link rather than leaving the page with no owner.
#[gpui_kit::test]
fn saving_an_edit_lands_on_the_back_link_at_once(cx: &mut TestAppContext) {
    let (kagan, window, data) = open(cx);
    write_user_skill(data.path(), "mine");
    show_skills(cx, &kagan, window);
    click(cx, window, "skill-row-mine");
    wait_until(cx, |cx| focused_of(cx, window, "skills-back") == Some(true));
    click(cx, window, "skills-edit");
    wait_until(cx, |cx| shows(cx, window, "skills-save"));
    cx.update_window(window, |_, window, cx| {
        let save = gpui_kit::ElementId::Name("skills-save".into());
        crate::ui_dispatch::click(window, &save, cx).unwrap();
    })
    .unwrap();
    // Run one task at a time and stop the moment the editor is gone, before the reload lands.
    let executor = cx.executor();
    for _ in 0..10_000 {
        if !shows(cx, window, "skills-save") {
            break;
        }
        if !executor.tick() {
            executor.advance_clock(std::time::Duration::from_millis(50));
        }
    }
    assert!(
        !shows(cx, window, "skills-save"),
        "Save never closed the editor"
    );
    assert_eq!(
        focused_of(cx, window, "skills-back"),
        Some(true),
        "Save left the page with no keyboard owner"
    );
    wait_until(cx, |cx| shows(cx, window, "skills-field-description"));
}
