#![cfg_attr(
    unix,
    expect(
        clippy::disallowed_types,
        reason = "temporary W0-B allowlist: std::process::Command call sites are cleaned up in W1 and W2"
    )
)]
use std::time::{Duration, Instant};

use crate::tests::test_support::TestAppContext;
use crate::tests::test_support::kg_test;
use kg_domain::*;

use super::{Fixture, archive, op, started, thread, wait_for_status};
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

#[kg_test]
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

#[kg_test]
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

#[kg_test]
async fn numbers_are_not_reused_and_close_ends_one(cx: &mut TestAppContext) {
    let fixture = shell_fixture(cx).await;
    let (id, _reap) = started(&fixture, "/bin/sh", cx).await;
    assert_eq!(open(&id, cx).await, 1);
    assert_eq!(open(&id, cx).await, 2);
    assert_eq!(numbers(&id, cx).await, vec![1, 2]);
    let before_close = fixture
        .workspace
        .read_with(cx, |workspace, _| workspace.snapshot().generation);
    terminal(
        TerminalOp::Close {
            id: id.clone(),
            number: 1,
        },
        cx,
    )
    .await
    .unwrap();
    let after_close = fixture
        .workspace
        .read_with(cx, |workspace, _| workspace.snapshot().generation);
    assert!(
        after_close > before_close,
        "closing an extra terminal advances the snapshot generation"
    );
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

#[kg_test]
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

#[kg_test]
async fn archiving_ends_extra_terminals_and_refuses_new_ones(cx: &mut TestAppContext) {
    let fixture = shell_fixture(cx).await;
    let (id, _reap) = started(&fixture, "/bin/sh", cx).await;
    open(&id, cx).await;
    archive(&id, cx).await;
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

#[kg_test]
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

#[kg_test]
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

#[kg_test]
async fn archive_ends_extra_terminals_of_a_program_that_already_stopped(cx: &mut TestAppContext) {
    let fixture = shell_fixture(cx).await;
    let (id, _reap) = started(&fixture, "/bin/sh", cx).await;
    type_into(&id, None, "exit 0\n", cx).await;
    wait_for_status(&id, ThreadStatus::Idle, cx).await;
    open(&id, cx).await;
    archive(&id, cx).await;
    cx.executor().advance_clock(Duration::from_secs(12));
    cx.run_until_parked();
    until(cx, async |cx| numbers(&id, cx).await.is_empty()).await;
    assert_eq!(thread(&id, cx).await.status, ThreadStatus::Idle);
}

#[kg_test]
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

#[cfg(unix)]
struct Detached(std::path::PathBuf);

#[cfg(unix)]
impl Drop for Detached {
    fn drop(&mut self) {
        if let Ok(text) = std::fs::read_to_string(&self.0)
            && let Ok(pid) = text.trim().parse::<u32>()
        {
            let _ = std::process::Command::new("kill")
                .args(["-9", &pid.to_string()])
                .stderr(std::process::Stdio::null())
                .status();
        }
    }
}

#[cfg(unix)]
#[kg_test]
async fn an_extra_program_that_exits_while_the_pty_stays_open_closes_its_tab(
    cx: &mut TestAppContext,
) {
    use std::os::unix::fs::PermissionsExt as _;
    let fixture = shell_fixture(cx).await;
    let (id, _reap) = started(&fixture, "/bin/sh", cx).await;
    let number = open(&id, cx).await;
    let (release, gate) = std::sync::mpsc::channel();
    cx.update(|cx| {
        let workspace = Workspace::global(cx);
        let workspace = workspace.read(cx);
        let terminal = crate::thread::extra::find(&workspace, &id, number)
            .expect("the extra terminal is open");
        terminal.hold_eof(gate);
    });
    let marker = fixture.dir.path().join("detached");
    let script = fixture.dir.path().join("hold.sh");
    std::fs::write(
        &script,
        format!(
            "#!/bin/sh\nperl -MPOSIX=setsid -e 'my $pid = fork(); exit 0 if $pid; POSIX::setsid(); open my $file, q(>), $ARGV[0]; print $file $$; close $file; sleep 30' '{}' &\nwhile [ ! -f '{}' ]; do sleep 0.02; done\nexit 0\n",
            marker.display(),
            marker.display()
        ),
    )
    .unwrap();
    std::fs::set_permissions(&script, std::fs::Permissions::from_mode(0o755)).unwrap();
    let _detached = Detached(marker);
    type_into(
        &id,
        Some(number),
        &format!("exec {}\n", script.display()),
        cx,
    )
    .await;
    until(cx, async |cx| numbers(&id, cx).await.is_empty()).await;
    release.send(()).unwrap();
}
