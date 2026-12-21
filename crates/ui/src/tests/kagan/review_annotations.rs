use std::path::{Path, PathBuf};

use gpui::{AnyWindowHandle, Entity, TestAppContext, px, size};
use kg_core::Workspace;
use kg_domain::{
    ANNOTATIONS_PER_THREAD_MAX, AnnotationKind, DiffAnnotation, DiffOp, DiffScope, DiffSide,
    Environment, EnvironmentId, EnvironmentProvider, EnvironmentStatus, Op, OpError, OpResult,
    ProjectId, ThreadId, ThreadStatus,
};

use super::{
    acp_thread, click, committed_repo, git, label, open, refresh_thread, selected_of, shows,
    value_of, wait_until,
};
use crate::kagan::{Kagan, review_read};

struct ReviewFixture {
    kagan: Entity<Kagan>,
    window: AnyWindowHandle,
    _data: tempfile::TempDir,
    thread: ThreadId,
    repo: PathBuf,
}

fn seed_thread(data: &Path, project: &ProjectId, repo: &Path) -> ThreadId {
    let store = kg_store::Store::open(data.join("kagan.sqlite3")).unwrap();
    let id = ThreadId("thr_review_notes".into());
    let environment = EnvironmentId("env_review_notes".into());
    store
        .put_environment(&Environment {
            id: environment.clone(),
            project_id: project.clone(),
            path: repo.to_path_buf(),
            status: EnvironmentStatus::Ready,
            provider: EnvironmentProvider::Worktree,
            branch: None,
            base_branch: None,
            retire_at: None,
            error: None,
        })
        .unwrap();
    let mut thread = acp_thread(id.clone(), "Review notes", ThreadStatus::Idle);
    thread.project_id = project.clone();
    thread.environment_id = Some(environment);
    store.put_thread(&thread).unwrap();
    id
}

fn fixture(cx: &mut TestAppContext) -> ReviewFixture {
    fixture_from(cx, "one\n", "one\ntwo\nthree\n")
}

fn fixture_from(cx: &mut TestAppContext, base: &str, working: &str) -> ReviewFixture {
    let (kagan, window, data) = open(cx);
    let (repo, project) = committed_repo(cx, data.path());
    if base != "one\n" {
        std::fs::write(repo.join("notes.txt"), base).unwrap();
        git(&repo, &["add", "notes.txt"]);
        git(&repo, &["commit", "-qm", "base"]);
    }
    std::fs::write(repo.join("notes.txt"), working).unwrap();
    let thread = seed_thread(data.path(), &project.id, &repo);
    refresh_thread(cx, &thread);
    wait_until(cx, |cx| shows(cx, window, &format!("thread-{}", thread.0)));
    ReviewFixture {
        kagan,
        window,
        _data: data,
        thread,
        repo,
    }
}

fn diff(cx: &mut TestAppContext, op: DiffOp) -> Result<OpResult, OpError> {
    let task = cx.update(|cx| Workspace::dispatch(Op::Diff(op), cx));
    cx.foreground_executor().block_test(task)
}

fn open_diff(
    cx: &mut TestAppContext,
    fixture: &ReviewFixture,
    scope: DiffScope,
    base: Option<&str>,
    path: Option<&str>,
    line: Option<u32>,
) -> Result<OpResult, OpError> {
    diff(
        cx,
        DiffOp::Open {
            thread_id: fixture.thread.clone(),
            scope: Some(scope),
            base: base.map(str::to_owned),
            rev: None,
            worktree: None,
            path: path.map(str::to_owned),
            line,
            side: Some(DiffSide::New),
        },
    )
}

fn open_review(cx: &mut TestAppContext, fixture: &ReviewFixture, line: Option<u32>) {
    let result = open_diff(
        cx,
        fixture,
        DiffScope::Uncommitted,
        None,
        Some("notes.txt"),
        line,
    );
    assert_eq!(result, Ok(OpResult::Done));
    cx.run_until_parked();
}

#[derive(Clone, Copy)]
struct Annotation<'a> {
    scope: DiffScope,
    path: &'a str,
    line: u32,
    end: Option<u32>,
    side: DiffSide,
    kind: AnnotationKind,
    body: &'a str,
}

