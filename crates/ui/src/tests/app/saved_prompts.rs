use gpui_kit::component::input::InputEvent;
use gpui_kit::{AnyWindowHandle, AppContext as _, Entity, TestAppContext};
use kg_core::Workspace;
use kg_domain::{Op, OpError, OpResult, SavedPrompt, SavedPromptId, SavedPromptOp, WindowOp};
#[cfg(unix)]
use kg_domain::{SettingsOp, ThreadOp};

use crate::kagan::Kagan;
use crate::kagan::commands::search as commands_search;
use crate::kagan::commands::state as commands_state;
#[cfg(unix)]
use crate::tests::kagan::run_shell;
use crate::tests::kagan::{
    chord, click, focused_name, label, open, press_key, shows, value_of, wait_until,
};
use crate::tests::plugin::panels::disabled_of;

fn dispatch(cx: &mut TestAppContext, op: Op) -> OpResult {
    outcome(cx, op).unwrap()
}

fn outcome(cx: &mut TestAppContext, op: Op) -> Result<OpResult, OpError> {
    let task = cx.update(|cx| Workspace::dispatch(op, cx));
    let result = cx.foreground_executor().block_test(task);
    cx.run_until_parked();
    result
}

fn query(cx: &mut TestAppContext, window: AnyWindowHandle, kagan: &Entity<Kagan>, text: &str) {
    let state = cx
        .update(|cx| commands_search(kagan.read(cx)))
        .expect("the command list is open");
    cx.update_window(window, |_, window, cx| {
        // A test types into the layer's field the way the person does: the value and the change.
        state.update(cx, |state, cx| {
            state.set_value(text, window, cx);
            cx.emit(InputEvent::Change);
        });
    })
    .unwrap();
    cx.run_until_parked();
}

fn add(cx: &mut TestAppContext, title: &str, body: &str) -> SavedPrompt {
    match dispatch(
        cx,
        Op::SavedPrompt(SavedPromptOp::Add {
            title: title.into(),
            body: Some(body.into()),
            file: None,
        }),
    ) {
        OpResult::SavedPrompt(prompt) => prompt,
        other => panic!("{other:?}"),
    }
}

fn default_key(name: &str) -> String {
    kg_domain::default_chord(name, kg_domain::KeyPlatform::host()).unwrap_or_default()
}

fn star_key() -> String {
    default_key("StarSavedPrompt")
}

fn new_key() -> String {
    default_key("NewSavedPrompt")
}

// Deleting a saved prompt asks the person first, so the test waits for the question and answers it.
fn approve_delete(cx: &mut TestAppContext) {
    wait_until(cx, |cx| {
        cx.read(|cx| Workspace::global(cx).read(cx).approvals().next().is_some())
    });
    let id = cx
        .read(|cx| {
            Workspace::global(cx)
                .read(cx)
                .approvals()
                .next()
                .map(|a| a.id.clone())
        })
        .expect("the delete is waiting for the person");
    let answer = cx.update(|cx| Workspace::answer_standalone(id, "approve".into(), cx));
    cx.foreground_executor().block_test(answer).unwrap();
    cx.run_until_parked();
}

fn delete_key() -> String {
    default_key("DeleteSavedPrompt")
}

fn save_key() -> String {
    default_key("SaveSavedPrompt")
}

fn row(id: &SavedPromptId) -> String {
    format!("saved-prompt-{}", id.0)
}

fn open_menu(cx: &mut TestAppContext, window: AnyWindowHandle, id: &SavedPromptId) {
    click(cx, window, &format!("saved-prompt-menu-{}", id.0));
    cx.run_until_parked();
}

