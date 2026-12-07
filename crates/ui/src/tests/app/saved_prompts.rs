use gpui_kit::{AnyWindowHandle, AppContext as _, Entity, TestAppContext};
use kg_core::Workspace;
use kg_domain::{Op, OpError, OpResult, SavedPrompt, SavedPromptId, SavedPromptOp, WindowOp};
#[cfg(unix)]
use kg_domain::{SettingsOp, ThreadOp};

use crate::kagan::Kagan;
use crate::kagan::commands::state as commands_state;
#[cfg(unix)]
use crate::tests::kagan::run_shell;
use crate::tests::kagan::{click, label, open, shows, value_of, wait_until};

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
        .update(|cx| commands_state(kagan.read(cx)))
        .expect("the command list is open");
    cx.update_window(window, |_, window, cx| {
        state.update(cx, |state, cx| state.set_query(text, window, cx));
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

fn has_value(cx: &mut TestAppContext, window: AnyWindowHandle, value: &str) -> bool {
    cx.update_window(window, |_, window, _| {
        crate::ui_registry::snapshots(window)
            .iter()
            .any(|element| element.visible && element.value.as_deref() == Some(value))
    })
    .unwrap()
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
