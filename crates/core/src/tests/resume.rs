#[cfg(unix)]
use std::path::{Path, PathBuf};

use gpui::TestAppContext;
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
fn claude_config(fixture: &Fixture, cx: &mut TestAppContext) -> PathBuf {
    cx.read(|cx| fixture.workspace.read(cx).homes["CLAUDE_CONFIG_DIR"].clone())
}

/// What Claude Code leaves once something was said in the conversation.
#[cfg(unix)]
fn said(config: &Path, conversation: &str) {
    let folder = config.join("projects").join("-some-folder");
    std::fs::create_dir_all(&folder).unwrap();
    std::fs::write(folder.join(format!("{conversation}.jsonl")), "{}\n").unwrap();
}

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
#[gpui::test]
async fn start_again_resumes_the_conversation_the_first_start_named(cx: &mut TestAppContext) {
    let fixture = Fixture::new(cx).await;
    let config = claude_config(&fixture, cx);
    let run = fixture.dir.path().join("claude-run");
    let (id, _reap) = started(&fixture, &claude_line(&run), cx).await;
    let (first, _) = ran(&run);
    let conversation = after(&first, "--session-id").expect("a conversation id");
    assert!(after(&first, "--resume").is_none(), "{first:?}");
    said(&config, &conversation);
    stop_and_wait(&id, cx).await;
    let again = start_again(&id, &run, cx).await;
    assert_eq!(after(&again, "--resume"), Some(conversation), "{again:?}");
    assert!(after(&again, "--session-id").is_none(), "{again:?}");
    assert_eq!(again.last().map(String::as_str), Some("--person-arg"));
    assert!(notices(&id, cx).await.is_empty());
}

#[cfg(unix)]
#[gpui::test]
async fn start_again_begins_a_new_conversation_when_the_last_one_is_gone(cx: &mut TestAppContext) {
    let fixture = Fixture::new(cx).await;
    let config = claude_config(&fixture, cx);
    let run = fixture.dir.path().join("claude-run");
    let (id, _reap) = started(&fixture, &claude_line(&run), cx).await;
    let lost = after(&ran(&run).0, "--session-id").unwrap();
    stop_and_wait(&id, cx).await;
    let again = start_again(&id, &run, cx).await;
    assert!(after(&again, "--resume").is_none(), "{again:?}");
    let fresh = after(&again, "--session-id").unwrap();
    assert_ne!(fresh, lost);
    assert!(
        notices(&id, cx)
            .await
            .iter()
            .any(|text| text.contains("could not find the agent's last conversation")),
    );
    said(&config, &fresh);
    stop_and_wait(&id, cx).await;
    let third = start_again(&id, &run, cx).await;
    assert_eq!(after(&third, "--resume"), Some(fresh));
}