fn note<'a>(path: &'a str, line: u32, body: &'a str) -> Annotation<'a> {
    Annotation {
        scope: DiffScope::Uncommitted,
        path,
        line,
        end: None,
        side: DiffSide::New,
        kind: AnnotationKind::Note,
        body,
    }
}

fn annotate(
    cx: &mut TestAppContext,
    thread: &ThreadId,
    annotation: Annotation<'_>,
) -> Result<OpResult, OpError> {
    diff(
        cx,
        DiffOp::Annotate {
            thread_id: thread.clone(),
            scope: annotation.scope,
            path: annotation.path.into(),
            line: annotation.line,
            end: annotation.end,
            side: annotation.side,
            kind: annotation.kind,
            body: annotation.body.into(),
        },
    )
}

fn clear(
    cx: &mut TestAppContext,
    thread: &ThreadId,
    id: Option<&str>,
    path: Option<&str>,
    all: bool,
) -> Result<OpResult, OpError> {
    diff(
        cx,
        DiffOp::Clear {
            thread_id: thread.clone(),
            id: id.map(str::to_owned),
            path: path.map(str::to_owned),
            all,
        },
    )
}

fn annotations(
    cx: &mut TestAppContext,
    thread: &ThreadId,
    scope: Option<DiffScope>,
    path: Option<&str>,
) -> Vec<DiffAnnotation> {
    let result = diff(
        cx,
        DiffOp::Annotations {
            thread_id: thread.clone(),
            scope,
            path: path.map(str::to_owned),
        },
    );
    match result {
        Ok(OpResult::DiffAnnotations(annotations)) => annotations,
        other => panic!("annotations: {other:?}"),
    }
}

fn annotation_from(result: Result<OpResult, OpError>) -> DiffAnnotation {
    match result {
        Ok(OpResult::DiffAnnotation(annotation)) => annotation,
        other => panic!("annotation: {other:?}"),
    }
}

fn reply_to_annotation(
    cx: &mut TestAppContext,
    fixture: &ReviewFixture,
    id: &str,
) -> kg_domain::DiffNote {
    click(cx, fixture.window, &format!("review-annotation-reply-{id}"));
    wait_until(cx, |cx| shows(cx, fixture.window, "review-comment-input"));
    cx.update(|cx| review_read::review_draft_note(fixture.kagan.read(cx)))
        .expect("a draft reply")
}

fn dismiss_annotation(cx: &mut TestAppContext, fixture: &ReviewFixture, id: &str) {
    click(
        cx,
        fixture.window,
        &format!("review-annotation-dismiss-{id}"),
    );
    wait_until(cx, |cx| {
        !shows(cx, fixture.window, &format!("review-annotation-{id}"))
    });
    assert!(annotations(cx, &fixture.thread, None, None).is_empty());
}

#[gpui::test]
fn an_agent_annotation_renders_inline_and_stays_out_of_review_drafts(cx: &mut TestAppContext) {
    let fixture = fixture(cx);
    open_review(cx, &fixture, Some(2));
    wait_until(cx, |cx| {
        cx.update(|cx| review_read::review_cursor(fixture.kagan.read(cx)))
            == Some((DiffSide::New, 2))
    });

    let annotation = annotation_from(annotate(
        cx,
        &fixture.thread,
        Annotation {
            kind: AnnotationKind::Warn,
            ..note("notes.txt", 2, "Check this line")
        },
    ));
    assert_eq!(annotation.id, "ann_1");
    assert_eq!(annotation.kind, AnnotationKind::Warn);
    wait_until(cx, |cx| {
        shows(cx, fixture.window, "review-annotation-ann_1")
    });
    assert_eq!(
        label(cx, fixture.window, "review-annotation-ann_1"),
        "Agent Warn"
    );
    assert_eq!(
        value_of(cx, fixture.window, "review-annotation-ann_1").as_deref(),
        Some("Check this line")
    );
    assert_eq!(
        cx.update(|cx| review_read::review_note_count(fixture.kagan.read(cx))),
        0
    );
    wait_until(cx, |cx| {
        shows(cx, fixture.window, "review-file-annotations-notes.txt")
    });
    assert_eq!(
        value_of(cx, fixture.window, "review-file-annotations-notes.txt").as_deref(),
        Some("1")
    );
}

