use gpui_kit::{AnyWindowHandle, AppContext as _, Task, TestAppContext, px, size};
use kg_core::Workspace;
use kg_domain::{
    AskField, InteractionOption, Op, OpError, OpResult, OptionRole, ThreadId, ThreadOp,
};

use crate::tests::app::picker::{open_programs, start_in_plain_folder};
use crate::tests::kagan::{
    chord, click, filled_with, focused_of, open, open_settings, press_key, repo_thread, run_shell,
    selected_of, show_panels, shows, value_of, wait_until, wait_until_reporting,
};

fn install_options() -> Vec<InteractionOption> {
    vec![
        InteractionOption {
            id: "approve".into(),
            label: "Install".into(),
            description: None,
            role: None,
        },
        InteractionOption {
            id: "decline".into(),
            label: "Cancel".into(),
            description: None,
            role: Some(OptionRole::Safe),
        },
    ]
}

fn approvals(cx: &mut TestAppContext) -> usize {
    cx.update(|cx| Workspace::global(cx).read(cx).approvals().count())
}

fn first_approval(cx: &mut TestAppContext) -> kg_domain::PendingInteractionId {
    cx.update(|cx| {
        Workspace::global(cx)
            .read(cx)
            .approvals()
            .next()
            .expect("an approval")
            .id
            .clone()
    })
}

fn ask_install(cx: &mut TestAppContext) -> Task<Result<String, OpError>> {
    let asked = cx.update(|cx| {
        Workspace::ask_for_person(None, None, "Install hello?".into(), install_options(), cx)
    });
    wait_until(cx, |cx| approvals(cx) == 1);
    asked
}

fn decline(cx: &mut TestAppContext, asked: Task<Result<String, OpError>>) {
    let id = first_approval(cx);
    let answered = cx.update(|cx| Workspace::answer_standalone(id, "decline".into(), cx));
    cx.foreground_executor().block_test(answered).unwrap();
    assert_eq!(
        cx.foreground_executor().block_test(asked).unwrap(),
        "decline"
    );
    wait_until(cx, |cx| approvals(cx) == 0);
}

#[gpui_kit::test]
fn a_person_question_opens_the_panels_and_keeps_the_typing_focus(cx: &mut TestAppContext) {
    let (kagan, window, data) = open(cx);
    start_in_plain_folder(cx, window, data.path());
    open_programs(cx, window);
    cx.simulate_window_resize(window, size(px(528.), px(720.)));
    cx.run_until_parked();
    let picker = cx.update(|cx| kagan.read(cx).picker_entity());
    cx.update_window(window, |_, window, cx| {
        picker.update(cx, |picker, cx| picker.focus(window, cx));
    })
    .unwrap();
    cx.run_until_parked();
    assert_eq!(focused_of(cx, window, "program-search"), Some(true));
    assert!(!shows(cx, window, "needs-you-header"));
    let asked = ask_install(cx);
    assert!(shows(cx, window, "needs-you-header"));
    assert_eq!(focused_of(cx, window, "program-search"), Some(true));
    decline(cx, asked);
    assert!(!shows(cx, window, "needs-you-header"));
}

#[gpui_kit::test]
fn a_stopped_command_takes_its_thread_question_and_the_overlay_away(cx: &mut TestAppContext) {
    let (kagan, window, _data) = open(cx);
    let id = run_shell(cx);
    cx.simulate_window_resize(window, size(px(528.), px(720.)));
    cx.run_until_parked();
    let (present, gone) = async_channel::bounded::<()>(1);
    let deleting = cx.update(|cx| {
        Workspace::dispatch_for(
            Op::Thread(ThreadOp::Delete {
                id: id.clone(),
                approval_thread_id: Some(id.clone()),
            }),
            Some(kg_core::Requester::new(gone)),
            cx,
        )
    });
    wait_until(cx, |cx| shows(cx, window, "right-overlay-panel"));
    assert!(
        !cx.update(|cx| kagan.read(cx).question_titles(cx))
            .is_empty()
    );
    drop(present);
    cx.run_until_parked();
    assert!(
        cx.update(|cx| kagan.read(cx).question_titles(cx))
            .is_empty()
    );
    assert!(!shows(cx, window, "needs-you-header"));
    assert!(!shows(cx, window, "right-overlay-panel"));
    assert!(cx.foreground_executor().block_test(deleting).is_err());
}

#[gpui_kit::test]
fn closing_the_last_question_restores_focus_from_the_panels(cx: &mut TestAppContext) {
    let (kagan, window, data) = open(cx);
    start_in_plain_folder(cx, window, data.path());
    open_programs(cx, window);
    cx.simulate_window_resize(window, size(px(528.), px(720.)));
    cx.run_until_parked();
    let picker = cx.update(|cx| kagan.read(cx).picker_entity());
    cx.update_window(window, |_, window, cx| {
        picker.update(cx, |picker, cx| picker.focus(window, cx));
    })
    .unwrap();
    let asked = ask_install(cx);
    cx.simulate_keystrokes(window, &chord("ToggleRightSidebar"));
    cx.run_until_parked();
    cx.simulate_keystrokes(window, &chord("ToggleRightSidebar"));
    cx.run_until_parked();
    let id = first_approval(cx);
    assert_eq!(
        focused_of(cx, window, &format!("answer-{}-decline", id.0)),
        Some(true)
    );
    decline(cx, asked);
    wait_until(cx, |cx| !shows(cx, window, "right-overlay-panel"));
    assert_eq!(focused_of(cx, window, "program-search"), Some(true));
}

