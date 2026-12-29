use kg_core::test_support::TestAppContext;
use kg_domain::*;
use kg_test_macro::kg_test;

use super::{Fixture, approve_pending, op, stop, wait_for_status};
#[cfg(unix)]
use super::{answer_approve, events, first_approval, screen_with, sent_text, started};

fn add(title: &str, body: &str) -> Op {
    Op::SavedPrompt(SavedPromptOp::Add {
        title: title.into(),
        body: Some(body.into()),
        file: None,
    })
}

async fn added(title: &str, body: &str, cx: &mut TestAppContext) -> SavedPrompt {
    let OpResult::SavedPrompt(prompt) = op(add(title, body), cx).await.unwrap() else {
        panic!("saved prompt");
    };
    prompt
}

#[kg_test]
async fn add_search_star_and_delete_round_trip(cx: &mut TestAppContext) {
    let _fixture = Fixture::new(cx).await;
    let notes = added("  Notes  ", "remember this", cx).await;
    assert_eq!(notes.title, "Notes");
    assert!(!notes.starred);
    let other = added("Other", "Hello body", cx).await;
    let OpResult::SavedPrompts(found) = op(
        Op::SavedPrompt(SavedPromptOp::Search {
            text: "HELLO".into(),
        }),
        cx,
    )
    .await
    .unwrap() else {
        panic!("search");
    };
    assert_eq!(found.len(), 1);
    assert_eq!(found[0].id, other.id);
    let OpResult::SavedPrompt(starred) = op(
        Op::SavedPrompt(SavedPromptOp::Star {
            id: notes.id.clone(),
            starred: true,
        }),
        cx,
    )
    .await
    .unwrap() else {
        panic!("star");
    };
    assert!(starred.starred);
    let OpResult::SavedPrompts(all) = op(
        Op::SavedPrompt(SavedPromptOp::Search {
            text: String::new(),
        }),
        cx,
    )
    .await
    .unwrap() else {
        panic!("list");
    };
    assert_eq!(all[0].id, notes.id);
    let deleting = cx.update(|cx| {
        kg_core::Workspace::dispatch(
            Op::SavedPrompt(SavedPromptOp::Delete {
                id: other.id.clone(),
            }),
            cx,
        )
    });
    cx.run_until_parked();
    approve_pending(cx).await;
    deleting.await.unwrap();
    let missing = op(
        Op::SavedPrompt(SavedPromptOp::Delete {
            id: SavedPromptId("svp_missing".into()),
        }),
        cx,
    )
    .await
    .unwrap_err();
    assert!(matches!(missing, OpError::NotFound(_)));
    let empty = op(add("   ", "text"), cx).await.unwrap_err();
    assert!(matches!(empty, OpError::Invalid(_)));
}

#[kg_test]
async fn saved_prompt_changes_advance_the_snapshot_generation(cx: &mut TestAppContext) {
    let fixture = Fixture::new(cx).await;
    let generation = |cx: &mut TestAppContext| {
        fixture
            .workspace
            .read_with(cx, |workspace, _| workspace.snapshot().generation)
    };
    let before_add = generation(cx);
    let prompt = added("Notes", "old", cx).await;
    let after_add = generation(cx);
    assert!(after_add > before_add, "add announces a change");
    op(
        Op::SavedPrompt(SavedPromptOp::Star {
            id: prompt.id.clone(),
            starred: true,
        }),
        cx,
    )
    .await
    .unwrap();
    let after_star = generation(cx);
    assert!(after_star > after_add, "star announces a change");
    op(
        Op::SavedPrompt(SavedPromptOp::Edit {
            id: prompt.id.clone(),
            title: "Notes".into(),
            body: "new".into(),
        }),
        cx,
    )
    .await
    .unwrap();
    let after_edit = generation(cx);
    assert!(after_edit > after_star, "edit announces a change");
    let deleting = cx.update(|cx| {
        kg_core::Workspace::dispatch(
            Op::SavedPrompt(SavedPromptOp::Delete {
                id: prompt.id.clone(),
            }),
            cx,
        )
    });
    cx.run_until_parked();
    approve_pending(cx).await;
    deleting.await.unwrap();
    assert!(generation(cx) > after_edit, "delete announces a change");
}