#[gpui_kit::test]
fn the_command_list_opens_saved_prompts_and_can_search_star_delete_and_add(
    cx: &mut TestAppContext,
) {
    let (kagan, window, _data) = open(cx);
    let notes = add(cx, "Notes", "remember this");
    let other = add(cx, "Other", "Hello body");
    dispatch(cx, Op::Window(WindowOp::CommandList));
    query(cx, window, &kagan, "saved prompts");
    assert!(shows(cx, window, "command-OpenSavedPrompts"));
    click(cx, window, "command-OpenSavedPrompts");
    assert!(shows(cx, window, &row(&notes.id)));
    assert!(shows(cx, window, &row(&other.id)));
    assert_eq!(
        value_of(cx, window, &format!("saved-prompt-star-{}", notes.id.0)).as_deref(),
        Some("unstarred")
    );
    query(cx, window, &kagan, "hello");
    assert!(!shows(cx, window, &row(&notes.id)));
    assert!(shows(cx, window, &row(&other.id)));
    open_menu(cx, window, &other.id);
    let star = format!("saved-prompt-star-action-{}", other.id.0);
    wait_until(cx, |cx| shows(cx, window, &star));
    click(cx, window, &star);
    cx.run_until_parked();
    assert_eq!(
        value_of(cx, window, &format!("saved-prompt-star-{}", other.id.0)).as_deref(),
        Some("starred")
    );
    open_menu(cx, window, &other.id);
    let delete = format!("saved-prompt-delete-{}", other.id.0);
    wait_until(cx, |cx| shows(cx, window, &delete));
    click(cx, window, &delete);
    cx.run_until_parked();
    approve_delete(cx);
    assert!(cx.update(|cx| commands_state(kagan.read(cx))).is_none());
    dispatch(cx, Op::Window(WindowOp::SavedPrompts));
    cx.run_until_parked();
    assert!(!shows(cx, window, &row(&other.id)));
    query(cx, window, &kagan, "");
    click(cx, window, "saved-prompt-new");
    assert!(shows(cx, window, "saved-prompt-title"));
    click(cx, window, "saved-prompt-title");
    cx.simulate_input(window, "Fresh");
    click(cx, window, "saved-prompt-body");
    cx.simulate_input(window, "fresh body");
    click(cx, window, "saved-prompt-save");
    cx.run_until_parked();
    assert!(has_value(cx, window, "fresh body"));
}

// A draft hides the list and its search; cancelling the draft puts the search back.
#[gpui_kit::test]
fn cancelling_a_draft_restores_the_search(cx: &mut TestAppContext) {
    let (kagan, window, _data) = open(cx);
    let notes = add(cx, "Morning notes", "the body");
    add(cx, "Evening notes", "the other body");
    dispatch(cx, Op::Window(WindowOp::SavedPrompts));
    cx.run_until_parked();
    query(cx, window, &kagan, "Morning");
    assert!(shows(cx, window, &row(&notes.id)));
    click(cx, window, "saved-prompt-new");
    cx.run_until_parked();
    click(cx, window, "saved-prompt-title");
    cx.simulate_keystrokes(window, "escape");
    cx.run_until_parked();
    assert_eq!(
        value_of(cx, window, "command-search"),
        Some("Morning".to_owned()),
        "the search the draft hid came back"
    );
    assert!(shows(cx, window, &row(&notes.id)));
}

// A search that leaves no row says so, apart from a library that stores nothing.
#[gpui_kit::test]
fn a_search_with_no_row_says_no_saved_prompt_matches(cx: &mut TestAppContext) {
    let (kagan, window, _data) = open(cx);
    add(cx, "Morning notes", "the body");
    dispatch(cx, Op::Window(WindowOp::SavedPrompts));
    cx.run_until_parked();
    query(cx, window, &kagan, "zzzz");
    assert_eq!(
        label(cx, window, "saved-prompts-empty"),
        "No saved prompt matches."
    );
}

// An empty draft never reaches the store: Save is off and the footer says what it still needs.
#[gpui_kit::test]
fn an_empty_saved_prompt_says_what_save_needs(cx: &mut TestAppContext) {
    let (_kagan, window, _data) = open(cx);
    dispatch(cx, Op::Window(WindowOp::SavedPrompts));
    cx.run_until_parked();
    click(cx, window, "saved-prompt-new");
    cx.run_until_parked();
    assert_eq!(disabled_of(cx, window, "saved-prompt-save"), Some(true));
    assert_eq!(
        label(cx, window, "saved-prompt-needs"),
        "A saved prompt needs a title."
    );
    // The send key saves a draft too, and takes the same rule.
    cx.simulate_keystrokes(window, &chord("SendChat"));
    cx.run_until_parked();
    assert!(
        shows(cx, window, "saved-prompt-title"),
        "an empty draft saved"
    );
    click(cx, window, "saved-prompt-title");
    cx.simulate_input(window, "Fresh");
    cx.run_until_parked();
    assert_eq!(
        label(cx, window, "saved-prompt-needs"),
        "A saved prompt needs text."
    );
    click(cx, window, "saved-prompt-body");
    cx.simulate_input(window, "fresh body");
    cx.run_until_parked();
    assert_eq!(disabled_of(cx, window, "saved-prompt-save"), Some(false));
    assert!(!shows(cx, window, "saved-prompt-needs"));
    click(cx, window, "saved-prompt-save");
    cx.run_until_parked();
    assert!(
        !shows(cx, window, "saved-prompt-title"),
        "Save did not close"
    );
}