#[cfg(unix)]
#[gpui::test]
async fn a_thread_without_a_saved_conversation_starts_a_new_one_and_says_so(
    cx: &mut TestAppContext,
) {
    let fixture = Fixture::new(cx).await;
    claude_config(&fixture, cx);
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
#[gpui::test]
async fn threads_in_one_folder_resume_their_own_conversations(cx: &mut TestAppContext) {
    let fixture = Fixture::new(cx).await;
    let config = claude_config(&fixture, cx);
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
    said(&config, &first_conversation);
    said(&config, &second_conversation);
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
#[gpui::test]
async fn agent_integration_off_adds_no_conversation_on_start_again(cx: &mut TestAppContext) {
    let fixture = Fixture::new(cx).await;
    let config = claude_config(&fixture, cx);
    let run = fixture.dir.path().join("claude-run");
    let (id, _reap) = started(&fixture, &claude_line(&run), cx).await;
    said(&config, &after(&ran(&run).0, "--session-id").unwrap());
    stop_and_wait(&id, cx).await;
    integration(false, cx).await;
    assert_eq!(start_again(&id, &run, cx).await, vec!["--person-arg"]);
}

#[cfg(unix)]
#[gpui::test]
async fn a_restart_resumes_the_conversation_without_start_again(cx: &mut TestAppContext) {
    let fixture = Fixture::new(cx).await;
    let config = claude_config(&fixture, cx);
    let run = fixture.dir.path().join("claude-run");
    let (id, _reap) = started(&fixture, &claude_line(&run), cx).await;
    let conversation = after(&ran(&run).0, "--session-id").unwrap();
    said(&config, &conversation);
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
#[gpui::test]
async fn a_restart_resumes_the_codex_conversation_without_start_again(cx: &mut TestAppContext) {
    let fixture = Fixture::new(cx).await;
    let home = fixture.dir.path().join("codex-home");
    let run = fixture.dir.path().join("codex-run");
    let program = fake_agent(&run, "codex");
    let (id, _reap) = started(&fixture, &program.display().to_string(), cx).await;
    ran(&run);
    let conversation = began(&home, fixture.dir.path(), later());
    std::fs::remove_file(run.join("out").join("env")).unwrap();
    let fixture = fixture.restart(cx, |_| {}).await;
    cx.run_until_parked();
    assert_eq!(super::thread(&id, cx).await.status, ThreadStatus::Idle);
    wake_shown(&id, cx).await.unwrap();
    wait_for_status(&id, ThreadStatus::Active, cx).await;
    assert!(super::pid_of(&id, cx).is_some());
    let args = ran(&run).0;
    assert!(
        args.ends_with(&["resume".to_owned(), conversation]),
        "{args:?}"
    );
    drop(fixture);
}

#[cfg(unix)]
#[gpui::test]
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
    crate::workspace::compat::reset();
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
    crate::workspace::compat::reset();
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
#[gpui::test]
async fn a_line_that_picks_its_conversation_gets_none_from_kagan(cx: &mut TestAppContext) {
    let fixture = Fixture::new(cx).await;
    claude_config(&fixture, cx);
    codex_home(&fixture, cx);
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
            if !rest.contains("--new-session-id") {
                assert!(
                    after(args, "--new-session-id").is_none(),
                    "{rest}: {args:?}"
                );
            }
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
fn codex_home(fixture: &Fixture, cx: &mut TestAppContext) -> PathBuf {
    cx.read(|cx| fixture.workspace.read(cx).homes["CODEX_HOME"].clone())
}

/// What Codex writes when a conversation begins: its first line names the folder and the UTC start.
#[cfg(unix)]
fn began(home: &Path, folder: &Path, at: jiff::Timestamp) -> String {
    let conversation = Conversation::fresh().to_string();
    let day = home
        .join("sessions")
        .join(at.strftime("%Y").to_string())
        .join(at.strftime("%m").to_string())
        .join(at.strftime("%d").to_string());
    std::fs::create_dir_all(&day).unwrap();
    let line = json!({
        "timestamp": format!("{at:.3}"),
        "type": "session_meta",
        "payload": {
            "id": conversation,
            "cwd": folder,
            "timestamp": format!("{at:.3}"),
        },
    });
    std::fs::write(
        day.join(format!("rollout-2026-01-01T00-00-00-{conversation}.jsonl")),
        format!("{line}\n{{}}\n"),
    )
    .unwrap();
    conversation
}

#[cfg(unix)]
fn later() -> jiff::Timestamp {
    jiff::Timestamp::now() + jiff::SignedDuration::from_hours(1)
}

#[cfg(unix)]
async fn codex_thread(
    fixture: &Fixture,
    cx: &mut TestAppContext,
) -> (ThreadId, PathBuf, super::Reap) {
    let run = fixture.dir.path().join("codex-run");
    let program = fake_agent(&run, "codex");
    let (id, reap) = started(fixture, &program.display().to_string(), cx).await;
    ran(&run);
    stop_and_wait(&id, cx).await;
    (id, run, reap)
}

#[cfg(unix)]
#[gpui::test]
async fn start_again_resumes_the_one_codex_conversation_begun_in_its_folder(
    cx: &mut TestAppContext,
) {
    let fixture = Fixture::new(cx).await;
    let home = codex_home(&fixture, cx);
    let (id, run, _reap) = codex_thread(&fixture, cx).await;
    began(
        &home,
        fixture.dir.path(),
        later() - jiff::SignedDuration::from_hours(24),
    );
    began(&home, &fixture.dir.path().join("elsewhere"), later());
    std::fs::create_dir_all(fixture.dir.path().join("elsewhere")).unwrap();
    let conversation = began(&home, fixture.dir.path(), later());
    let again = start_again(&id, &run, cx).await;
    assert!(
        again.ends_with(&["resume".to_owned(), conversation.clone()]),
        "{again:?}"
    );
    assert!(notices(&id, cx).await.is_empty());
    let next = began(&home, fixture.dir.path(), later());
    stop_and_wait(&id, cx).await;
    let third = start_again(&id, &run, cx).await;
    assert!(
        third.ends_with(&["resume".to_owned(), conversation.clone()]),
        "{third:?}"
    );
    forget(&home, &conversation);
    stop_and_wait(&id, cx).await;
    let fourth = start_again(&id, &run, cx).await;
    assert!(!fourth.contains(&conversation), "{fourth:?}");
    assert!(fourth.ends_with(&["resume".to_owned(), next]), "{fourth:?}");
}

#[cfg(unix)]
fn forget(home: &Path, conversation: &str) {
    let end = format!("-{conversation}.jsonl");
    let mut folders = vec![home.join("sessions")];
    while let Some(folder) = folders.pop() {
        for entry in std::fs::read_dir(folder).unwrap() {
            let path = entry.unwrap().path();
            if path.is_dir() {
                folders.push(path);
            } else if path.to_string_lossy().ends_with(&end) {
                std::fs::remove_file(path).unwrap();
                return;
            }
        }
    }
    panic!("no file for {conversation}");
}

#[cfg(unix)]
#[gpui::test]
async fn start_again_on_codex_starts_a_new_conversation_when_none_or_two_match(
    cx: &mut TestAppContext,
) {
    let fixture = Fixture::new(cx).await;
    let home = codex_home(&fixture, cx);
    let (id, run, _reap) = codex_thread(&fixture, cx).await;
    for _ in 0..2 {
        let again = start_again(&id, &run, cx).await;
        assert!(!again.iter().any(|arg| arg == "resume"), "{again:?}");
        stop_and_wait(&id, cx).await;
        began(&home, fixture.dir.path(), later());
        began(&home, fixture.dir.path(), later());
    }
    let notices = notices(&id, cx).await;
    assert!(
        notices
            .iter()
            .all(|text| text.contains("could not tell which Codex conversation")),
        "{notices:?}"
    );
    assert_eq!(notices.len(), 2);
}

#[cfg(unix)]
fn kimi_home(fixture: &Fixture, cx: &mut TestAppContext) -> PathBuf {
    cx.read(|cx| fixture.workspace.read(cx).homes["KIMI_CODE_HOME"].clone())
}

#[cfg(unix)]
fn kimi_session(home: &Path, folder: &Path) -> String {
    let conversation = Conversation::fresh().to_string();
    let dir = home
        .join("sessions")
        .join("wd")
        .join(format!("session_{conversation}"));
    std::fs::create_dir_all(&dir).unwrap();
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_millis();
    let state = json!({
        "id": format!("session_{conversation}"),
        "cwd": folder,
        "createdAt": i64::try_from(now).unwrap() + 3_600_000,
    });
    std::fs::write(dir.join("state.json"), format!("{state}\n")).unwrap();
    conversation
}

#[cfg(unix)]
#[gpui::test]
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
#[gpui::test]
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
#[gpui::test]
async fn start_again_resumes_the_one_kimi_conversation_in_its_folder(cx: &mut TestAppContext) {
    let fixture = Fixture::new(cx).await;
    let home = kimi_home(&fixture, cx);
    let run = fixture.dir.path().join("kimi-run");
    let program = fake_agent(&run, "kimi");
    let (id, _reap) = started(&fixture, &program.display().to_string(), cx).await;
    ran(&run);
    let conversation = kimi_session(&home, fixture.dir.path());
    stop_and_wait(&id, cx).await;
    let again = start_again(&id, &run, cx).await;
    assert!(
        again.ends_with(&["--session".to_owned(), format!("session_{conversation}")]),
        "{again:?}"
    );
    assert!(notices(&id, cx).await.is_empty());
    assert_eq!(remembered(&fixture, &id), Some(conversation.clone()));

    std::fs::remove_file(run.join("out").join("env")).unwrap();
    let fixture = fixture.restart(cx, |_| {}).await;
    cx.run_until_parked();
    assert_eq!(super::thread(&id, cx).await.status, ThreadStatus::Idle);
    wake_shown(&id, cx).await.unwrap();
    wait_for_status(&id, ThreadStatus::Active, cx).await;
    assert_eq!(
        after(&ran(&run).0, "--session"),
        Some(format!("session_{conversation}"))
    );
    drop(fixture);
}

#[cfg(unix)]
#[gpui::test]
async fn start_again_on_kimi_starts_a_new_conversation_when_two_match(cx: &mut TestAppContext) {
    let fixture = Fixture::new(cx).await;
    let home = kimi_home(&fixture, cx);
    let run = fixture.dir.path().join("kimi-two");
    let program = fake_agent(&run, "kimi");
    let (id, _reap) = started(&fixture, &program.display().to_string(), cx).await;
    ran(&run);
    kimi_session(&home, fixture.dir.path());
    kimi_session(&home, fixture.dir.path());
    stop_and_wait(&id, cx).await;
    let again = start_again(&id, &run, cx).await;
    assert!(after(&again, "--session").is_none(), "{again:?}");
    assert!(
        notices(&id, cx)
            .await
            .iter()
            .any(|text| text.contains("could not tell which Kimi conversation"))
    );
}

#[cfg(unix)]
#[gpui::test]
async fn a_kimi_conversation_is_kept_once_its_file_appears(cx: &mut TestAppContext) {
    let fixture = Fixture::new(cx).await;
    let home = kimi_home(&fixture, cx);
    let run = fixture.dir.path().join("kimi-keep");
    let program = fake_agent(&run, "kimi");
    let (id, _reap) = started(&fixture, &program.display().to_string(), cx).await;
    ran(&run);
    let conversation = kimi_session(&home, fixture.dir.path());
    cx.executor()
        .advance_clock(std::time::Duration::from_secs(1));
    cx.run_until_parked();
    let store = kg_store::Store::open(fixture.dir.path().join("kagan.sqlite3")).unwrap();
    assert_eq!(
        store.conversation(&id).unwrap().unwrap().to_string(),
        conversation
    );
    let other = kimi_session(&home, fixture.dir.path());
    cx.executor()
        .advance_clock(std::time::Duration::from_secs(1));
    cx.run_until_parked();
    stop_and_wait(&id, cx).await;
    let again = start_again(&id, &run, cx).await;
    assert!(
        again.ends_with(&["--session".to_owned(), format!("session_{conversation}")]),
        "{again:?}"
    );
    assert!(!again.iter().any(|arg| arg.contains(&other)));
}

#[cfg(unix)]
#[gpui::test]
async fn a_codex_conversation_is_kept_once_its_file_appears(cx: &mut TestAppContext) {
    let fixture = Fixture::new(cx).await;
    let home = codex_home(&fixture, cx);
    let run = fixture.dir.path().join("codex-keep");
    let program = fake_agent(&run, "codex");
    let (id, _reap) = started(&fixture, &program.display().to_string(), cx).await;
    ran(&run);
    let conversation = began(&home, fixture.dir.path(), later());
    cx.executor()
        .advance_clock(std::time::Duration::from_secs(1));
    cx.run_until_parked();
    let store = kg_store::Store::open(fixture.dir.path().join("kagan.sqlite3")).unwrap();
    assert_eq!(
        store.conversation(&id).unwrap().unwrap().to_string(),
        conversation
    );
    let other = began(&home, fixture.dir.path(), later());
    cx.executor()
        .advance_clock(std::time::Duration::from_secs(1));
    cx.run_until_parked();
    stop_and_wait(&id, cx).await;
    let again = start_again(&id, &run, cx).await;
    assert!(
        again.ends_with(&["resume".to_owned(), conversation]),
        "{again:?}"
    );
    assert!(!again.iter().any(|arg| arg == &other));
}

#[cfg(unix)]
fn tick(cx: &mut TestAppContext) {
    cx.executor()
        .advance_clock(std::time::Duration::from_secs(1));
    cx.run_until_parked();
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
#[gpui::test]
async fn a_kimi_file_that_appears_after_an_empty_look_is_saved(cx: &mut TestAppContext) {
    let fixture = Fixture::new(cx).await;
    let home = kimi_home(&fixture, cx);
    let run = fixture.dir.path().join("kimi-later");
    let program = fake_agent(&run, "kimi");
    let (id, _reap) = started(&fixture, &program.display().to_string(), cx).await;
    ran(&run);
    tick(cx);
    assert_eq!(remembered(&fixture, &id), None);
    let conversation = kimi_session(&home, fixture.dir.path());
    tick(cx);
    assert_eq!(remembered(&fixture, &id), Some(conversation));
}

#[cfg(unix)]
#[gpui::test]
async fn two_kimi_files_before_the_first_look_stay_unsaved(cx: &mut TestAppContext) {
    let fixture = Fixture::new(cx).await;
    let home = kimi_home(&fixture, cx);
    let run = fixture.dir.path().join("kimi-both");
    let program = fake_agent(&run, "kimi");
    let (id, _reap) = started(&fixture, &program.display().to_string(), cx).await;
    ran(&run);
    kimi_session(&home, fixture.dir.path());
    kimi_session(&home, fixture.dir.path());
    tick(cx);
    assert_eq!(remembered(&fixture, &id), None);
}

#[cfg(unix)]
#[gpui::test]
async fn two_kimi_threads_in_one_folder_keep_different_conversations(cx: &mut TestAppContext) {
    let fixture = Fixture::new(cx).await;
    let home = kimi_home(&fixture, cx);
    let one = fixture.dir.path().join("kimi-a");
    let two = fixture.dir.path().join("kimi-b");
    let first_program = fake_agent(&one, "kimi");
    let second_program = fake_agent(&two, "kimi");
    let (first, _one) = started(&fixture, &first_program.display().to_string(), cx).await;
    let (second, _two) = started(&fixture, &second_program.display().to_string(), cx).await;
    ran(&one);
    ran(&two);
    let earlier = kimi_session(&home, fixture.dir.path());
    tick(cx);
    let saved = [remembered(&fixture, &first), remembered(&fixture, &second)];
    assert_eq!(
        saved
            .iter()
            .filter(|id| id.as_deref() == Some(earlier.as_str()))
            .count(),
        1,
        "{saved:?}"
    );
    let later = kimi_session(&home, fixture.dir.path());
    tick(cx);
    let saved = [remembered(&fixture, &first), remembered(&fixture, &second)];
    assert!(saved.contains(&Some(earlier)), "{saved:?}");
    assert!(saved.contains(&Some(later)), "{saved:?}");
}

#[cfg(unix)]
#[gpui::test]
async fn a_lost_kimi_file_is_replaced_by_the_run_that_follows(cx: &mut TestAppContext) {
    let fixture = Fixture::new(cx).await;
    let home = kimi_home(&fixture, cx);
    let run = fixture.dir.path().join("kimi-lost");
    let program = fake_agent(&run, "kimi");
    let (id, _reap) = started(&fixture, &program.display().to_string(), cx).await;
    ran(&run);
    let conversation = kimi_session(&home, fixture.dir.path());
    tick(cx);
    assert_eq!(remembered(&fixture, &id), Some(conversation.clone()));
    stop_and_wait(&id, cx).await;
    std::fs::remove_dir_all(
        home.join("sessions")
            .join("wd")
            .join(format!("session_{conversation}")),
    )
    .unwrap();
    let again = start_again(&id, &run, cx).await;
    assert!(after(&again, "--session").is_none(), "{again:?}");
    let replacement = kimi_session(&home, fixture.dir.path());
    tick(cx);
    assert_eq!(remembered(&fixture, &id), Some(replacement.clone()));
    kimi_session(&home, fixture.dir.path());
    tick(cx);
    assert_eq!(remembered(&fixture, &id), Some(replacement));
}

#[cfg(unix)]
#[gpui::test]
async fn two_codex_threads_in_one_folder_keep_different_conversations(cx: &mut TestAppContext) {
    let fixture = Fixture::new(cx).await;
    let home = codex_home(&fixture, cx);
    let one = fixture.dir.path().join("codex-a");
    let two = fixture.dir.path().join("codex-b");
    let first_program = fake_agent(&one, "codex");
    let second_program = fake_agent(&two, "codex");
    let (first, _one) = started(&fixture, &first_program.display().to_string(), cx).await;
    let (second, _two) = started(&fixture, &second_program.display().to_string(), cx).await;
    ran(&one);
    ran(&two);
    let earlier = began(&home, fixture.dir.path(), later());
    tick(cx);
    let saved = [remembered(&fixture, &first), remembered(&fixture, &second)];
    assert_eq!(
        saved
            .iter()
            .filter(|id| id.as_deref() == Some(earlier.as_str()))
            .count(),
        1,
        "{saved:?}"
    );
    let later = began(&home, fixture.dir.path(), later());
    tick(cx);
    let saved = [remembered(&fixture, &first), remembered(&fixture, &second)];
    assert!(saved.contains(&Some(earlier)), "{saved:?}");
    assert!(saved.contains(&Some(later)), "{saved:?}");
}

#[cfg(unix)]
#[gpui::test]
async fn a_lost_codex_file_is_replaced_by_the_run_that_follows(cx: &mut TestAppContext) {
    let fixture = Fixture::new(cx).await;
    let home = codex_home(&fixture, cx);
    let run = fixture.dir.path().join("codex-lost");
    let program = fake_agent(&run, "codex");
    let (id, _reap) = started(&fixture, &program.display().to_string(), cx).await;
    ran(&run);
    let conversation = began(&home, fixture.dir.path(), later());
    tick(cx);
    assert_eq!(remembered(&fixture, &id), Some(conversation.clone()));
    stop_and_wait(&id, cx).await;
    forget(&home, &conversation);
    let again = start_again(&id, &run, cx).await;
    assert!(!again.contains(&conversation), "{again:?}");
    let replacement = began(&home, fixture.dir.path(), later());
    tick(cx);
    assert_eq!(remembered(&fixture, &id), Some(replacement.clone()));
    began(&home, fixture.dir.path(), later());
    tick(cx);
    assert_eq!(remembered(&fixture, &id), Some(replacement));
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

#[gpui::test]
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
#[gpui::test]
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
#[gpui::test]
async fn a_codex_line_that_picks_its_conversation_keeps_no_file_of_kagan(cx: &mut TestAppContext) {
    let fixture = Fixture::new(cx).await;
    let home = codex_home(&fixture, cx);
    let run = fixture.dir.path().join("codex-picked");
    let program = fake_agent(&run, "codex");
    let (id, _reap) = started(
        &fixture,
        &format!("{} resume --last", program.display()),
        cx,
    )
    .await;
    ran(&run);
    began(&home, fixture.dir.path(), later());
    tick(cx);
    let store = kg_store::Store::open(fixture.dir.path().join("kagan.sqlite3")).unwrap();
    assert!(store.conversation(&id).unwrap().is_none());
}

#[cfg(unix)]
#[gpui::test]
async fn a_kimi_line_that_picks_its_conversation_keeps_no_file_of_kagan(cx: &mut TestAppContext) {
    let fixture = Fixture::new(cx).await;
    let home = kimi_home(&fixture, cx);
    let run = fixture.dir.path().join("kimi-picked");
    let program = fake_agent(&run, "kimi");
    let (id, _reap) = started(
        &fixture,
        &format!("{} --session abc", program.display()),
        cx,
    )
    .await;
    ran(&run);
    kimi_session(&home, fixture.dir.path());
    tick(cx);
    let store = kg_store::Store::open(fixture.dir.path().join("kagan.sqlite3")).unwrap();
    assert!(store.conversation(&id).unwrap().is_none());
}

#[cfg(unix)]
#[gpui::test]
async fn start_again_on_kimi_ignores_a_conversation_begun_in_another_folder(
    cx: &mut TestAppContext,
) {
    let fixture = Fixture::new(cx).await;
    let home = kimi_home(&fixture, cx);
    let run = fixture.dir.path().join("kimi-elsewhere");
    let program = fake_agent(&run, "kimi");
    let (id, _reap) = started(&fixture, &program.display().to_string(), cx).await;
    ran(&run);
    let elsewhere = fixture.dir.path().join("elsewhere");
    std::fs::create_dir_all(&elsewhere).unwrap();
    kimi_session(&home, &elsewhere);
    stop_and_wait(&id, cx).await;
    let again = start_again(&id, &run, cx).await;
    assert!(after(&again, "--session").is_none(), "{again:?}");
}

#[cfg(unix)]
#[gpui::test]
async fn a_first_start_of_opencode_says_nothing_about_a_conversation(cx: &mut TestAppContext) {
    let fixture = Fixture::new(cx).await;
    let run = fixture.dir.path().join("opencode-first");
    let program = fake_agent(&run, "opencode");
    let (id, _reap) = started(&fixture, &program.display().to_string(), cx).await;
    ran(&run);
    assert!(notices(&id, cx).await.is_empty());
}