#[gpui::test]
fn open_switches_scope_opens_the_file_and_resolves_the_line(cx: &mut TestAppContext) {
    let fixture = fixture(cx);
    git(&fixture.repo, &["checkout", "-q", "-b", "feature"]);
    git(&fixture.repo, &["add", "."]);
    git(&fixture.repo, &["commit", "-qm", "feature"]);

    assert_eq!(
        open_diff(cx, &fixture, DiffScope::Branch, Some("main"), None, None),
        Ok(OpResult::Done)
    );
    wait_until(cx, |cx| shows(cx, fixture.window, "change-notes.txt"));

    assert_eq!(
        open_diff(
            cx,
            &fixture,
            DiffScope::Branch,
            Some("main"),
            Some("notes.txt"),
            Some(2)
        ),
        Ok(OpResult::Done)
    );
    wait_until(cx, |cx| {
        cx.update(|cx| review_read::review_cursor(fixture.kagan.read(cx)))
            == Some((DiffSide::New, 2))
    });
    assert_eq!(
        cx.update(|cx| review_read::review_scope(fixture.kagan.read(cx))),
        Some(DiffScope::Branch)
    );
    assert_eq!(
        cx.update(|cx| review_read::review_path(fixture.kagan.read(cx))),
        Some("notes.txt".into())
    );
    assert!(shows(cx, fixture.window, "review"));
    assert!(
        cx.update(|cx| review_read::open_diff_lines(fixture.kagan.read(cx)))
            .iter()
            .any(|line| line.contains("two"))
    );
}

#[gpui::test]
fn reply_opens_a_user_draft_on_the_annotation_and_dismiss_removes_it(cx: &mut TestAppContext) {
    let fixture = fixture(cx);
    open_review(cx, &fixture, Some(2));
    wait_until(cx, |cx| {
        cx.update(|cx| review_read::review_cursor(fixture.kagan.read(cx)))
            == Some((DiffSide::New, 2))
    });
    annotation_from(annotate(
        cx,
        &fixture.thread,
        Annotation {
            end: Some(3),
            kind: AnnotationKind::Issue,
            ..note("notes.txt", 2, "This range needs a fix")
        },
    ));
    wait_until(cx, |cx| {
        shows(cx, fixture.window, "review-annotation-ann_1")
    });

    let draft = reply_to_annotation(cx, &fixture, "ann_1");
    assert_eq!(draft.scope, DiffScope::Uncommitted);
    assert_eq!(draft.path, "notes.txt");
    assert_eq!(draft.side, DiffSide::New);
    assert_eq!((draft.start, draft.end), (2, 3));
    assert_eq!(
        cx.update(|cx| review_read::review_note_count(fixture.kagan.read(cx))),
        0
    );
    dismiss_annotation(cx, &fixture, "ann_1");
}

#[gpui::test]
fn annotations_list_by_scope_and_path(cx: &mut TestAppContext) {
    let fixture = fixture(cx);
    open_review(cx, &fixture, None);
    let one = annotation_from(annotate(cx, &fixture.thread, note("notes.txt", 1, "one")));
    let two = annotation_from(annotate(cx, &fixture.thread, note("other.txt", 1, "two")));
    let three = annotation_from(annotate(
        cx,
        &fixture.thread,
        Annotation {
            scope: DiffScope::Branch,
            ..note("notes.txt", 2, "three")
        },
    ));
    assert_eq!([&one.id, &two.id, &three.id], ["ann_1", "ann_2", "ann_3"]);

    let ids = |annotations: Vec<DiffAnnotation>| {
        annotations
            .into_iter()
            .map(|annotation| annotation.id)
            .collect::<Vec<_>>()
    };
    assert_eq!(
        ids(annotations(
            cx,
            &fixture.thread,
            Some(DiffScope::Uncommitted),
            None
        )),
        ["ann_1", "ann_2"]
    );
    assert_eq!(
        ids(annotations(
            cx,
            &fixture.thread,
            Some(DiffScope::Uncommitted),
            Some("other.txt")
        )),
        ["ann_2"]
    );
    assert_eq!(
        ids(annotations(cx, &fixture.thread, None, Some("notes.txt"))),
        ["ann_1", "ann_3"]
    );
}