// The page keys stop at either end of a short list rather than wrapping around it.
#[gpui_kit::test]
fn the_page_keys_stop_at_the_ends_of_a_saved_prompt_list(cx: &mut TestAppContext) {
    let (kagan, window, _data) = open(cx);
    add(cx, "Notes", "remember this");
    add(cx, "Other", "Hello body");
    dispatch(cx, Op::Window(WindowOp::SavedPrompts));
    cx.run_until_parked();
    let state = cx
        .update(|cx| commands_state(kagan.read(cx)))
        .expect("the saved prompts are open");
    let selected = |cx: &mut TestAppContext| {
        cx.update(|cx| state.read(cx).selected_index().map(|index| index.row))
    };
    press_key(cx, window, "pageup");
    cx.run_until_parked();
    assert_eq!(
        selected(cx),
        Some(0),
        "PageUp from no row wrapped to the last"
    );
    press_key(cx, window, "pagedown");
    cx.run_until_parked();
    assert_eq!(selected(cx), Some(1), "a page stopped one short");
    press_key(cx, window, "pagedown");
    cx.run_until_parked();
    assert_eq!(selected(cx), Some(1), "PageDown wrapped to the first row");
}

// A title over the store's limit is refused by the form, in the form's own sentence.
#[gpui_kit::test]
fn a_saved_prompt_title_over_the_limit_says_so(cx: &mut TestAppContext) {
    let (_kagan, window, _data) = open(cx);
    dispatch(cx, Op::Window(WindowOp::SavedPrompts));
    cx.run_until_parked();
    click(cx, window, "saved-prompt-new");
    cx.run_until_parked();
    click(cx, window, "saved-prompt-body");
    cx.simulate_input(window, "fresh body");
    click(cx, window, "saved-prompt-title");
    cx.simulate_input(window, &"t".repeat(kg_domain::TITLE_MAX + 1));
    cx.run_until_parked();
    assert_eq!(disabled_of(cx, window, "saved-prompt-save"), Some(true));
    assert_eq!(
        label(cx, window, "saved-prompt-needs"),
        "A saved prompt title is at most 200 characters."
    );
    assert!(
        !shows(cx, window, "saved-prompt-notice"),
        "the store's own message was shown"
    );
    cx.simulate_keystrokes(window, &chord("SendChat"));
    cx.run_until_parked();
    assert!(
        shows(cx, window, "saved-prompt-title"),
        "an over-long title saved"
    );
}

// The store holds one prompt per title, ignoring case, so a title the list shows keeps Save off in
// the form's own words instead of coming back from the store in its lowercase message.
#[gpui_kit::test]
fn a_title_the_list_already_shows_keeps_save_off(cx: &mut TestAppContext) {
    let (_kagan, window, _data) = open(cx);
    let one = add(cx, "One", "first body");
    dispatch(cx, Op::Window(WindowOp::SavedPrompts));
    cx.run_until_parked();
    click(cx, window, "saved-prompt-new");
    cx.run_until_parked();
    click(cx, window, "saved-prompt-title");
    cx.simulate_input(window, " one ");
    click(cx, window, "saved-prompt-body");
    cx.simulate_input(window, "duplicate body");
    cx.run_until_parked();
    assert_eq!(disabled_of(cx, window, "saved-prompt-save"), Some(true));
    assert_eq!(
        label(cx, window, "saved-prompt-needs"),
        "A saved prompt with this title already exists."
    );
    assert!(
        !shows(cx, window, "saved-prompt-notice"),
        "the store's own message was shown"
    );
    cx.simulate_keystrokes(window, &chord("SendChat"));
    cx.run_until_parked();
    assert!(
        shows(cx, window, "saved-prompt-title"),
        "a duplicate title saved"
    );
    // An edit keeps its own title: the list holds that name and Save still sends.
    press_key(cx, window, "escape");
    cx.run_until_parked();
    open_menu(cx, window, &one.id);
    wait_until(cx, |cx| {
        shows(cx, window, &format!("saved-prompt-edit-{}", one.id.0))
    });
    click(cx, window, &format!("saved-prompt-edit-{}", one.id.0));
    cx.run_until_parked();
    assert_eq!(disabled_of(cx, window, "saved-prompt-save"), Some(false));
    assert!(!shows(cx, window, "saved-prompt-needs"));
}

