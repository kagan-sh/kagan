use std::time::{Duration, Instant};

use gpui_kit::TestAppContext;
use kg_domain::*;

use super::{Fixture, op, started, thread, wait_for_status};
use crate::Workspace;

async fn shell_fixture(cx: &mut TestAppContext) -> Fixture {
    let fixture = Fixture::new(cx).await;
    let path = std::env::var_os("PATH").unwrap_or_default();
    fixture.workspace.update(cx, |workspace, _| {
        workspace
            .use_program_environment(std::path::Path::new(&path), std::path::Path::new("/bin/sh"));
    });
    fixture
}

async fn terminal(op_: TerminalOp, cx: &mut TestAppContext) -> Result<OpResult, OpError> {
    op(Op::Thread(ThreadOp::Terminal(op_)), cx).await
}

async fn open(id: &ThreadId, cx: &mut TestAppContext) -> u32 {
    match terminal(TerminalOp::New { id: id.clone() }, cx)
        .await
        .unwrap()
    {
        OpResult::Terminals(opened) => opened[0].number,
        other => panic!("{other:?}"),
    }
}

async fn numbers(id: &ThreadId, cx: &mut TestAppContext) -> Vec<u32> {
    match terminal(TerminalOp::List { id: id.clone() }, cx)
        .await
        .unwrap()
    {
        OpResult::Terminals(list) => list.into_iter().map(|extra| extra.number).collect(),
        other => panic!("{other:?}"),
    }
}

async fn type_into(id: &ThreadId, number: Option<u32>, text: &str, cx: &mut TestAppContext) {
    op(
        Op::Thread(ThreadOp::Input {
            id: id.clone(),
            text: text.into(),
            terminal: number,
            attachments: Vec::new(),
        }),
        cx,
    )
    .await
    .unwrap();
}

async fn screen(id: &ThreadId, number: Option<u32>, cx: &mut TestAppContext) -> String {
    match op(
        Op::Thread(ThreadOp::Screen {
            id: id.clone(),
            scrollback: false,
            lines: None,
            terminal: number,
        }),
        cx,
    )
    .await
    .unwrap()
    {
        OpResult::Screen(text) => text,
        other => panic!("{other:?}"),
    }
}

async fn until(cx: &mut TestAppContext, mut done: impl AsyncFnMut(&mut TestAppContext) -> bool) {
    let deadline = Instant::now() + Duration::from_secs(8);
    while !done(cx).await {
        assert!(Instant::now() < deadline, "timed out");
        cx.executor().advance_clock(Duration::from_millis(40));
        cx.run_until_parked();
        std::thread::sleep(Duration::from_millis(20));
    }
}

#[gpui_kit::test]
async fn an_extra_terminal_runs_a_shell_in_the_threads_folder(cx: &mut TestAppContext) {
    let fixture = shell_fixture(cx).await;
    let (id, _reap) = started(&fixture, "/bin/sh", cx).await;
    let number = open(&id, cx).await;
    assert_eq!(number, 1);
    type_into(
        &id,
        Some(number),
        "printf 'extra-%s\\n' \"$(basename \"$PWD\")\"\n",
        cx,
    )
    .await;
    let folder = fixture
        .dir
        .path()
        .file_name()
        .unwrap()
        .to_string_lossy()
        .into_owned();
    let wanted = format!("extra-{folder}");
    until(cx, async |cx| {
        screen(&id, Some(number), cx).await.contains(&wanted)
    })
    .await;
    assert!(!screen(&id, None, cx).await.contains("extra-"));
    let grid = cx
        .update(|cx| Workspace::global(cx).read(cx).grid(&id, Some(number)))
        .unwrap();
    assert!(grid.lines.iter().any(|line| {
        line.iter()
            .map(|cell| cell.c)
            .collect::<String>()
            .contains(&wanted)
    }));
}

#[gpui_kit::test]
async fn live_containments_names_each_terminal_and_what_ends_it(cx: &mut TestAppContext) {
    let fixture = shell_fixture(cx).await;
    let (id, _reap) = started(&fixture, "/bin/sh", cx).await;
    let number = open(&id, cx).await;
    let expected = "tree";
    let live = fixture
        .workspace
        .read_with(cx, |workspace, _| workspace.live_containments());
    assert!(
        live.contains(&(id.clone(), None, expected.into())),
        "{live:?}"
    );
    assert!(
        live.contains(&(id.clone(), Some(number), expected.into())),
        "{live:?}"
    );
}

#[gpui_kit::test]
async fn numbers_are_not_reused_and_close_ends_one(cx: &mut TestAppContext) {
    let fixture = shell_fixture(cx).await;
    let (id, _reap) = started(&fixture, "/bin/sh", cx).await;
    assert_eq!(open(&id, cx).await, 1);
    assert_eq!(open(&id, cx).await, 2);
    assert_eq!(numbers(&id, cx).await, vec![1, 2]);
    terminal(
        TerminalOp::Close {
            id: id.clone(),
            number: 1,
        },
        cx,
    )
    .await
    .unwrap();
    assert_eq!(numbers(&id, cx).await, vec![2]);
    assert!(matches!(
        terminal(
            TerminalOp::Close {
                id: id.clone(),
                number: 1
            },
            cx
        )
        .await,
        Err(OpError::NotFound(_))
    ));
    terminal(
        TerminalOp::Close {
            id: id.clone(),
            number: 2,
        },
        cx,
    )
    .await
    .unwrap();
    assert_eq!(open(&id, cx).await, 3);
    assert!(matches!(
        op(
            Op::Thread(ThreadOp::Input {
                id: id.clone(),
                text: "x".into(),
                terminal: Some(1),
                attachments: Vec::new(),
            }),
            cx,
        )
        .await,
        Err(OpError::NotFound(_))
    ));
}