#[gpui_kit::test]
fn a_question_draws_the_drawer_and_keeps_the_typing_focus(cx: &mut TestAppContext) {
    let (kagan, window, data) = open(cx);
    start_in_plain_folder(cx, window, data.path());
    open_programs(cx, window);
    cx.simulate_window_resize(window, size(px(696.), px(720.)));
    cx.run_until_parked();
    let picker = cx.update(|cx| kagan.read(cx).picker_entity());
    cx.update_window(window, |_, window, cx| {
        picker.update(cx, |picker, cx| picker.focus(window, cx));
    })
    .unwrap();
    cx.simulate_keystrokes(window, &chord("ToggleSidebar"));
    wait_until(cx, |cx| !shows(cx, window, "sidebar"));
    let asked = ask_install(cx);
    wait_until(cx, |cx| shows(cx, window, "right-overlay-panel"));
    assert_eq!(focused_of(cx, window, "program-search"), Some(true));
    decline(cx, asked);
}

#[gpui_kit::test]
fn a_question_that_arrives_in_review_shows_when_the_review_closes(cx: &mut TestAppContext) {
    let (_kagan, window, data) = open(cx);
    let (_thread, _repo) = repo_thread(cx, window, data.path());
    cx.simulate_window_resize(window, size(px(480.), px(720.)));
    cx.run_until_parked();
    click(cx, window, "right-sidebar-toggle");
    wait_until(cx, |cx| shows(cx, window, "change-notes.txt"));
    click(cx, window, "changes-open-review");
    wait_until(cx, |cx| shows(cx, window, "review"));
    let asked = ask_install(cx);
    assert!(!shows(cx, window, "needs-you-header"));
    cx.simulate_keystrokes(window, "escape");
    cx.run_until_parked();
    wait_until(cx, |cx| shows(cx, window, "needs-you-header"));
    decline(cx, asked);
}

#[gpui_kit::test]
fn a_question_that_arrives_in_settings_shows_when_settings_closes(cx: &mut TestAppContext) {
    let (_kagan, window, _data) = open(cx);
    cx.simulate_window_resize(window, size(px(696.), px(720.)));
    cx.run_until_parked();
    open_settings(cx, window);
    let asked = ask_install(cx);
    assert!(!shows(cx, window, "needs-you-header"));
    cx.simulate_keystrokes(window, "escape");
    cx.run_until_parked();
    wait_until(cx, |cx| shows(cx, window, "needs-you-header"));
    decline(cx, asked);
}

#[gpui_kit::test]
fn an_install_card_focuses_cancel(cx: &mut TestAppContext) {
    let (_kagan, window, _data) = open(cx);
    let asked = ask_install(cx);
    let id = first_approval(cx);
    // The question drew the panels over the center; the toggle turns that into the column.
    click(cx, window, "right-sidebar-toggle");
    assert!(shows(cx, window, "right-sidebar"));
    cx.simulate_window_resize(window, size(px(800.), px(720.)));
    cx.run_until_parked();
    click(cx, window, "right-sidebar-toggle");
    assert_eq!(
        focused_of(cx, window, &format!("answer-{}-decline", id.0)),
        Some(true)
    );
    assert_ne!(
        focused_of(cx, window, &format!("answer-{}-approve", id.0)),
        Some(true)
    );
    decline(cx, asked);
}

#[gpui_kit::test]
fn an_ask_opens_its_card_in_the_questions_pane(cx: &mut TestAppContext) {
    let (_kagan, window, _data) = open(cx);
    let id = run_shell(cx);
    click(cx, window, &format!("thread-{}", id.0));
    let interaction = ask_fields(
        cx,
        &id,
        serde_json::json!([{
            "type": "boolean",
            "id": "notify",
            "label": "Notify",
            "default": true
        }]),
    );
    wait_until(cx, |cx| {
        shows(cx, window, &format!("ask-card-{interaction}"))
    });
    assert!(shows(cx, window, &format!("ask-question-{interaction}")));
    assert!(shows(cx, window, &format!("ask-option-{interaction}-yes")));
    assert!(shows(cx, window, &format!("ask-why-{interaction}")));
    click(cx, window, &format!("ask-option-{interaction}-yes"));
    click(cx, window, &format!("ask-submit-{interaction}"));
    wait_until(cx, |cx| {
        !shows(cx, window, &format!("ask-card-{interaction}"))
    });
    assert_eq!(
        answered_fields(cx, &id).get("notify"),
        Some(&serde_json::json!(true))
    );
}

#[gpui_kit::test]
fn answering_an_ask_card_restores_terminal_focus(cx: &mut TestAppContext) {
    let (_kagan, window, _data) = open(cx);
    let id = run_shell(cx);
    click(cx, window, &format!("thread-{}", id.0));
    let interaction = ask_fields(
        cx,
        &id,
        serde_json::json!([{
            "type": "number",
            "id": "retries",
            "label": "Retries",
            "default": 1
        }]),
    );
    wait_until(cx, |cx| {
        shows(cx, window, &format!("ask-card-{interaction}"))
    });
    click(cx, window, &format!("ask-option-{interaction}-yes"));
    cx.run_until_parked();
    click(cx, window, &format!("ask-submit-{interaction}"));
    wait_until(cx, |cx| {
        !shows(cx, window, &format!("ask-card-{interaction}"))
    });
    wait_until(cx, |cx| focused_of(cx, window, "terminal") == Some(true));
}