// The search hides rows, but a draft still reads every stored title: the query goes when the
// draft opens, so a title the list was filtered out of keeps Save off.
#[gpui_kit::test]
fn a_title_a_search_hides_keeps_save_off(cx: &mut TestAppContext) {
    let (kagan, window, _data) = open(cx);
    let notes = add(cx, "Notes", "remember this");
    add(cx, "Prompt 1", "first body");
    dispatch(cx, Op::Window(WindowOp::SavedPrompts));
    cx.run_until_parked();
    query(cx, window, &kagan, "Prompt 1");
    assert!(
        !shows(cx, window, &format!("saved-prompt-{}", notes.id.0)),
        "the search did not hide Notes"
    );
    click(cx, window, "saved-prompt-new");
    cx.run_until_parked();
    click(cx, window, "saved-prompt-title");
    cx.simulate_input(window, "Notes");
    click(cx, window, "saved-prompt-body");
    cx.simulate_input(window, "duplicate body");
    cx.run_until_parked();
    assert_eq!(disabled_of(cx, window, "saved-prompt-save"), Some(true));
    assert_eq!(
        label(cx, window, "saved-prompt-needs"),
        "A saved prompt with this title already exists."
    );
    assert!(
        !shows(cx, window, "saved-prompt-notice"),
        "the store's own message was shown"
    );
    cx.simulate_keystrokes(window, &chord("SendChat"));
    cx.run_until_parked();
    assert!(
        shows(cx, window, "saved-prompt-title"),
        "a title the search hid saved"
    );
}

// A page is the rows the card shows: nine of these two-line rows fit its cap, so a page moves nine
// and leaves the tenth row as the first one the person had not seen.
#[gpui_kit::test]
fn a_page_key_moves_the_saved_prompts_by_the_rows_the_card_shows(cx: &mut TestAppContext) {
    let (kagan, window, _data) = open(cx);
    for title in [
        "One", "Two", "Three", "Four", "Five", "Six", "Seven", "Eight", "Nine", "Ten", "Eleven",
        "Twelve",
    ] {
        add(cx, title, "a body");
    }
    dispatch(cx, Op::Window(WindowOp::SavedPrompts));
    cx.run_until_parked();
    let state = cx
        .update(|cx| commands_state(kagan.read(cx)))
        .expect("the saved prompts are open");
    let selected = |cx: &mut TestAppContext| {
        cx.update(|cx| state.read(cx).selected_index().map(|index| index.row))
    };
    assert_eq!(selected(cx), Some(0), "the list opens on its first row");
    press_key(cx, window, "pagedown");
    cx.run_until_parked();
    assert_eq!(
        selected(cx),
        Some(9),
        "a page is the nine rows the card shows, not ten"
    );
    press_key(cx, window, "pagedown");
    cx.run_until_parked();
    assert_eq!(
        selected(cx),
        Some(11),
        "the second page stops on the last row"
    );
}

// A Save the draft still waits on takes no Tab: Enter there would do nothing.
#[gpui_kit::test]
fn a_save_the_draft_waits_on_is_not_a_tab_stop(cx: &mut TestAppContext) {
    let (_kagan, window, _data) = open(cx);
    dispatch(cx, Op::Window(WindowOp::SavedPrompts));
    cx.run_until_parked();
    click(cx, window, "saved-prompt-new");
    cx.run_until_parked();
    let mut seen = Vec::new();
    for _ in 0..3 {
        press_key(cx, window, "tab");
        seen.push(focused_name(cx, window));
    }
    assert_eq!(seen[0].as_deref(), Some("saved-prompt-body"));
    assert_eq!(seen[1].as_deref(), Some("saved-prompt-cancel"));
    assert_eq!(
        seen[2].as_deref(),
        Some("saved-prompt-back"),
        "Tab landed on the disabled Save: {seen:?}"
    );
    click(cx, window, "saved-prompt-title");
    cx.simulate_input(window, "Fresh");
    click(cx, window, "saved-prompt-body");
    cx.simulate_input(window, "fresh body");
    cx.run_until_parked();
    press_key(cx, window, "tab");
    press_key(cx, window, "tab");
    cx.run_until_parked();
    assert_eq!(
        focused_name(cx, window).as_deref(),
        Some("saved-prompt-save"),
        "a Save the draft can send is a Tab stop"
    );
}