#[gpui::test]
fn clear_removes_annotations_by_id_path_or_all(cx: &mut TestAppContext) {
    let fixture = fixture(cx);
    open_review(cx, &fixture, None);
    annotation_from(annotate(cx, &fixture.thread, note("notes.txt", 1, "one")));
    annotation_from(annotate(cx, &fixture.thread, note("other.txt", 1, "two")));
    annotation_from(annotate(cx, &fixture.thread, note("notes.txt", 2, "three")));
    let ids = |cx: &mut TestAppContext| {
        annotations(cx, &fixture.thread, None, None)
            .into_iter()
            .map(|annotation| annotation.id)
            .collect::<Vec<_>>()
    };
    assert_eq!(ids(cx), ["ann_1", "ann_2", "ann_3"]);
    assert_eq!(
        clear(cx, &fixture.thread, Some("ann_1"), None, false),
        Ok(OpResult::Done)
    );
    assert_eq!(ids(cx), ["ann_2", "ann_3"]);
    assert_eq!(
        clear(cx, &fixture.thread, None, Some("other.txt"), false),
        Ok(OpResult::Done)
    );
    assert_eq!(ids(cx), ["ann_3"]);
    assert_eq!(
        clear(cx, &fixture.thread, None, None, true),
        Ok(OpResult::Done)
    );
    assert!(ids(cx).is_empty());
    let four = annotation_from(annotate(cx, &fixture.thread, note("notes.txt", 1, "four")));
    assert_eq!(four.id, "ann_4");
}

#[gpui::test]
fn annotations_are_capped_per_thread(cx: &mut TestAppContext) {
    let fixture = fixture(cx);
    for index in 0..ANNOTATIONS_PER_THREAD_MAX {
        annotation_from(annotate(
            cx,
            &fixture.thread,
            note("notes.txt", 1, &format!("note {index}")),
        ));
    }
    let refused = annotate(cx, &fixture.thread, note("notes.txt", 1, "too many"));
    assert!(matches!(refused, Err(OpError::Invalid(_))), "{refused:?}");
}

#[gpui::test]
fn split_view_annotation_reply_and_dismiss(cx: &mut TestAppContext) {
    let fixture = fixture(cx);
    open_review(cx, &fixture, Some(2));
    wait_until(cx, |cx| {
        cx.update(|cx| review_read::review_cursor(fixture.kagan.read(cx)))
            == Some((DiffSide::New, 2))
    });
    cx.simulate_window_resize(fixture.window, size(px(2000.), px(900.)));
    cx.run_until_parked();
    click(cx, fixture.window, "review-split");
    wait_until(cx, |cx| {
        selected_of(cx, fixture.window, "review-split") == Some(true)
    });
    annotation_from(annotate(
        cx,
        &fixture.thread,
        Annotation {
            end: Some(3),
            kind: AnnotationKind::Issue,
            ..note("notes.txt", 2, "split issue")
        },
    ));
    wait_until(cx, |cx| {
        shows(cx, fixture.window, "review-annotation-ann_1")
    });
    let draft = reply_to_annotation(cx, &fixture, "ann_1");
    assert_eq!(draft.side, DiffSide::New);
    assert_eq!((draft.start, draft.end), (2, 3));
    dismiss_annotation(cx, &fixture, "ann_1");
}