#[gpui_kit::test]
fn a_bad_number_in_the_ask_card_shows_on_the_card(cx: &mut TestAppContext) {
    let (_kagan, window, _data) = open(cx);
    let id = run_shell(cx);
    click(cx, window, &format!("thread-{}", id.0));
    let interaction = ask_fields(
        cx,
        &id,
        serde_json::json!([{
            "type": "number",
            "id": "retries",
            "label": "Retries",
            "default": 1
        }]),
    );
    wait_until(cx, |cx| {
        shows(cx, window, &format!("ask-card-{interaction}"))
    });
    let field = format!("ask-field-{interaction}-retries");
    click(cx, window, &field);
    cx.simulate_keystrokes(window, "backspace");
    cx.simulate_input(window, "nope");
    cx.run_until_parked();
    click(cx, window, &format!("ask-option-{interaction}-yes"));
    click(cx, window, &format!("ask-submit-{interaction}"));
    wait_until(cx, |cx| {
        shows(
            cx,
            window,
            &format!("ask-field-error-{interaction}-retries"),
        )
    });
    assert!(
        shows(cx, window, &format!("ask-card-{interaction}")),
        "the card stays for the error"
    );
}

#[gpui_kit::test]
fn a_select_in_the_ask_card_picks_none_from_its_menu(cx: &mut TestAppContext) {
    let (_kagan, window, _data) = open(cx);
    let id = run_shell(cx);
    click(cx, window, &format!("thread-{}", id.0));
    let interaction = ask_fields(
        cx,
        &id,
        serde_json::json!([{
            "type": "select",
            "id": "mode",
            "label": "Mode",
            "default": "fast",
            "choices": [{ "id": "fast", "label": "Fast" }]
        }]),
    );
    wait_until(cx, |cx| {
        shows(cx, window, &format!("ask-card-{interaction}"))
    });
    let select = format!("ask-select-{interaction}-mode");
    assert_eq!(value_of(cx, window, &select), Some("Fast".into()));
    click(cx, window, &select);
    wait_until(cx, |cx| {
        shows(cx, window, &format!("ask-none-{interaction}-mode"))
    });
    click(cx, window, &format!("ask-none-{interaction}-mode"));
    cx.run_until_parked();
    assert_eq!(value_of(cx, window, &select), Some("None".into()));
}

#[gpui_kit::test]
fn an_untouched_optional_select_answers_none(cx: &mut TestAppContext) {
    let (_kagan, window, _data) = open(cx);
    let id = run_shell(cx);
    click(cx, window, &format!("thread-{}", id.0));
    let interaction = ask_fields(
        cx,
        &id,
        serde_json::json!([{
            "type": "select",
            "id": "mode",
            "label": "Mode",
            "choices": [{ "id": "fast", "label": "Fast" }]
        }]),
    );
    wait_until(cx, |cx| {
        shows(cx, window, &format!("ask-card-{interaction}"))
    });
    let select = format!("ask-select-{interaction}-mode");
    assert_eq!(value_of(cx, window, &select), Some("None".into()));
    click(cx, window, &format!("ask-option-{interaction}-yes"));
    click(cx, window, &format!("ask-submit-{interaction}"));
    wait_until(cx, |cx| {
        !shows(cx, window, &format!("ask-card-{interaction}"))
    });
    assert_eq!(
        answered_fields(cx, &id).get("mode"),
        Some(&serde_json::Value::Null)
    );
}

#[gpui_kit::test]
fn a_declared_select_default_is_the_initial_choice(cx: &mut TestAppContext) {
    let (_kagan, window, _data) = open(cx);
    let id = run_shell(cx);
    click(cx, window, &format!("thread-{}", id.0));
    let interaction = ask_fields(
        cx,
        &id,
        serde_json::json!([{
            "type": "select",
            "id": "mode",
            "label": "Mode",
            "default": "fast",
            "choices": [{ "id": "fast", "label": "Fast" }]
        }]),
    );
    wait_until(cx, |cx| {
        shows(cx, window, &format!("ask-card-{interaction}"))
    });
    let select = format!("ask-select-{interaction}-mode");
    assert_eq!(value_of(cx, window, &select), Some("Fast".into()));
    click(cx, window, &format!("ask-option-{interaction}-yes"));
    click(cx, window, &format!("ask-submit-{interaction}"));
    wait_until(cx, |cx| {
        !shows(cx, window, &format!("ask-card-{interaction}"))
    });
    assert_eq!(
        answered_fields(cx, &id).get("mode"),
        Some(&serde_json::json!("fast"))
    );
}

/// The field values on the thread's first `answered` event.
fn answered_fields(
    cx: &mut TestAppContext,
    thread: &kg_domain::ThreadId,
) -> std::collections::BTreeMap<String, serde_json::Value> {
    let events = cx
        .foreground_executor()
        .block_test(cx.update(|cx| {
            Workspace::dispatch(
                Op::Thread(ThreadOp::Events {
                    id: thread.clone(),
                    after_seq: None,
                    before_seq: None,
                    limit: None,
                    order: None,
                    kind: None,
                    all: false,
                }),
                cx,
            )
        }))
        .unwrap();
    let OpResult::Events(events) = events else {
        panic!("events");
    };
    events
        .into_iter()
        .find_map(|event| match event.kind {
            kg_domain::EventKind::Answered { fields, .. } => Some(fields),
            _ => None,
        })
        .unwrap_or_else(|| panic!("no answered event"))
}

#[gpui_kit::test]
fn an_install_approval_does_not_open_an_ask_card(cx: &mut TestAppContext) {
    let (_kagan, window, _data) = open(cx);
    let _ = run_shell(cx);
    let asked = ask_install(cx);
    cx.run_until_parked();
    let id = first_approval(cx);
    assert!(!shows(cx, window, &format!("ask-card-{}", id.0)));
    decline(cx, asked);
}