fn has_value(cx: &mut TestAppContext, window: AnyWindowHandle, value: &str) -> bool {
    cx.update_window(window, |_, window, _| {
        crate::ui_registry::snapshots(window)
            .iter()
            .any(|element| element.visible && element.value.as_deref() == Some(value))
    })
    .unwrap()
}

// The row menu is its own layer: Escape closes it and leaves the saved list open.
// Tab rings the card's own stops and wraps; it never reaches the activity strip or the rail.
#[gpui_kit::test]
fn tab_stays_inside_the_saved_prompt_layer(cx: &mut TestAppContext) {
    let (_kagan, window, _data) = open(cx);
    add(cx, "Notes", "remember this");
    dispatch(cx, Op::Window(WindowOp::SavedPrompts));
    cx.run_until_parked();
    let mut seen = Vec::new();
    for _ in 0..4 {
        press_key(cx, window, "tab");
        seen.push(focused_name(cx, window));
    }
    assert!(
        seen[0]
            .as_deref()
            .is_some_and(|name| name.starts_with("saved-prompt-menu-")),
        "the selected row's menu: {seen:?}"
    );
    assert_eq!(seen[1].as_deref(), Some("saved-prompt-new"));
    assert_eq!(seen[3], seen[0], "Tab wrapped inside the card");
    for name in &seen {
        assert!(
            name.as_deref() != Some("activity-toggle")
                && name.as_deref() != Some("left-sidebar-toggle"),
            "Tab reached {name:?}, outside the layer"
        );
    }
    press_key(cx, window, "shift-tab");
    let back = focused_name(cx, window);
    assert!(
        back.as_deref() != Some("activity-toggle")
            && back.as_deref() != Some("left-sidebar-toggle"),
        "Shift-Tab left the card: {back:?}"
    );
}

// The selected row's `…` is a Tab stop, and Enter opens it.
// An empty list has no row to open, so no Tab stop lands on an undrawn `…`.
#[gpui_kit::test]
fn tab_on_an_empty_list_skips_the_row_menu(cx: &mut TestAppContext) {
    let (_kagan, window, _data) = open(cx);
    dispatch(cx, Op::Window(WindowOp::SavedPrompts));
    cx.run_until_parked();
    for _ in 0..3 {
        press_key(cx, window, "tab");
        assert!(
            !focused_name(cx, window)
                .as_deref()
                .is_some_and(|name| name.starts_with("saved-prompt-menu-")),
            "Tab landed on a menu with no row"
        );
    }
}

#[gpui_kit::test]
fn the_row_menu_is_a_tab_stop_and_enter_opens_it(cx: &mut TestAppContext) {
    let (_kagan, window, _data) = open(cx);
    let notes = add(cx, "Notes", "remember this");
    dispatch(cx, Op::Window(WindowOp::SavedPrompts));
    cx.run_until_parked();
    press_key(cx, window, "tab");
    assert!(
        focused_name(cx, window)
            .as_deref()
            .is_some_and(|name| name.starts_with("saved-prompt-menu-")),
        "the selected row's menu has the keyboard"
    );
    press_key(cx, window, "enter");
    wait_until(cx, |cx| {
        shows(cx, window, &format!("saved-prompt-edit-{}", notes.id.0))
    });
}

// Edit has a key, so a keyboard-only person can reach the form.
#[gpui_kit::test]
fn the_edit_key_opens_the_selected_prompt(cx: &mut TestAppContext) {
    let (_kagan, window, _data) = open(cx);
    let _notes = add(cx, "Notes", "remember this");
    dispatch(cx, Op::Window(WindowOp::SavedPrompts));
    cx.run_until_parked();
    cx.simulate_keystrokes(window, &default_key("EditSavedPrompt"));
    cx.run_until_parked();
    assert!(shows(cx, window, "saved-prompt-title"));
    assert_eq!(
        value_of(cx, window, "saved-prompt-title").as_deref(),
        Some("Notes")
    );
}

