#[cfg(unix)]
use std::path::Path;

use crate::tests::test_support::TestAppContext;
use crate::tests::test_support::kg_test;
use kg_domain::*;
#[cfg(unix)]
use serde_json::json;

use super::Fixture;
#[cfg(unix)]
use super::{
    claude_line, events, fake_agent, op, open_at, ran, started, stop_and_wait, wait_for_status,
    wake_shown,
};
use crate::thread::resting::{remember_resume, resume_threads, set_resume_threads};

#[cfg(unix)]
fn after(args: &[String], flag: &str) -> Option<String> {
    let at = args.iter().position(|arg| arg == flag)?;
    args.get(at + 1).cloned()
}

#[cfg(unix)]
async fn start_again(id: &ThreadId, run: &Path, cx: &mut TestAppContext) -> Vec<String> {
    std::fs::remove_file(run.join("out").join("env")).unwrap();
    op(Op::Thread(ThreadOp::StartAgain { id: id.clone() }), cx)
        .await
        .unwrap();
    ran(run).0
}

#[cfg(unix)]
async fn notices(id: &ThreadId, cx: &mut TestAppContext) -> Vec<String> {
    events(id, cx)
        .await
        .into_iter()
        .filter_map(|event| match event.kind {
            EventKind::Notice { severity, text } => {
                assert_eq!(severity, NoticeSeverity::Info, "{text}");
                Some(text)
            }
            _ => None,
        })
        .collect()
}

#[cfg(unix)]
async fn integration(on: bool, cx: &mut TestAppContext) {
    op(
        Op::Preference(PreferenceOp::Set {
            key: "agent-integration".into(),
            value: json!(on),
        }),
        cx,
    )
    .await
    .unwrap();
}

#[cfg(unix)]
#[kg_test]
async fn start_again_resumes_the_conversation_the_first_start_named(cx: &mut TestAppContext) {
    let fixture = Fixture::new(cx).await;
    let run = fixture.dir.path().join("claude-run");
    let (id, _reap) = started(&fixture, &claude_line(&run), cx).await;
    let (first, _) = ran(&run);
    let conversation = after(&first, "--session-id").expect("a conversation id");
    assert!(after(&first, "--resume").is_none(), "{first:?}");
    stop_and_wait(&id, cx).await;
    let again = start_again(&id, &run, cx).await;
    assert_eq!(after(&again, "--resume"), Some(conversation), "{again:?}");
    assert!(after(&again, "--session-id").is_none(), "{again:?}");
    assert_eq!(again.last().map(String::as_str), Some("--person-arg"));
    assert!(notices(&id, cx).await.is_empty());
}

#[cfg(unix)]
#[kg_test]
async fn a_thread_without_a_saved_conversation_starts_a_new_one_and_says_so(
    cx: &mut TestAppContext,
) {
    let fixture = Fixture::new(cx).await;
    integration(false, cx).await;
    let run = fixture.dir.path().join("claude-run");
    let (id, _reap) = started(&fixture, &claude_line(&run), cx).await;
    assert_eq!(ran(&run).0, vec!["--person-arg"]);
    stop_and_wait(&id, cx).await;
    integration(true, cx).await;
    let again = start_again(&id, &run, cx).await;
    assert!(after(&again, "--session-id").is_some(), "{again:?}");
    assert!(
        notices(&id, cx)
            .await
            .iter()
            .any(|text| text.contains("no saved conversation to resume")),
    );
}

#[cfg(unix)]
#[kg_test]
async fn threads_in_one_folder_resume_their_own_conversations(cx: &mut TestAppContext) {
    let fixture = Fixture::new(cx).await;
    let (one, two) = (
        fixture.dir.path().join("one"),
        fixture.dir.path().join("two"),
    );
    let (first, _reap_one) = started(&fixture, &claude_line(&one), cx).await;
    let (second, _reap_two) = started(&fixture, &claude_line(&two), cx).await;
    assert_eq!(
        super::thread(&first, cx).await.environment_id,
        super::thread(&second, cx).await.environment_id
    );
    let first_conversation = after(&ran(&one).0, "--session-id").unwrap();
    let second_conversation = after(&ran(&two).0, "--session-id").unwrap();
    assert_ne!(first_conversation, second_conversation);
    stop_and_wait(&first, cx).await;
    stop_and_wait(&second, cx).await;
    assert_eq!(
        after(&start_again(&second, &two, cx).await, "--resume"),
        Some(second_conversation)
    );
    assert_eq!(
        after(&start_again(&first, &one, cx).await, "--resume"),
        Some(first_conversation)
    );
}

