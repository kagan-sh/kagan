use super::chord;
use gpui::TestAppContext;
use kg_core::Workspace;
use kg_domain::{ApprovalDetail, InteractionOption, OpError, OpResult, UI_PERSON_ONLY, UiOp};

use crate::kagan::actions::AddProject;

use super::{
    approval_answer, approvals_waiting, ask_delete_plugin, click, decline_install, focused_of,
    hint_of, next_approval, open, run_shell, show_panels, shows, thread_record, ui, value_of,
    wait_until, yes_no_options,
};

fn ask_install_detail(
    cx: &mut TestAppContext,
    detail: ApprovalDetail,
    options: Vec<InteractionOption>,
) -> kg_core::RuntimeTask<Result<String, OpError>> {
    cx.update(|cx| {
        Workspace::ask_for_person_detail(
            None,
            None,
            "Install demo 0.1.0?".into(),
            Some(detail),
            options,
            cx,
        )
    })
}

#[gpui::test]
fn add_project_opens_the_picker_and_lists_the_folder(cx: &mut TestAppContext) {
    let (_kagan, window, data) = open(cx);
    let folder = data.path().join("Fresh folder");
    std::fs::create_dir(&folder).unwrap();

    cx.dispatch_action(window, AddProject);
    assert!(cx.did_prompt_for_paths());
    cx.simulate_path_prompt_response(move |options| {
        assert!(options.directories && !options.files);
        Some(vec![folder])
    });
    cx.run_until_parked();
    let listed = cx.update(|cx| {
        Workspace::global(cx)
            .read(cx)
            .sidebar(cx)
            .projects
            .iter()
            .any(|project| project.name == "Fresh folder")
    });
    assert!(listed);
}

#[gpui::test]
fn synthetic_input_cannot_answer_an_approval(cx: &mut TestAppContext) {
    let (_kagan, window, _data) = open(cx);
    let asked = ask_delete_plugin(cx);
    cx.run_until_parked();
    let approval = next_approval(cx).0;
    let name = format!("answer-{approval}-yes");
    {
        let _armed = crate::synthetic::arm();
        click(cx, window, &name);
        assert!(crate::synthetic::take_person_blocked());
    }
    // A click made while a `kg ui` dispatch runs is synthetic too.
    crate::synthetic::with_active(|| click(cx, window, &name));
    assert!(crate::synthetic::take_person_blocked());
    let still_waiting = cx.update(|cx| Workspace::global(cx).read(cx).approvals().count());
    assert_eq!(still_waiting, 1);
    click(cx, window, &name);
    assert_eq!(cx.foreground_executor().block_test(asked).unwrap(), "yes");
}

#[gpui::test]
fn unrelated_input_succeeds_once_while_an_approval_waits(cx: &mut TestAppContext) {
    let (_kagan, window, _data) = open(cx);
    let id = run_shell(cx);
    click(cx, window, &format!("thread-{}", id.0));
    show_panels(cx, window);
    cx.run_until_parked();
    let _asked = ask_delete_plugin(cx);
    cx.run_until_parked();
    let name = approval_answer(cx);

    // Pinning flips the thread. A retry after a false failure would unpin it, so one success must
    // mean exactly one change.
    assert_eq!(
        ui(
            cx,
            UiOp::Click {
                element_id: format!("thread-{}", id.0),
                within: None,
                window: 0
            }
        ),
        Ok(OpResult::Done)
    );
    assert_eq!(
        ui(
            cx,
            UiOp::Key {
                keystroke: chord("TogglePinned"),
                window: 0
            }
        ),
        Ok(OpResult::Done)
    );
    wait_until(cx, |cx| thread_record(cx, &id).pinned);
    cx.run_until_parked();
    assert!(thread_record(cx, &id).pinned);
    assert_eq!(
        ui(
            cx,
            UiOp::Key {
                keystroke: chord("ToggleSidebar"),
                window: 0
            }
        ),
        Ok(OpResult::Done)
    );
    assert_eq!(approvals_waiting(cx), 1);
    click(cx, window, &name);
}

#[gpui::test]
fn an_answer_attempt_fails_and_leaves_the_approval_waiting(cx: &mut TestAppContext) {
    let (_kagan, window, _data) = open(cx);
    let asked = ask_delete_plugin(cx);
    cx.run_until_parked();
    let name = approval_answer(cx);

    let clicked = ui(
        cx,
        UiOp::Click {
            element_id: name.clone(),
            within: None,
            window: 0,
        },
    );
    assert!(matches!(clicked, Err(OpError::Invalid(ref message)) if message == UI_PERSON_ONLY));
    assert_eq!(approvals_waiting(cx), 1);

    // Tab until the answer button reports focus, then press Enter. Enter must be refused.
    let mut refused_by_keyboard = false;
    for _ in 0..40 {
        cx.simulate_keystrokes(window, "tab");
        cx.run_until_parked();
        if focused_of(cx, window, &name) != Some(true) {
            continue;
        }
        let keyed = ui(
            cx,
            UiOp::Key {
                keystroke: "enter".into(),
                window: 0,
            },
        );
        refused_by_keyboard =
            matches!(keyed, Err(OpError::Invalid(ref message)) if message == UI_PERSON_ONLY);
        break;
    }
    assert!(
        refused_by_keyboard,
        "Enter never reached the approval button"
    );
    assert_eq!(approvals_waiting(cx), 1);

    click(cx, window, &name);
    assert_eq!(cx.foreground_executor().block_test(asked).unwrap(), "yes");
}