fn yes_no() -> Vec<InteractionOption> {
    vec![
        InteractionOption {
            id: "yes".into(),
            label: "Yes".into(),
            description: None,
            role: None,
        },
        InteractionOption {
            id: "no".into(),
            label: "No".into(),
            description: None,
            role: None,
        },
    ]
}

/// Asks with fields written as JSON, so these tests state the wire shape from decision 144.
#[track_caller]
fn ask_fields(
    cx: &mut TestAppContext,
    thread: &kg_domain::ThreadId,
    fields: serde_json::Value,
) -> String {
    let fields: Vec<AskField> = serde_json::from_value(fields).expect("ask fields");
    let ask = cx.update(|cx| {
        Workspace::dispatch(
            Op::Thread(ThreadOp::Ask {
                id: thread.clone(),
                title: "Ship it?".into(),
                options: yes_no(),
                describe: Vec::new(),
                other: false,
                fields: Some(fields),
            }),
            cx,
        )
    });
    let id = wait_for_ask(cx, thread);
    ask.detach();
    id
}

/// An ask with options and an Other row, answering when the test submits it.
#[track_caller]
fn ask_card(
    cx: &mut TestAppContext,
    thread: &ThreadId,
    title: &str,
    options: Vec<InteractionOption>,
    other: bool,
) -> (Task<Result<OpResult, OpError>>, String) {
    let ask = cx.update(|cx| {
        Workspace::dispatch(
            Op::Thread(ThreadOp::Ask {
                id: thread.clone(),
                title: title.into(),
                options,
                describe: Vec::new(),
                other,
                fields: None,
            }),
            cx,
        )
    });
    let id = wait_for_ask(cx, thread);
    (ask, id)
}

#[track_caller]
fn wait_for_ask(cx: &mut TestAppContext, thread: &kg_domain::ThreadId) -> String {
    let mut opened = None;
    wait_until_reporting(
        cx,
        |cx| {
            let asked = cx
                .foreground_executor()
                .block_test(cx.update(|cx| {
                    Workspace::dispatch(
                        Op::Thread(ThreadOp::Interactions { id: thread.clone() }),
                        cx,
                    )
                }))
                .unwrap();
            if let OpResult::Interactions(open) = asked
                && let Some(first) = open.first()
            {
                opened = Some(first.id.0.clone());
            }
            opened.is_some()
        },
        |_| "the ask never opened".into(),
    );
    opened.expect("the ask opened")
}

/// Tabs to the card's header from the section key, as a person reaches it without a pointer.
fn focus_card(cx: &mut TestAppContext, window: AnyWindowHandle, interaction: &str) {
    press_key(cx, window, "f6");
    cx.run_until_parked();
    for _ in 0..30 {
        if focused_of(cx, window, &format!("ask-card-{interaction}")) == Some(true) {
            return;
        }
        press_key(cx, window, "tab");
        cx.run_until_parked();
    }
    panic!("Tab never reached the ask card");
}

/// The bounds `kg ui` reports for an element: x, y, width and height, in points.
fn bounds(cx: &mut TestAppContext, window: gpui_kit::AnyWindowHandle, name: &str) -> [f32; 4] {
    cx.update_window(window, |_, window, _| {
        let element =
            crate::ui_registry::find(window, &gpui_kit::ElementId::Name(name.to_owned().into()))
                .unwrap_or_else(|| panic!("{name} is not drawn"));
        let bounds = element.bounds;
        [
            f32::from(bounds.origin.x),
            f32::from(bounds.origin.y),
            f32::from(bounds.size.width),
            f32::from(bounds.size.height),
        ]
    })
    .unwrap()
}

fn thirty_two_choices() -> serde_json::Value {
    let choices: Vec<_> = (0..32)
        .map(|n| serde_json::json!({ "id": format!("c{n:02}"), "label": format!("Choice {n:02}") }))
        .collect();
    serde_json::json!([{ "type": "select", "id": "mode", "label": "Mode", "choices": choices }])
}

#[gpui_kit::test]
fn a_field_in_the_ask_card_keeps_its_own_text_across_threads(cx: &mut TestAppContext) {
    let (_kagan, window, _data) = open(cx);
    let first = run_shell(cx);
    let second = run_shell(cx);
    let number = serde_json::json!([{ "type": "number", "id": "retries", "label": "Retries" }]);
    click(cx, window, &format!("thread-{}", first.0));
    show_panels(cx, window);
    let first_ask = ask_fields(cx, &first, number.clone());
    wait_until(cx, |cx| shows(cx, window, &format!("ask-card-{first_ask}")));
    let first_field = format!("ask-field-{first_ask}-retries");
    click(cx, window, &first_field);
    cx.simulate_input(window, "7");
    cx.run_until_parked();
    assert!(
        value_of(cx, window, &first_field).is_some_and(|value| value.ends_with('7')),
        "{:?}",
        value_of(cx, window, &first_field)
    );
    let second_ask = ask_fields(cx, &second, number);
    click(cx, window, &format!("thread-{}", second.0));
    show_panels(cx, window);
    wait_until(cx, |cx| {
        shows(cx, window, &format!("ask-card-{second_ask}"))
    });
    let second_field = format!("ask-field-{second_ask}-retries");
    click(cx, window, &second_field);
    cx.simulate_input(window, "7");
    cx.run_until_parked();
    assert!(
        value_of(cx, window, &second_field).is_some_and(|value| value.ends_with('7')),
        "{:?}",
        value_of(cx, window, &second_field)
    );
}