#[cfg(unix)]
#[kg_test]
async fn agent_integration_off_adds_no_conversation_on_start_again(cx: &mut TestAppContext) {
    let fixture = Fixture::new(cx).await;
    let run = fixture.dir.path().join("claude-run");
    let (id, _reap) = started(&fixture, &claude_line(&run), cx).await;
    ran(&run);
    stop_and_wait(&id, cx).await;
    integration(false, cx).await;
    assert_eq!(start_again(&id, &run, cx).await, vec!["--person-arg"]);
}

#[cfg(unix)]
#[kg_test]
async fn a_restart_resumes_the_conversation_without_start_again(cx: &mut TestAppContext) {
    let fixture = Fixture::new(cx).await;
    let run = fixture.dir.path().join("claude-run");
    let (id, _reap) = started(&fixture, &claude_line(&run), cx).await;
    let conversation = after(&ran(&run).0, "--session-id").unwrap();
    std::fs::remove_file(run.join("out").join("env")).unwrap();
    let fixture = fixture.restart(cx, |_| {}).await;
    cx.run_until_parked();
    assert_eq!(super::thread(&id, cx).await.status, ThreadStatus::Idle);
    wake_shown(&id, cx).await.unwrap();
    wait_for_status(&id, ThreadStatus::Active, cx).await;
    assert!(super::pid_of(&id, cx).is_some());
    assert_eq!(after(&ran(&run).0, "--resume"), Some(conversation));
    drop(fixture);
}

#[cfg(unix)]
#[kg_test]
async fn a_killed_open_keeps_resting_threads_for_the_next_open(cx: &mut TestAppContext) {
    let fixture = Fixture::new(cx).await;
    let (first, _first_reap) = started(&fixture, super::program(), cx).await;
    cx.executor()
        .advance_clock(std::time::Duration::from_secs(1));
    let (second, _second_reap) = started(&fixture, super::program(), cx).await;
    let Fixture {
        dir,
        project,
        workspace,
    } = fixture;
    crate::workspace::test_support::reset();
    drop(workspace);
    cx.run_until_parked();
    let (release, held) = async_channel::bounded(1);
    let workspace = open_at(&dir, cx, move |workspace| {
        workspace.holds.insert(crate::workspace::Hold::Start, held);
    })
    .await
    .unwrap();
    cx.run_until_parked();
    for id in [&first, &second] {
        assert_eq!(super::thread(id, cx).await.status, ThreadStatus::Idle);
        assert!(super::pid_of(id, cx).is_none());
    }
    let store = kg_store::Store::open(dir.path().join("kagan.sqlite3")).unwrap();
    let saved = resume_threads(&store).unwrap();
    assert!(
        saved.contains(&first) && saved.contains(&second),
        "{saved:?}"
    );
    drop(workspace);
    crate::workspace::test_support::reset();
    cx.run_until_parked();
    let workspace = open_at(&dir, cx, |_| {}).await.unwrap();
    for id in [&first, &second] {
        assert_eq!(super::thread(id, cx).await.status, ThreadStatus::Idle);
    }
    drop(release);
    drop(Fixture {
        dir,
        project,
        workspace,
    });
}

#[cfg(unix)]
#[kg_test]
async fn a_line_that_picks_its_conversation_gets_none_from_kagan(cx: &mut TestAppContext) {
    let fixture = Fixture::new(cx).await;
    let lines = [
        ("claude", "--resume=abc"),
        ("claude", "-c"),
        ("claude", "-r abc"),
        ("claude", "-p hi"),
        ("codex", "resume --last"),
        ("codex", "fork --last"),
        ("opencode", "--session abc"),
        ("pi", "--continue"),
        ("kimi", "--session abc"),
    ];
    for (number, (agent, rest)) in lines.into_iter().enumerate() {
        let run = fixture.dir.path().join(format!("run-{number}"));
        let program = fake_agent(&run, agent);
        let (id, _reap) = started(&fixture, &format!("{} {rest}", program.display()), cx).await;
        let (first, _) = ran(&run);
        stop_and_wait(&id, cx).await;
        let again = start_again(&id, &run, cx).await;
        for args in [&first, &again] {
            assert!(after(args, "--session-id").is_none(), "{rest}: {args:?}");
            assert!(
                after(args, "--new-session-id").is_none(),
                "{rest}: {args:?}"
            );
            assert!(args.ends_with(&person(rest)), "{rest}: {args:?}");
            if agent == "opencode" {
                assert_eq!(args, &person(rest), "{rest}: {args:?}");
            }
        }
        assert!(notices(&id, cx).await.is_empty(), "{rest}");
    }
}