// Enter is a new line in the Text area; the composer's send key saves the draft.
#[gpui_kit::test]
fn the_draft_takes_enter_as_a_line_and_the_send_key_as_save(cx: &mut TestAppContext) {
    let (kagan, window, _data) = open(cx);
    dispatch(cx, Op::Window(WindowOp::SavedPrompts));
    cx.run_until_parked();
    click(cx, window, "saved-prompt-new");
    click(cx, window, "saved-prompt-title");
    cx.simulate_input(window, "Lines");
    click(cx, window, "saved-prompt-body");
    cx.simulate_input(window, "one");
    press_key(cx, window, "enter");
    cx.simulate_input(window, "two");
    assert!(shows(cx, window, "saved-prompt-body"), "Enter did not save");
    assert!(
        has_value(cx, window, "one\ntwo"),
        "Enter did not make a line"
    );
    cx.simulate_keystrokes(window, &chord("SendChat"));
    cx.run_until_parked();
    wait_until(cx, |cx| !shows(cx, window, "saved-prompt-body"));
    assert!(cx.update(|cx| commands_state(kagan.read(cx))).is_some());
    assert!(
        has_value(cx, window, "one\ntwo"),
        "the saved text has both lines"
    );
}

#[gpui_kit::test]
fn escape_closes_the_row_menu_and_keeps_the_list(cx: &mut TestAppContext) {
    let (kagan, window, _data) = open(cx);
    let notes = add(cx, "Notes", "remember this");
    dispatch(cx, Op::Window(WindowOp::SavedPrompts));
    cx.run_until_parked();
    open_menu(cx, window, &notes.id);
    let delete = format!("saved-prompt-delete-{}", notes.id.0);
    wait_until(cx, |cx| shows(cx, window, &delete));
    press_key(cx, window, "escape");
    cx.run_until_parked();
    assert!(!shows(cx, window, &delete), "the menu closed");
    assert!(shows(cx, window, "command-list"), "the list stayed open");
    assert!(
        cx.update(|cx| commands_state(kagan.read(cx))).is_some(),
        "the layer is still there"
    );
}

#[gpui_kit::test]
fn the_new_saved_prompt_draft_lives_in_the_same_layer(cx: &mut TestAppContext) {
    let (kagan, window, _data) = open(cx);
    dispatch(cx, Op::Window(WindowOp::SavedPrompts));
    cx.run_until_parked();
    assert!(shows(cx, window, "saved-prompts-empty"));
    click(cx, window, "saved-prompt-new");
    assert!(
        shows(cx, window, "command-list"),
        "the draft is in the layer"
    );
    assert!(shows(cx, window, "overlay-scrim"));
    assert!(shows(cx, window, "saved-prompt-head"));
    assert!(shows(cx, window, "saved-prompt-back"));
    assert_eq!(label(cx, window, "saved-prompt-title-label"), "Title");
    assert_eq!(label(cx, window, "saved-prompt-body-label"), "Text");
    assert!(shows(cx, window, "saved-prompt-save"));
    assert!(shows(cx, window, "saved-prompt-cancel"));
    assert!(
        !shows(cx, window, "saved-prompts-empty"),
        "the list's empty text is not drawn while drafting"
    );
    click(cx, window, "saved-prompt-back");
    cx.run_until_parked();
    assert!(!shows(cx, window, "saved-prompt-head"));
    assert!(cx.update(|cx| commands_state(kagan.read(cx))).is_some());
    assert!(shows(cx, window, "saved-prompts-empty"));
}

#[gpui_kit::test]
fn a_saved_prompt_row_is_a_two_line_row(cx: &mut TestAppContext) {
    let (_kagan, window, _data) = open(cx);
    let notes = add(cx, "Notes", "remember this");
    let other = add(cx, "Other", "and this");
    dispatch(cx, Op::Window(WindowOp::SavedPrompts));
    cx.run_until_parked();
    let top = |cx: &mut TestAppContext, id: &SavedPromptId| {
        cx.update_window(window, |_, window, _| {
            crate::ui_registry::bounds(window, &row(id)).map(|bounds| bounds.origin.y.as_f32())
        })
        .unwrap()
        .expect("the row has bounds")
    };
    assert_eq!(
        top(cx, &other.id) - top(cx, &notes.id),
        44.,
        "a title over its text"
    );
    assert!(
        !shows(cx, window, "overlay-fade"),
        "a short list draws no fade"
    );
}