#[gpui_kit::test]
fn an_ask_form_arriving_in_the_questions_pane_shows_its_card(cx: &mut TestAppContext) {
    let (_kagan, window, _data) = open(cx);
    cx.simulate_window_resize(window, size(px(1280.), px(800.)));
    cx.run_until_parked();
    let id = run_shell(cx);
    click(cx, window, &format!("thread-{}", id.0));
    show_panels(cx, window);
    let asked = ask_install(cx);
    cx.run_until_parked();
    let interaction = ask_fields(
        cx,
        &id,
        serde_json::json!([{ "type": "boolean", "id": "notify", "label": "Notify" }]),
    );
    wait_until(cx, |cx| {
        shows(cx, window, &format!("ask-card-{interaction}"))
    });
    assert!(!shows(cx, window, "chat-prompt"));
    decline(cx, asked);
}

#[gpui_kit::test]
fn a_long_menu_reaches_its_last_choice_by_pointer(cx: &mut TestAppContext) {
    let (_kagan, window, _data) = open(cx);
    let id = run_shell(cx);
    click(cx, window, &format!("thread-{}", id.0));
    let interaction = ask_fields(cx, &id, thirty_two_choices());
    wait_until(cx, |cx| {
        shows(cx, window, &format!("ask-card-{interaction}"))
    });
    let select = format!("ask-select-{interaction}-mode");
    click(cx, window, &select);
    wait_until(cx, |cx| {
        shows(cx, window, &format!("ask-choice-{interaction}-mode-c00"))
    });
    let first = gpui_kit::ElementId::Name(format!("ask-choice-{interaction}-mode-c00").into());
    cx.update_window(window, |_, window, cx| {
        let wheel = gpui_kit::ScrollDelta::Pixels(gpui_kit::point(px(0.), px(-2000.)));
        crate::ui_dispatch::scroll_within(window, &first, None, wheel, cx).unwrap();
    })
    .unwrap();
    click(cx, window, &format!("ask-choice-{interaction}-mode-c31"));
    cx.run_until_parked();
    assert_eq!(value_of(cx, window, &select), Some("Choice 31".into()));
}

#[gpui_kit::test]
fn a_long_menu_reaches_its_last_choice_by_keyboard(cx: &mut TestAppContext) {
    let (_kagan, window, _data) = open(cx);
    let id = run_shell(cx);
    click(cx, window, &format!("thread-{}", id.0));
    let interaction = ask_fields(cx, &id, thirty_two_choices());
    wait_until(cx, |cx| {
        shows(cx, window, &format!("ask-card-{interaction}"))
    });
    let select = format!("ask-select-{interaction}-mode");
    click(cx, window, &select);
    wait_until(cx, |cx| {
        shows(cx, window, &format!("ask-choice-{interaction}-mode-c00"))
    });
    for _ in 0..33 {
        press_key(cx, window, "down");
    }
    wait_until(cx, |cx| {
        shows(cx, window, &format!("ask-choice-{interaction}-mode-c31"))
    });
    press_key(cx, window, "enter");
    cx.run_until_parked();
    assert_eq!(value_of(cx, window, &select), Some("Choice 31".into()));
}

#[gpui_kit::test]
fn a_128_character_choice_stays_inside_the_ask_card(cx: &mut TestAppContext) {
    let (_kagan, window, _data) = open(cx);
    let id = run_shell(cx);
    click(cx, window, &format!("thread-{}", id.0));
    let unbroken = "a".repeat(128);
    let spaced = format!("{}ab", "ab ".repeat(42));
    assert_eq!(spaced.chars().count(), 128);
    let interaction = ask_fields(
        cx,
        &id,
        serde_json::json!([{
            "type": "select",
            "id": "mode",
            "label": "Mode",
            "choices": [
                { "id": "unbroken", "label": unbroken },
                { "id": "spaced", "label": spaced },
                { "id": "short", "label": "Short" }
            ]
        }]),
    );
    wait_until(cx, |cx| {
        shows(cx, window, &format!("ask-card-{interaction}"))
    });
    let card = bounds(cx, window, &format!("ask-card-{interaction}"));
    let select = bounds(cx, window, &format!("ask-select-{interaction}-mode"));
    assert!(
        select[2] <= card[2],
        "the select is {} wide, the card {} wide",
        select[2],
        card[2]
    );
    click(cx, window, &format!("ask-select-{interaction}-mode"));
    wait_until(cx, |cx| {
        shows(
            cx,
            window,
            &format!("ask-choice-{interaction}-mode-unbroken"),
        )
    });
    let item = bounds(
        cx,
        window,
        &format!("ask-choice-{interaction}-mode-unbroken"),
    );
    assert!(
        item[2] <= 360.,
        "the 128-character choice is wider than its menu: {item:?}"
    );
    let short = bounds(cx, window, &format!("ask-choice-{interaction}-mode-short"));
    for (name, wrapped) in [
        ("unbroken", item),
        (
            "spaced",
            bounds(cx, window, &format!("ask-choice-{interaction}-mode-spaced")),
        ),
    ] {
        assert!(
            wrapped[3] > short[3],
            "the {name} label is one line tall, {wrapped:?}, so it is cut off; the short one is {short:?}"
        );
    }
}