#[gpui_kit::test]
async fn a_shell_that_exits_closes_its_tab_and_leaves_the_thread_alone(cx: &mut TestAppContext) {
    let fixture = shell_fixture(cx).await;
    let (id, _reap) = started(&fixture, "/bin/sh", cx).await;
    let before = thread(&id, cx).await;
    let number = open(&id, cx).await;
    type_into(&id, Some(number), "exit 3\n", cx).await;
    until(cx, async |cx| numbers(&id, cx).await.is_empty()).await;
    let after = thread(&id, cx).await;
    assert_eq!(after.status, ThreadStatus::Active);
    assert_eq!(after.mark, before.mark);
    assert_eq!(after.latest_attention_at, before.latest_attention_at);
}

#[gpui_kit::test]
async fn archiving_ends_extra_terminals_and_refuses_new_ones(cx: &mut TestAppContext) {
    let fixture = shell_fixture(cx).await;
    let (id, _reap) = started(&fixture, "/bin/sh", cx).await;
    open(&id, cx).await;
    op(Op::Thread(ThreadOp::Archive { id: id.clone() }), cx)
        .await
        .unwrap();
    assert_eq!(
        numbers(&id, cx).await,
        vec![1],
        "Undo keeps them for the grace"
    );
    cx.executor().advance_clock(Duration::from_secs(12));
    cx.run_until_parked();
    wait_for_status(&id, ThreadStatus::Idle, cx).await;
    assert!(numbers(&id, cx).await.is_empty());
    assert!(matches!(
        terminal(TerminalOp::New { id: id.clone() }, cx).await,
        Err(OpError::Invalid(_))
    ));
}

#[gpui_kit::test]
async fn quitting_ends_extra_terminals(cx: &mut TestAppContext) {
    let fixture = shell_fixture(cx).await;
    let (id, _reap) = started(&fixture, "/bin/sh", cx).await;
    open(&id, cx).await;
    fixture
        .workspace
        .update(cx, |workspace, _| workspace.end_programs());
    assert!(numbers(&id, cx).await.is_empty());
}

async fn links(id: &ThreadId, cx: &mut TestAppContext) -> Vec<String> {
    match op(Op::Thread(ThreadOp::Links { id: id.clone() }), cx)
        .await
        .unwrap()
    {
        OpResult::Links(links) => links,
        other => panic!("{other:?}"),
    }
}

#[gpui_kit::test]
async fn links_lists_what_every_terminal_printed_newest_last(cx: &mut TestAppContext) {
    let fixture = shell_fixture(cx).await;
    let (id, _reap) = started(&fixture, "/bin/sh", cx).await;
    type_into(
        &id,
        None,
        "printf 'Local: http%s\\n' '://localhost:3000/'\n",
        cx,
    )
    .await;
    let number = open(&id, cx).await;
    type_into(
        &id,
        Some(number),
        "printf 'at http%s.\\n' '://127.0.0.1:5173'\n",
        cx,
    )
    .await;
    until(cx, async |cx| links(&id, cx).await.len() == 2).await;
    assert_eq!(
        links(&id, cx).await,
        ["http://localhost:3000/", "http://127.0.0.1:5173"]
    );
}

#[gpui_kit::test]
async fn archive_ends_extra_terminals_of_a_program_that_already_stopped(cx: &mut TestAppContext) {
    let fixture = shell_fixture(cx).await;
    let (id, _reap) = started(&fixture, "/bin/sh", cx).await;
    type_into(&id, None, "exit 0\n", cx).await;
    wait_for_status(&id, ThreadStatus::Idle, cx).await;
    open(&id, cx).await;
    op(Op::Thread(ThreadOp::Archive { id: id.clone() }), cx)
        .await
        .unwrap();
    cx.executor().advance_clock(Duration::from_secs(12));
    cx.run_until_parked();
    until(cx, async |cx| numbers(&id, cx).await.is_empty()).await;
    assert_eq!(thread(&id, cx).await.status, ThreadStatus::Idle);
}

#[gpui_kit::test]
async fn extra_terminals_are_capped_at_max_extra_terminals(cx: &mut TestAppContext) {
    let fixture = shell_fixture(cx).await;
    let (id, _reap) = started(&fixture, "/bin/sh", cx).await;
    for _ in 0..crate::thread::extra::MAX_EXTRA_TERMINALS {
        open(&id, cx).await;
    }
    assert_eq!(
        numbers(&id, cx).await.len(),
        crate::thread::extra::MAX_EXTRA_TERMINALS
    );
    let refused = terminal(TerminalOp::New { id: id.clone() }, cx)
        .await
        .unwrap_err();
    assert!(
        matches!(refused, OpError::Invalid(ref message) if message.contains("extra terminals open")),
        "{refused:?}"
    );
}