// A long draft stops at the list's 420 points and scrolls its text inside.
#[gpui_kit::test]
fn the_draft_caps_at_the_list_height_and_scrolls_its_text(cx: &mut TestAppContext) {
    let (_kagan, window, _data) = open(cx);
    dispatch(cx, Op::Window(WindowOp::SavedPrompts));
    cx.run_until_parked();
    click(cx, window, "saved-prompt-new");
    click(cx, window, "saved-prompt-body");
    let mut text = String::new();
    for line in 0..20 {
        let line = format!("line {line}");
        cx.simulate_input(window, &line);
        press_key(cx, window, "enter");
        text.push_str(&line);
        text.push('\n');
    }
    let card = cx
        .update_window(window, |_, window, _| {
            crate::ui_registry::bounds(window, "command-list")
        })
        .unwrap()
        .expect("the card has bounds");
    assert!(
        card.size.height.as_f32() <= 420.5,
        "the draft stops at the list's cap: {}",
        card.size.height
    );
    assert!(has_value(cx, window, &text), "every line is kept");
}

#[gpui_kit::test]
fn star_and_delete_act_on_the_selected_row_from_the_keyboard(cx: &mut TestAppContext) {
    let (kagan, window, _data) = open(cx);
    let notes = add(cx, "Notes", "remember this");
    dispatch(cx, Op::Window(WindowOp::SavedPrompts));
    cx.run_until_parked();
    cx.simulate_keystrokes(window, &star_key());
    cx.run_until_parked();
    assert_eq!(
        value_of(cx, window, &format!("saved-prompt-star-{}", notes.id.0)).as_deref(),
        Some("starred")
    );
    cx.simulate_keystrokes(window, &delete_key());
    cx.run_until_parked();
    approve_delete(cx);
    assert!(cx.update(|cx| commands_state(kagan.read(cx))).is_none());
    let OpResult::SavedPrompts(left) = dispatch(
        cx,
        Op::SavedPrompt(SavedPromptOp::Search {
            text: String::new(),
        }),
    ) else {
        panic!("search");
    };
    assert!(left.is_empty(), "the approved delete removed it");
}

#[gpui_kit::test]
fn new_then_escape_leaves_the_list_open_and_drops_the_draft(cx: &mut TestAppContext) {
    let (kagan, window, _data) = open(cx);
    dispatch(cx, Op::Window(WindowOp::SavedPrompts));
    cx.run_until_parked();
    cx.simulate_keystrokes(window, &new_key());
    assert!(shows(cx, window, "saved-prompt-title"));
    cx.simulate_keystrokes(window, "escape");
    cx.run_until_parked();
    assert!(!shows(cx, window, "saved-prompt-title"));
    assert!(cx.update(|cx| commands_state(kagan.read(cx))).is_some());
}

#[gpui_kit::test]
fn the_new_key_mid_draft_keeps_the_typed_title(cx: &mut TestAppContext) {
    let (_kagan, window, _data) = open(cx);
    dispatch(cx, Op::Window(WindowOp::SavedPrompts));
    cx.run_until_parked();
    cx.simulate_keystrokes(window, &new_key());
    click(cx, window, "saved-prompt-title");
    cx.simulate_input(window, "Kept");
    cx.simulate_keystrokes(window, &new_key());
    cx.run_until_parked();
    assert!(has_value(cx, window, "Kept"));
}

#[gpui_kit::test]
fn the_save_key_adds_the_draft_from_its_body(cx: &mut TestAppContext) {
    let (kagan, window, _data) = open(cx);
    dispatch(cx, Op::Window(WindowOp::SavedPrompts));
    cx.run_until_parked();
    cx.simulate_keystrokes(window, &new_key());
    click(cx, window, "saved-prompt-title");
    cx.simulate_input(window, "Keys");
    click(cx, window, "saved-prompt-body");
    cx.simulate_input(window, "typed by key");
    cx.simulate_keystrokes(window, &save_key());
    cx.run_until_parked();
    assert!(!shows(cx, window, "saved-prompt-title"));
    assert!(has_value(cx, window, "typed by key"));
    assert!(cx.update(|cx| commands_state(kagan.read(cx))).is_some());
}