#[gpui_kit::test]
fn an_answer_over_the_length_cap_shows_beside_its_field(cx: &mut TestAppContext) {
    let (kagan, window, _data) = open(cx);
    let id = run_shell(cx);
    click(cx, window, &format!("thread-{}", id.0));
    let interaction = ask_fields(
        cx,
        &id,
        serde_json::json!([{ "type": "string", "id": "note", "label": "Note" }]),
    );
    wait_until(cx, |cx| {
        shows(cx, window, &format!("ask-card-{interaction}"))
    });
    let field = format!("ask-field-{interaction}-note");
    click(cx, window, &field);
    cx.simulate_input(window, &"x".repeat(4097));
    cx.run_until_parked();
    click(cx, window, &format!("ask-option-{interaction}-yes"));
    cx.run_until_parked();
    click(cx, window, &format!("ask-submit-{interaction}"));
    wait_until(cx, |cx| {
        shows(cx, window, &format!("ask-field-error-{interaction}-note"))
    });
    assert!(
        shows(cx, window, &format!("ask-card-{interaction}")),
        "the card stays open for the fix"
    );
    assert!(
        !shows(cx, window, "note"),
        "the error does not go behind the card"
    );
    click(cx, window, &field);
    cx.simulate_keystrokes(window, "backspace");
    cx.run_until_parked();
    click(cx, window, &format!("ask-submit-{interaction}"));
    wait_until(cx, |cx| {
        !shows(cx, window, &format!("ask-card-{interaction}"))
    });
    wait_until(cx, |cx| {
        cx.update(|cx| kagan.read(cx).question_titles(cx))
            .is_empty()
    });
}

#[gpui_kit::test]
fn a_required_select_has_no_none_item(cx: &mut TestAppContext) {
    let (_kagan, window, _data) = open(cx);
    let id = run_shell(cx);
    click(cx, window, &format!("thread-{}", id.0));
    let interaction = ask_fields(
        cx,
        &id,
        serde_json::json!([{
            "type": "select",
            "id": "mode",
            "label": "Mode",
            "required": true,
            "choices": [{ "id": "fast", "label": "Fast" }]
        }]),
    );
    wait_until(cx, |cx| {
        shows(cx, window, &format!("ask-card-{interaction}"))
    });
    let select = format!("ask-select-{interaction}-mode");
    assert_eq!(value_of(cx, window, &select), Some("Fast".into()));
    click(cx, window, &select);
    wait_until(cx, |cx| {
        shows(cx, window, &format!("ask-choice-{interaction}-mode-fast"))
    });
    assert!(!shows(cx, window, &format!("ask-none-{interaction}-mode")));
}

#[gpui_kit::test]
fn the_ask_card_is_reachable_by_tab_and_has_no_collapse_header(cx: &mut TestAppContext) {
    let (_kagan, window, _data) = open(cx);
    let id = run_shell(cx);
    click(cx, window, &format!("thread-{}", id.0));
    let interaction = ask_fields(
        cx,
        &id,
        serde_json::json!([{ "type": "number", "id": "retries", "label": "Retries" }]),
    );
    wait_until(cx, |cx| {
        shows(cx, window, &format!("ask-card-{interaction}"))
    });
    focus_card(cx, window, &interaction);
    assert_eq!(
        focused_of(cx, window, &format!("ask-card-{interaction}")),
        Some(true),
        "Tab never reached the card"
    );
    assert!(
        !shows(cx, window, &format!("ask-header-row-{interaction}")),
        "one question in the drawer has nothing to fold"
    );
}

// The picked answer is the quiet choice: the row fills with `raised` on the drawer's sky, with
// no card under it and no hairline of its own, and choosing never moves a row.
#[gpui_kit::test]
fn the_picked_answer_is_a_quiet_choice(cx: &mut TestAppContext) {
    let (_kagan, window, _data) = open(cx);
    let id = run_shell(cx);
    click(cx, window, &format!("thread-{}", id.0));
    let (ask, interaction) = ask_card(cx, &id, "Ship it?", yes_no(), false);
    ask.detach();
    wait_until(cx, |cx| {
        shows(cx, window, &format!("ask-card-{interaction}"))
    });
    focus_card(cx, window, &interaction);
    let no = format!("ask-option-{interaction}-no");
    let no_before = bounds(cx, window, &no)[3];
    let submit = format!("ask-submit-{interaction}");
    let submit_before = bounds(cx, window, &submit)[2];
    press_key(cx, window, "1");
    let yes = format!("ask-option-{interaction}-yes");
    wait_until(cx, |cx| selected_of(cx, window, &yes) == Some(true));
    let (card_fill, raised) = cx.update(|cx| {
        use gpui_kit::component::ActiveTheme as _;
        (cx.theme().muted, cx.theme().secondary)
    });
    let card = format!("ask-card-{interaction}");
    assert!(
        !filled_with(cx, window, &card, card_fill),
        "the drawer draws no card under the question"
    );
    assert!(
        filled_with(cx, window, &yes, raised),
        "only the picked row fills with the raised token"
    );
    assert!(
        !filled_with(cx, window, &no, raised),
        "a row nobody picked takes no raised fill"
    );
    assert_eq!(
        bounds(cx, window, &yes)[3],
        bounds(cx, window, &no)[3],
        "the picked row keeps its height, so no row below it moves"
    );
    assert_eq!(
        bounds(cx, window, &no)[3],
        no_before,
        "choosing the row above never moved this one"
    );
    let row_height = cx.update(|cx| crate::theme::row_height(cx));
    assert!(
        (bounds(cx, window, &yes)[3] - row_height).abs() < 1.,
        "an option is one 28-point row: {}",
        bounds(cx, window, &yes)[3]
    );
    let key = bounds(cx, window, &format!("ask-key-{interaction}-1"));
    let answer = bounds(cx, window, &submit);
    assert_eq!(
        key[0] + key[2],
        answer[0] + answer[2],
        "the key cap ends on the Answer's right edge"
    );
    assert_eq!(
        bounds(cx, window, &submit)[2],
        submit_before,
        "Answer keeps one box whether it can answer or not"
    );
}