// The card's four parts: its title, where it comes from with the folder cut from its start and
// whole in the tooltip, what it may do, and the caution.
#[gpui::test]
fn an_approval_card_shows_its_parts_and_cancels(cx: &mut TestAppContext) {
    let (_kagan, window, _data) = open(cx);
    let options = vec![
        decline_install(),
        InteractionOption {
            id: "approve".into(),
            label: "Install".into(),
            description: None,
            role: None,
        },
    ];
    let detail = ApprovalDetail {
        source: Some("From a folder on this computer.".into()),
        path: Some("/private/tmp/kagan-demo/demo".into()),
        powers: vec!["writes to your clipboard".into()],
        caution: Some("No index you added lives at github.com/acme.".into()),
        command: None,
    };
    let asked = ask_install_detail(cx, detail, options);
    cx.run_until_parked();
    let id = next_approval(cx).0;
    assert_eq!(
        value_of(cx, window, &format!("question-title-{id}")).as_deref(),
        Some("Install demo 0.1.0?")
    );
    assert_eq!(
        value_of(cx, window, &format!("approval-source-{id}")).as_deref(),
        Some("From a folder on this computer.")
    );
    let sep = std::path::MAIN_SEPARATOR;
    assert_eq!(
        value_of(cx, window, &format!("approval-path-{id}")),
        Some(format!("…{sep}tmp{sep}kagan-demo{sep}demo"))
    );
    assert_eq!(
        hint_of(cx, window, &format!("approval-path-{id}")).as_deref(),
        Some("/private/tmp/kagan-demo/demo")
    );
    assert_eq!(
        value_of(cx, window, &format!("approval-power-0-{id}")).as_deref(),
        Some("writes to your clipboard")
    );
    assert_eq!(
        value_of(cx, window, &format!("approval-caution-{id}")).as_deref(),
        Some("No index you added lives at github.com/acme.")
    );
    click(cx, window, &format!("answer-{id}-decline"));
    assert_eq!(
        cx.foreground_executor().block_test(asked).unwrap(),
        "decline"
    );
}

// A card lists five powers as one line each, then counts the rest; the whole set stays in the tip.
#[gpui::test]
fn an_approval_lists_five_powers_then_counts_the_rest(cx: &mut TestAppContext) {
    let (_kagan, window, _data) = open(cx);
    let options = vec![decline_install()];
    let powers: Vec<String> = (0..7).map(|n| format!("does the thing {n}")).collect();
    let detail = ApprovalDetail {
        source: None,
        path: None,
        powers: powers.clone(),
        caution: None,
        command: None,
    };
    let _asked = ask_install_detail(cx, detail, options);
    cx.run_until_parked();
    let id = next_approval(cx).0;
    for (n, power) in powers.iter().take(5).enumerate() {
        assert_eq!(
            value_of(cx, window, &format!("approval-power-{n}-{id}")).as_deref(),
            Some(power.as_str())
        );
    }
    assert!(!shows(cx, window, &format!("approval-power-5-{id}")));
    assert_eq!(
        value_of(cx, window, &format!("approval-powers-more-{id}")).as_deref(),
        Some("2 more")
    );
    assert_eq!(
        hint_of(cx, window, &format!("approval-powers-more-{id}")).as_deref(),
        Some("does the thing 5 does the thing 6")
    );
}

// A plugin that asks for nothing new still says in the card what it cannot do.
#[gpui::test]
fn an_approval_with_no_powers_says_what_the_plugin_cannot_do(cx: &mut TestAppContext) {
    let (_kagan, window, _data) = open(cx);
    let options = vec![decline_install()];
    let detail = ApprovalDetail {
        source: Some("From a folder on this computer.".into()),
        path: None,
        powers: Vec::new(),
        caution: None,
        command: None,
    };
    let asked = ask_install_detail(cx, detail, options);
    cx.run_until_parked();
    let id = next_approval(cx).0;
    let powers = value_of(cx, window, &format!("approval-powers-{id}")).unwrap_or_default();
    assert!(
        powers.starts_with("No extra powers:"),
        "the card says what the plugin cannot do: {powers}"
    );
    click(cx, window, &format!("answer-{id}-decline"));
    assert_eq!(
        cx.foreground_executor().block_test(asked).unwrap(),
        "decline"
    );
}

#[gpui::test]
fn an_approval_can_be_answered(cx: &mut TestAppContext) {
    let (_kagan, window, _data) = open(cx);
    let options = yes_no_options();
    let asked = cx.update(|cx| {
        Workspace::ask_for_person(None, None, "Delete the plugin?".into(), options, cx)
    });
    cx.run_until_parked();
    let approval = next_approval(cx).0;
    click(cx, window, &format!("answer-{approval}-yes"));
    assert_eq!(cx.foreground_executor().block_test(asked).unwrap(), "yes");
}