#[cfg(unix)]
#[gpui_kit::test]
fn enter_sends_the_selected_prompt_into_the_shown_thread(cx: &mut TestAppContext) {
    let (kagan, window, _data) = open(cx);
    let id = run_shell(cx);
    click(cx, window, &format!("thread-{}", id.0));
    add(cx, "Mark", "printf saved-mark");
    dispatch(cx, Op::Window(WindowOp::SavedPrompts));
    cx.run_until_parked();
    cx.simulate_keystrokes(window, "enter");
    wait_until(cx, |cx| screen(cx, &id).contains("saved-mark"));
    assert!(cx.update(|cx| commands_state(kagan.read(cx))).is_none());
}

#[cfg(unix)]
#[gpui_kit::test]
fn enter_says_no_thread_is_shown_while_settings_covers_the_thread(cx: &mut TestAppContext) {
    let (kagan, window, _data) = open(cx);
    let id = run_shell(cx);
    click(cx, window, &format!("thread-{}", id.0));
    add(cx, "Away", "not here");
    dispatch(cx, Op::Settings(SettingsOp::Open));
    dispatch(cx, Op::Window(WindowOp::SavedPrompts));
    cx.run_until_parked();
    cx.simulate_keystrokes(window, "enter");
    cx.run_until_parked();
    assert!(has_value(cx, window, "No thread is shown."));
    assert!(cx.update(|cx| commands_state(kagan.read(cx))).is_some());
}

#[cfg(unix)]
fn screen(cx: &mut TestAppContext, id: &kg_domain::ThreadId) -> String {
    match dispatch(
        cx,
        Op::Thread(ThreadOp::Screen {
            id: id.clone(),
            terminal: None,
            scrollback: true,
            lines: None,
        }),
    ) {
        OpResult::Screen(text) => text,
        other => panic!("{other:?}"),
    }
}

#[gpui_kit::test]
fn edit_opens_the_form_with_the_prompt_and_saves_the_change(cx: &mut TestAppContext) {
    let (_kagan, window, _data) = open(cx);
    let notes = add(cx, "Notes", "remember this");
    dispatch(cx, Op::Window(WindowOp::SavedPrompts));
    cx.run_until_parked();
    assert!(shows(cx, window, &row(&notes.id)), "the row is listed");
    open_menu(cx, window, &notes.id);
    let edit = format!("saved-prompt-edit-{}", notes.id.0);
    wait_until(cx, |cx| shows(cx, window, &edit));
    click(cx, window, &edit);
    assert_eq!(
        value_of(cx, window, "saved-prompt-title").as_deref(),
        Some("Notes"),
        "the form opens with the saved title"
    );
    assert!(has_value(cx, window, "remember this"));
    click(cx, window, "saved-prompt-title");
    for _ in 0.."Notes".len() {
        cx.simulate_keystrokes(window, "backspace");
    }
    cx.simulate_input(window, "Plans");
    click(cx, window, "saved-prompt-save");
    cx.run_until_parked();
    let OpResult::SavedPrompts(found) = dispatch(
        cx,
        Op::SavedPrompt(SavedPromptOp::Search {
            text: "Plans".into(),
        }),
    ) else {
        panic!("search");
    };
    assert_eq!(found.len(), 1, "the edit replaced the title");
    assert_eq!(found[0].id, notes.id);
    assert_eq!(
        found[0].body, "remember this",
        "the text is kept when not changed"
    );
    assert!(!shows(cx, window, "saved-prompt-title"), "the form closes");
}

// The question about a delete is shown in the Questions panel, which the open list covers. So a
// delete from the list closes the list, and the person sees the question.
#[gpui_kit::test]
fn a_delete_from_the_list_closes_it_so_the_question_shows(cx: &mut TestAppContext) {
    let (kagan, window, _data) = open(cx);
    let notes = add(cx, "Notes", "remember this");
    dispatch(cx, Op::Window(WindowOp::SavedPrompts));
    cx.run_until_parked();
    open_menu(cx, window, &notes.id);
    let delete = format!("saved-prompt-delete-{}", notes.id.0);
    wait_until(cx, |cx| shows(cx, window, &delete));
    click(cx, window, &delete);
    cx.run_until_parked();
    assert!(
        cx.update(|cx| commands_state(kagan.read(cx))).is_none(),
        "the list closes while the question waits"
    );
    approve_delete(cx);
    let OpResult::SavedPrompts(left) = dispatch(
        cx,
        Op::SavedPrompt(SavedPromptOp::Search {
            text: String::new(),
        }),
    ) else {
        panic!("search");
    };
    assert!(left.is_empty(), "the approved delete removed it");
}