#[gpui_kit::test]
fn escape_cancels_the_drawer_question_and_a_second_escape_keeps_it_closed(cx: &mut TestAppContext) {
    let (_kagan, window, _data) = open(cx);
    let id = run_shell(cx);
    click(cx, window, &format!("thread-{}", id.0));
    let (ask, interaction) = ask_card(cx, &id, "Ship it?", yes_no(), false);
    ask.detach();
    wait_until(cx, |cx| {
        shows(cx, window, &format!("ask-card-{interaction}"))
    });
    let question = format!("ask-question-{interaction}");
    focus_card(cx, window, &interaction);
    press_key(cx, window, "escape");
    wait_until(cx, |cx| !shows(cx, window, &question));
    press_key(cx, window, "escape");
    cx.run_until_parked();
    assert!(
        !shows(cx, window, &question),
        "a second Escape reopened the card"
    );
}

#[gpui_kit::test]
fn enter_answers_the_drawer_question(cx: &mut TestAppContext) {
    let (_kagan, window, _data) = open(cx);
    let id = run_shell(cx);
    click(cx, window, &format!("thread-{}", id.0));
    let (ask, interaction) = ask_card(cx, &id, "Ship it?", yes_no(), false);
    wait_until(cx, |cx| {
        shows(cx, window, &format!("ask-card-{interaction}"))
    });
    focus_card(cx, window, &interaction);
    press_key(cx, window, "1");
    wait_until(cx, |cx| {
        selected_of(cx, window, &format!("ask-option-{interaction}-yes")) == Some(true)
    });
    press_key(cx, window, "enter");
    let OpResult::Answered { option, .. } = cx.foreground_executor().block_test(ask).unwrap()
    else {
        panic!("the ask did not answer");
    };
    assert_eq!(option, "yes");
}

#[gpui_kit::test]
fn the_drawer_caption_names_the_thread(cx: &mut TestAppContext) {
    let (_kagan, window, _data) = open(cx);
    let id = run_shell(cx);
    click(cx, window, &format!("thread-{}", id.0));
    let (_ask, interaction) = ask_card(cx, &id, "Ship it?", yes_no(), false);
    wait_until(cx, |cx| {
        shows(cx, window, &format!("ask-card-{interaction}"))
    });
    let title = cx.update(|cx| {
        Workspace::global(cx)
            .read(cx)
            .thread(&id)
            .map_or_default(|thread| thread.read(cx).record().title.clone())
    });
    let meta = value_of(cx, window, &format!("ask-meta-{interaction}")).unwrap_or_default();
    assert!(
        meta.starts_with(&title),
        "the caption {meta:?} does not start with the thread {title:?}"
    );
    assert!(
        !meta.starts_with("Question"),
        "the Questions tab already says Question"
    );
}

#[gpui_kit::test]
fn an_option_description_is_drawn_and_a_digit_picks_its_row(cx: &mut TestAppContext) {
    let (_kagan, window, _data) = open(cx);
    let id = run_shell(cx);
    click(cx, window, &format!("thread-{}", id.0));
    let options = vec![
        InteractionOption {
            id: "work".into(),
            label: "Work on a ticket".into(),
            description: Some("Pick up the ticket.".into()),
            role: None,
        },
        InteractionOption {
            id: "test".into(),
            label: "Just testing".into(),
            description: Some("Look around.".into()),
            role: None,
        },
    ];
    let (ask, interaction) = ask_card(cx, &id, "What next?", options, false);
    ask.detach();
    wait_until(cx, |cx| {
        shows(cx, window, &format!("ask-card-{interaction}"))
    });
    for option in ["work", "test"] {
        assert!(
            shows(
                cx,
                window,
                &format!("ask-option-detail-{interaction}-{option}")
            ),
            "the {option} option lost its description"
        );
    }
    focus_card(cx, window, &interaction);
    press_key(cx, window, "2");
    cx.run_until_parked();
    let picked = cx
        .update_window(window, |_, window, _| {
            crate::ui_registry::find(
                window,
                &gpui_kit::ElementId::Name(format!("ask-option-{interaction}-test").into()),
            )
            .and_then(|element| element.selected)
        })
        .unwrap();
    assert_eq!(picked, Some(true), "the number key did not pick its row");
}

#[gpui_kit::test]
fn a_long_answer_grows_its_row_and_never_covers_the_question(cx: &mut TestAppContext) {
    let (_kagan, window, _data) = open(cx);
    let id = run_shell(cx);
    click(cx, window, &format!("thread-{}", id.0));
    let options = vec![
        InteractionOption {
            id: "reuse".into(),
            label: "Reuse the rotation already in flight and keep the old token until it expires"
                .into(),
            description: Some(
                "The token in flight keeps working, and the new one waits until the server \
                 retires the old one, which can take a whole rotation window."
                    .into(),
            ),
            role: None,
        },
        InteractionOption {
            id: "issue".into(),
            label: "Issue a new token now and let the one in flight retire on its own schedule"
                .into(),
            description: Some(
                "The client starts with the new token at once, and the server closes the old \
                 one when its window ends, so a call in flight may fail once."
                    .into(),
            ),
            role: None,
        },
    ];
    let (ask, interaction) = ask_card(
        cx,
        &id,
        "Refresh a token that is already rotating?",
        options,
        false,
    );
    ask.detach();
    wait_until(cx, |cx| {
        shows(cx, window, &format!("ask-card-{interaction}"))
    });
    let question = bounds(cx, window, &format!("ask-question-{interaction}"));
    let first = bounds(cx, window, &format!("ask-option-{interaction}-reuse"));
    let second = bounds(cx, window, &format!("ask-option-{interaction}-issue"));
    assert!(
        first[1] >= question[1] + question[3],
        "the first answer is drawn over the question: {first:?} against {question:?}"
    );
    assert!(
        second[1] >= first[1] + first[3],
        "the second answer is drawn over the first: {second:?} against {first:?}"
    );
    for (name, row) in [("reuse", first), ("issue", second)] {
        let detail = bounds(
            cx,
            window,
            &format!("ask-option-detail-{interaction}-{name}"),
        );
        assert!(
            detail[0] >= row[0]
                && detail[1] >= row[1]
                && detail[0] + detail[2] <= row[0] + row[2] + 0.5
                && detail[1] + detail[3] <= row[1] + row[3] + 0.5,
            "the {name} description {detail:?} leaves its row {row:?}"
        );
    }
}