#[kg_test]
async fn add_refuses_a_body_with_no_text_and_keeps_line_breaks(cx: &mut TestAppContext) {
    let _fixture = Fixture::new(cx).await;
    for body in ["  \n", "\u{1}\u{2}"] {
        let error = op(add("Title", body), cx).await.unwrap_err();
        assert!(matches!(error, OpError::Invalid(_)), "{body:?}");
    }
    added("Lines", "one\ntwo", cx).await;
}

async fn send_saved(prompt: &SavedPrompt, thread_id: &ThreadId, cx: &mut TestAppContext) {
    op(
        Op::SavedPrompt(SavedPromptOp::Send {
            id: prompt.id.clone(),
            thread_id: thread_id.clone(),
        }),
        cx,
    )
    .await
    .unwrap();
}

#[cfg(unix)]
#[kg_test]
async fn send_uses_the_same_path_as_thread_send(cx: &mut TestAppContext) {
    let fixture = Fixture::new(cx).await;
    let program = super::script(
        fixture.dir.path(),
        "echo-saved",
        "while IFS= read -r line; do printf 'got:%s\\n' \"$line\"; done",
    );
    let (id, _reap) = started(&fixture, &program, cx).await;
    let prompt = added("Greet", "hello", cx).await;
    send_saved(&prompt, &id, cx).await;
    let frame = screen_with(&id, "got:hello", cx).await;
    assert!(frame.contains("got:hello"), "{frame}");
    assert_eq!(sent_text(&events(&id, cx).await), ["hello"]);
}

#[kg_test]
async fn send_reaches_a_chat_threads_agent(cx: &mut TestAppContext) {
    let fixture = Fixture::new(cx).await;
    let agent = crate::acp_common::Agent::new(
        &["ses_saved"],
        &[serde_json::json!({ "chunks": ["hi"], "stopReason": "end_turn" })],
    );
    let id = crate::acp_common::started(&fixture, &agent, cx).await;
    let prompt = added("Greet", "hello", cx).await;
    send_saved(&prompt, &id, cx).await;
    let kinds = super::wait_for(
        &id,
        |kinds| {
            kinds.iter().any(|kind| {
                matches!(
                    kind,
                    EventKind::Message {
                        role: Role::Agent,
                        ..
                    }
                )
            })
        },
        cx,
    )
    .await;
    assert_eq!(super::agent_said(&kinds), "hi", "{kinds:?}");
    assert!(
        kinds.iter().any(|kind| matches!(kind, EventKind::Message { role: Role::User, text, .. } if text == "hello")),
        "the prompt is the person's message: {kinds:?}"
    );
    stop(&id, cx).await;
}

// The person sees why a chat thread takes no prompt, not that an existing thread is missing.
#[kg_test]
async fn send_says_why_when_a_chat_threads_agent_is_not_running(cx: &mut TestAppContext) {
    let fixture = Fixture::new(cx).await;
    let agent = crate::acp_common::Agent::new(
        &["ses_gone"],
        &[serde_json::json!({ "chunks": ["bye"], "stopReason": "end_turn", "quit": true })],
    );
    let id = crate::acp_common::started(&fixture, &agent, cx).await;
    op(
        Op::Thread(ThreadOp::Send {
            id: id.clone(),
            text: Some("go".into()),
            file: None,
        }),
        cx,
    )
    .await
    .unwrap();
    super::wait_for(
        &id,
        |kinds| {
            kinds
                .iter()
                .any(|kind| matches!(kind, EventKind::TurnEnded { .. }))
        },
        cx,
    )
    .await;
    wait_for_status(&id, ThreadStatus::Idle, cx).await;
    let prompt = added("Late", "hello", cx).await;
    let refused = op(
        Op::SavedPrompt(SavedPromptOp::Send {
            id: prompt.id,
            thread_id: id,
        }),
        cx,
    )
    .await
    .unwrap_err();
    assert!(
        matches!(refused, OpError::Invalid(ref message) if message.contains("start the thread again")),
        "{refused}"
    );
}