#[cfg(unix)]
fn person(rest: &str) -> Vec<String> {
    rest.split(' ').map(str::to_owned).collect()
}

#[cfg(unix)]
fn remembered(fixture: &Fixture, id: &ThreadId) -> Option<String> {
    kg_store::Store::open(fixture.dir.path().join("kagan.sqlite3"))
        .unwrap()
        .conversation(id)
        .unwrap()
        .map(|conversation| conversation.to_string())
}

#[cfg(unix)]
#[kg_test]
async fn an_opencode_session_passes_the_ses_prefix_on_every_start(cx: &mut TestAppContext) {
    let fixture = Fixture::new(cx).await;
    let run = fixture.dir.path().join("opencode-ses");
    let program = fake_agent(&run, "opencode");
    let (id, _reap) = started(&fixture, &program.display().to_string(), cx).await;
    let session = after(&ran(&run).0, "--session").expect("a session id");
    let stored = session
        .strip_prefix("ses_")
        .expect("the ses_ prefix")
        .to_owned();
    assert_eq!(remembered(&fixture, &id), Some(stored));
    stop_and_wait(&id, cx).await;
    let again = start_again(&id, &run, cx).await;
    assert_eq!(after(&again, "--session"), Some(session));
    assert!(notices(&id, cx).await.is_empty());
}

#[cfg(unix)]
#[kg_test]
async fn start_again_keeps_the_opencode_and_pi_session_it_named(cx: &mut TestAppContext) {
    let fixture = Fixture::new(cx).await;
    let open = fixture.dir.path().join("opencode-run");
    let program = fake_agent(&open, "opencode");
    let (open_id, _reap) = started(&fixture, &program.display().to_string(), cx).await;
    let open_session = after(&ran(&open).0, "--session").unwrap();
    stop_and_wait(&open_id, cx).await;
    assert_eq!(
        after(&start_again(&open_id, &open, cx).await, "--session"),
        Some(open_session.clone())
    );

    let pi = fixture.dir.path().join("pi-run");
    let program = fake_agent(&pi, "pi");
    let (pi_id, _reap) = started(&fixture, &program.display().to_string(), cx).await;
    let pi_session = after(&ran(&pi).0, "--session-id").unwrap();
    stop_and_wait(&pi_id, cx).await;
    assert_eq!(
        after(&start_again(&pi_id, &pi, cx).await, "--session-id"),
        Some(pi_session.clone())
    );

    std::fs::remove_file(open.join("out").join("env")).unwrap();
    std::fs::remove_file(pi.join("out").join("env")).unwrap();
    let fixture = fixture.restart(cx, |_| {}).await;
    cx.run_until_parked();
    for id in [&open_id, &pi_id] {
        wake_shown(id, cx).await.unwrap();
        wait_for_status(id, ThreadStatus::Active, cx).await;
    }
    assert_eq!(after(&ran(&open).0, "--session"), Some(open_session));
    assert_eq!(after(&ran(&pi).0, "--session-id"), Some(pi_session));
    drop(fixture);
}

#[cfg(unix)]
#[kg_test]
async fn start_again_on_codex_and_kimi_starts_fresh_with_a_notice(cx: &mut TestAppContext) {
    for (agent, label) in [("codex", "Codex"), ("kimi", "Kimi")] {
        let fixture = Fixture::new(cx).await;
        let run = fixture.dir.path().join(format!("{agent}-run"));
        let program = fake_agent(&run, agent);
        let (id, _reap) = started(&fixture, &program.display().to_string(), cx).await;
        ran(&run);
        stop_and_wait(&id, cx).await;
        let again = start_again(&id, &run, cx).await;
        assert!(
            !again
                .iter()
                .any(|arg| arg == "resume" || arg == "--session")
        );
        assert!(
            notices(&id, cx)
                .await
                .iter()
                .any(|text| text.contains(&format!("could not tell which {label} conversation"))),
            "{agent}"
        );
    }
}