#[gpui_kit::test]
fn an_other_answer_returns_the_text_that_was_typed(cx: &mut TestAppContext) {
    let (_kagan, window, _data) = open(cx);
    let id = run_shell(cx);
    click(cx, window, &format!("thread-{}", id.0));
    let (ask, interaction) = ask_card(cx, &id, "What next?", yes_no(), true);
    wait_until(cx, |cx| {
        shows(cx, window, &format!("ask-card-{interaction}"))
    });
    click(cx, window, &format!("ask-option-{interaction}-other"));
    wait_until(cx, |cx| {
        shows(cx, window, &format!("ask-other-field-{interaction}"))
    });
    click(cx, window, &format!("ask-other-{interaction}"));
    cx.simulate_input(window, "Something else entirely");
    cx.run_until_parked();
    click(cx, window, &format!("ask-submit-{interaction}"));
    let OpResult::Answered { option, text } = cx.foreground_executor().block_test(ask).unwrap()
    else {
        panic!("the ask did not answer");
    };
    assert_eq!(
        (option.as_str(), text.as_str()),
        ("other", "Something else entirely")
    );
}

#[gpui_kit::test]
fn a_long_question_wraps_rather_than_being_cut(cx: &mut TestAppContext) {
    let (_kagan, window, _data) = open(cx);
    let id = run_shell(cx);
    click(cx, window, &format!("thread-{}", id.0));
    let (first, short) = ask_card(cx, &id, "What next?", yes_no(), false);
    wait_until(cx, |cx| shows(cx, window, &format!("ask-card-{short}")));
    let one_line = bounds(cx, window, &format!("ask-question-{short}"))[3];
    click(cx, window, &format!("ask-option-{short}-yes"));
    click(cx, window, &format!("ask-submit-{short}"));
    cx.foreground_executor().block_test(first).unwrap();
    wait_until(cx, |cx| !shows(cx, window, &format!("ask-card-{short}")));

    let long = "How would you like to proceed with the question card change in this thread, \
                given that the card has to read well in a narrow panel and keep its keyboard?";
    let (second, interaction) = ask_card(cx, &id, long, yes_no(), false);
    second.detach();
    wait_until(cx, |cx| {
        shows(cx, window, &format!("ask-card-{interaction}"))
    });
    let question = bounds(cx, window, &format!("ask-question-{interaction}"));
    let card = bounds(cx, window, &format!("ask-card-{interaction}"));
    assert!(
        question[2] <= card[2],
        "the question is {} wide, the card {} wide",
        question[2],
        card[2]
    );
    assert!(
        question[3] > one_line * 2.,
        "the long question is {} high against one line's {one_line}, so it is cut",
        question[3]
    );
}

#[gpui_kit::test]
fn an_ask_does_not_cover_a_file_review_of_its_thread(cx: &mut TestAppContext) {
    let (kagan, window, data) = open(cx);
    let (thread, _repo) = repo_thread(cx, window, data.path());
    wait_until(cx, |cx| shows(cx, window, "change-notes.txt"));
    click(cx, window, "change-notes.txt");
    wait_until(cx, |cx| shows(cx, window, "review"));
    assert!(
        !shows(cx, window, "terminal"),
        "the review covers the terminal"
    );
    ask_fields(
        cx,
        &thread,
        serde_json::json!([{ "type": "boolean", "id": "notify", "label": "Notify" }]),
    );
    cx.run_until_parked();
    assert!(
        !cx.update(|cx| kagan.read(cx).question_titles(cx))
            .is_empty(),
        "the ask still waits"
    );
    assert_eq!(
        cx.update(|cx| kagan.read(cx).question_titles(cx)),
        ["Ship it?"]
    );
}

#[gpui_kit::test]
fn the_pane_lists_every_open_ask_across_threads(cx: &mut TestAppContext) {
    let (_kagan, window, _data) = open(cx);
    let first = run_shell(cx);
    let second = run_shell(cx);
    let notify = serde_json::json!([{ "type": "boolean", "id": "notify", "label": "Notify" }]);
    click(cx, window, &format!("thread-{}", first.0));
    let first_ask = ask_fields(cx, &first, notify.clone());
    wait_until(cx, |cx| shows(cx, window, &format!("ask-card-{first_ask}")));
    let second_ask = ask_fields(cx, &second, notify);
    wait_until(cx, |cx| {
        shows(cx, window, &format!("ask-card-{second_ask}"))
    });
    assert!(
        shows(cx, window, &format!("ask-card-{first_ask}")),
        "the first thread's ask left the pane when another arrived"
    );
}