#[kg_test]
async fn send_to_a_missing_thread_names_the_thread(cx: &mut TestAppContext) {
    let _fixture = Fixture::new(cx).await;
    let prompt = added("Greet", "hello", cx).await;
    let missing = ThreadId("thr_missing".into());
    let refused = op(
        Op::SavedPrompt(SavedPromptOp::Send {
            id: prompt.id,
            thread_id: missing.clone(),
        }),
        cx,
    )
    .await
    .unwrap_err();
    assert!(
        matches!(refused, OpError::NotFound(ref message) if message.contains(missing.0.as_str())),
        "{refused}"
    );
}

#[kg_test]
async fn edit_changes_the_title_and_text_and_keeps_the_star(cx: &mut TestAppContext) {
    let _fixture = Fixture::new(cx).await;
    let notes = added("Notes", "old text", cx).await;
    op(
        Op::SavedPrompt(SavedPromptOp::Star {
            id: notes.id.clone(),
            starred: true,
        }),
        cx,
    )
    .await
    .unwrap();
    let OpResult::SavedPrompt(edited) = op(
        Op::SavedPrompt(SavedPromptOp::Edit {
            id: notes.id.clone(),
            title: "  Plans  ".into(),
            body: "new text\nsecond line".into(),
        }),
        cx,
    )
    .await
    .unwrap() else {
        panic!("edit");
    };
    assert_eq!(edited.id, notes.id);
    assert_eq!(edited.title, "Plans");
    assert_eq!(edited.body, "new text\nsecond line");
    assert!(edited.starred, "an edit keeps the star");
    let OpResult::SavedPrompts(found) = op(
        Op::SavedPrompt(SavedPromptOp::Search {
            text: "second line".into(),
        }),
        cx,
    )
    .await
    .unwrap() else {
        panic!("search");
    };
    assert_eq!(found.len(), 1, "the new text is what search finds");
    let missing = op(
        Op::SavedPrompt(SavedPromptOp::Edit {
            id: SavedPromptId("svp_missing".into()),
            title: "Title".into(),
            body: "text".into(),
        }),
        cx,
    )
    .await
    .unwrap_err();
    assert!(matches!(missing, OpError::NotFound(_)), "{missing}");
    let empty = op(
        Op::SavedPrompt(SavedPromptOp::Edit {
            id: notes.id,
            title: "   ".into(),
            body: "text".into(),
        }),
        cx,
    )
    .await
    .unwrap_err();
    assert!(matches!(empty, OpError::Invalid(_)), "{empty}");
}

#[cfg(unix)]
#[kg_test]
async fn deleting_a_saved_prompt_waits_for_the_person(cx: &mut TestAppContext) {
    let _fixture = Fixture::new(cx).await;
    let notes = added("Notes", "text", cx).await;
    let deleting = cx.update(|cx| {
        kg_core::Workspace::dispatch(
            Op::SavedPrompt(SavedPromptOp::Delete {
                id: notes.id.clone(),
            }),
            cx,
        )
    });
    cx.run_until_parked();
    assert!(
        prompt_listed(&notes.id, cx).await,
        "nothing is deleted before the person answers"
    );
    let approval = first_approval(cx);
    answer_approve(approval, cx).await;
    deleting.await.unwrap();
    assert!(!prompt_listed(&notes.id, cx).await);
}

#[cfg(unix)]
async fn prompt_listed(id: &SavedPromptId, cx: &mut TestAppContext) -> bool {
    let OpResult::SavedPrompts(all) = op(
        Op::SavedPrompt(SavedPromptOp::Search {
            text: String::new(),
        }),
        cx,
    )
    .await
    .unwrap() else {
        panic!("list");
    };
    all.iter().any(|prompt| &prompt.id == id)
}

#[kg_test]
async fn a_saved_prompt_title_is_refused_when_another_has_it(cx: &mut TestAppContext) {
    let _fixture = Fixture::new(cx).await;
    added("Review", "first", cx).await;
    let error = op(add("review", "second"), cx).await.unwrap_err();
    assert_eq!(
        error.to_string(),
        "a saved prompt named review already exists"
    );
}