fn left_to_resume(fixture: &Fixture) -> std::collections::BTreeSet<ThreadId> {
    let store = kg_store::Store::open(fixture.dir.path().join("kagan.sqlite3")).unwrap();
    resume_threads(&store).unwrap()
}

#[test]
fn a_resume_list_reads_back_what_was_set_and_remembered() {
    let dir = tempfile::tempdir().unwrap();
    let store = kg_store::Store::open(dir.path().join("kagan.sqlite3")).unwrap();
    let project = ProjectId("prj_resume".into());
    store
        .put_project(&Project {
            id: project.clone(),
            kind: ProjectKind::Standard,
            name: "Resume".into(),
            path: dir.path().to_path_buf(),
            git_remote_url: None,
            sort: 0,
            program: None,
        })
        .unwrap();
    let a = ThreadId("thr_a".into());
    let b = ThreadId("thr_b".into());
    for id in ["thr_a", "thr_b"] {
        store
            .put_thread(&super::idle_thread(id, project.clone()))
            .unwrap();
    }
    assert!(resume_threads(&store).unwrap().is_empty());
    set_resume_threads(&store, &std::collections::BTreeSet::from([a.clone()])).unwrap();
    assert_eq!(
        resume_threads(&store).unwrap(),
        std::collections::BTreeSet::from([a.clone()])
    );
    remember_resume(&store, std::slice::from_ref(&b)).unwrap();
    assert_eq!(
        resume_threads(&store).unwrap(),
        std::collections::BTreeSet::from([a, b])
    );
}

#[kg_test]
async fn a_remembered_thread_that_cannot_resume_is_forgotten_at_open(cx: &mut TestAppContext) {
    let fixture = Fixture::new(cx).await;
    let gone = ThreadId("thr_gone".into());
    let fixture = fixture
        .restart(cx, |store| {
            set_resume_threads(store, &std::collections::BTreeSet::from([gone.clone()])).unwrap();
        })
        .await;
    cx.run_until_parked();
    assert!(left_to_resume(&fixture).is_empty());
}

#[cfg(unix)]
#[kg_test]
async fn an_idle_thread_whose_folder_is_gone_stays_idle_when_it_cannot_resume(
    cx: &mut TestAppContext,
) {
    let fixture = Fixture::new(cx).await;
    let (id, _reap) = started(&fixture, "/bin/sh", cx).await;
    stop_and_wait(&id, cx).await;
    let environment = super::thread(&id, cx).await.environment_id.unwrap();
    let fixture = fixture
        .restart(cx, |store| {
            set_resume_threads(store, &std::collections::BTreeSet::from([id.clone()])).unwrap();
            let mut folder = store.environment(&environment).unwrap().unwrap();
            folder.status = EnvironmentStatus::Error;
            store.put_environment(&folder).unwrap();
        })
        .await;
    cx.run_until_parked();
    assert_eq!(super::thread(&id, cx).await.status, ThreadStatus::Idle);
    assert!(left_to_resume(&fixture).is_empty());
}

#[cfg(unix)]
#[kg_test]
async fn a_codex_or_kimi_line_that_picks_its_conversation_keeps_no_file_of_kagan(
    cx: &mut TestAppContext,
) {
    for (agent, rest) in [("codex", "resume --last"), ("kimi", "--session abc")] {
        let fixture = Fixture::new(cx).await;
        let run = fixture.dir.path().join(format!("{agent}-picked"));
        let program = fake_agent(&run, agent);
        let (id, _reap) = started(&fixture, &format!("{} {rest}", program.display()), cx).await;
        ran(&run);
        let store = kg_store::Store::open(fixture.dir.path().join("kagan.sqlite3")).unwrap();
        assert!(store.conversation(&id).unwrap().is_none(), "{agent}");
    }
}

#[cfg(unix)]
#[kg_test]
async fn a_first_start_of_opencode_says_nothing_about_a_conversation(cx: &mut TestAppContext) {
    let fixture = Fixture::new(cx).await;
    let run = fixture.dir.path().join("opencode-first");
    let program = fake_agent(&run, "opencode");
    let (id, _reap) = started(&fixture, &program.display().to_string(), cx).await;
    ran(&run);
    assert!(notices(&id, cx).await.is_empty());
}