#[gpui::test]
fn old_side_annotations_on_removed_and_context_lines_render_in_both_layouts(
    cx: &mut TestAppContext,
) {
    let fixture = fixture_from(cx, "one\ntwo\nthree\n", "one\ntwo changed\nthree\n");
    open_review(cx, &fixture, None);
    wait_until(cx, |cx| shows(cx, fixture.window, "review"));
    annotation_from(annotate(
        cx,
        &fixture.thread,
        Annotation {
            side: DiffSide::Old,
            ..note("notes.txt", 1, "old context one")
        },
    ));
    annotation_from(annotate(
        cx,
        &fixture.thread,
        Annotation {
            side: DiffSide::Old,
            ..note("notes.txt", 2, "old removed two")
        },
    ));
    annotation_from(annotate(
        cx,
        &fixture.thread,
        Annotation {
            side: DiffSide::Old,
            ..note("notes.txt", 3, "old context three")
        },
    ));
    for id in ["ann_1", "ann_2", "ann_3"] {
        wait_until(cx, |cx| {
            shows(cx, fixture.window, &format!("review-annotation-{id}"))
        });
    }

    let draft = reply_to_annotation(cx, &fixture, "ann_1");
    assert_eq!(draft.side, DiffSide::Old);
    assert_eq!((draft.start, draft.end), (1, 1));
    cx.simulate_input(fixture.window, "answer");
    cx.run_until_parked();
    click(cx, fixture.window, "review-add-comment");
    wait_until(cx, |cx| shows(cx, fixture.window, "review-remove-0"));

    cx.simulate_window_resize(fixture.window, size(px(2000.), px(900.)));
    cx.run_until_parked();
    click(cx, fixture.window, "review-split");
    wait_until(cx, |cx| {
        selected_of(cx, fixture.window, "review-split") == Some(true)
    });
    for id in ["ann_1", "ann_2", "ann_3"] {
        wait_until(cx, |cx| {
            shows(cx, fixture.window, &format!("review-annotation-{id}"))
        });
    }
    assert!(shows(cx, fixture.window, "review-remove-0"));
}

#[gpui::test]
fn open_expands_a_collapsed_fold_to_reach_a_line(cx: &mut TestAppContext) {
    use std::fmt::Write as _;
    let mut base = String::new();
    for n in 1..=30 {
        writeln!(base, "line {n}").unwrap();
    }
    let working = base
        .replace("line 2\n", "changed two\n")
        .replace("line 28\n", "changed twenty-eight\n");
    let fixture = fixture_from(cx, &base, &working);
    open_review(cx, &fixture, None);
    wait_until(cx, |cx| shows(cx, fixture.window, "review-fold-6"));
    assert_eq!(
        open_diff(
            cx,
            &fixture,
            DiffScope::Uncommitted,
            None,
            Some("notes.txt"),
            Some(15)
        ),
        Ok(OpResult::Done)
    );
    wait_until(cx, |cx| {
        cx.update(|cx| review_read::review_cursor(fixture.kagan.read(cx)))
            == Some((DiffSide::New, 15))
    });
    wait_until(cx, |cx| {
        cx.update(|cx| review_read::review_expanded(fixture.kagan.read(cx)).contains(&6))
    });
    wait_until(cx, |cx| !shows(cx, fixture.window, "review-fold-6"));
}

#[gpui::test]
fn open_with_a_worktree_retargets_the_open_review(cx: &mut TestAppContext) {
    let fixture = fixture(cx);
    open_review(cx, &fixture, None);
    wait_until(cx, |cx| shows(cx, fixture.window, "review"));
    assert_eq!(
        cx.update(|cx| review_read::review_worktree(fixture.kagan.read(cx))),
        None
    );
    let linked = fixture.repo.parent().unwrap().join("linked");
    git(
        &fixture.repo,
        &[
            "worktree",
            "add",
            "-q",
            "-b",
            "linked",
            linked.to_str().unwrap(),
        ],
    );
    let result = diff(
        cx,
        DiffOp::Open {
            thread_id: fixture.thread.clone(),
            scope: Some(DiffScope::Uncommitted),
            base: None,
            rev: None,
            worktree: Some(linked.clone()),
            path: Some("notes.txt".into()),
            line: None,
            side: None,
        },
    );
    assert_eq!(result, Ok(OpResult::Done));
    wait_until(cx, |cx| {
        cx.update(|cx| review_read::review_worktree(fixture.kagan.read(cx))) == Some(linked.clone())
    });
    let result = diff(
        cx,
        DiffOp::Open {
            thread_id: fixture.thread.clone(),
            scope: Some(DiffScope::Branch),
            base: Some("main".into()),
            rev: None,
            worktree: Some(linked.clone()),
            path: Some("notes.txt".into()),
            line: None,
            side: None,
        },
    );
    assert_eq!(result, Ok(OpResult::Done));
    assert_eq!(
        cx.update(|cx| review_read::review_scope(fixture.kagan.read(cx))),
        Some(DiffScope::Branch)
    );
    assert_eq!(
        cx.update(|cx| review_read::review_worktree(fixture.kagan.read(cx))),
        Some(linked)
    );
}
