use crate::tests::test_support::TestAppContext;
use crate::tests::test_support::kg_test;
use kg_domain::{NotifyLevel, NotifyReason, ProjectId, ThreadId, ThreadNotify};

use super::{Fixture, idle_thread};
use crate::{Attention, WorkspaceEvent, attention};

fn thread(id: &str, notify: ThreadNotify) -> kg_domain::Thread {
    let mut thread = idle_thread(id, ProjectId("project".into()));
    thread.title = "Fix tests".into();
    thread.notify = notify;
    thread
}

#[test]
fn notice_notifications_follow_the_thread_and_global_levels() {
    let id = ThreadId("thr_notice".into());
    let event = WorkspaceEvent::Notice(id.clone(), NotifyReason::TurnEnded);
    let default = thread("thr_notice", ThreadNotify::Default);
    assert_eq!(
        attention(&event, Some(&default), NotifyLevel::All),
        Some(Attention::Thread {
            thread_id: id.clone(),
            title: "Fix tests".into(),
            reason: NotifyReason::TurnEnded,
        })
    );
    assert_eq!(attention(&event, Some(&default), NotifyLevel::Asks), None);
    assert_eq!(attention(&event, Some(&default), NotifyLevel::Off), None);
    let all = thread("thr_notice", ThreadNotify::All);
    assert!(attention(&event, Some(&all), NotifyLevel::Off).is_some());
    let asks = thread("thr_notice", ThreadNotify::Asks);
    assert_eq!(attention(&event, Some(&asks), NotifyLevel::All), None);
    let asked = WorkspaceEvent::Notice(id.clone(), NotifyReason::Asked);
    assert!(attention(&asked, Some(&asks), NotifyLevel::Asks).is_some());
    let muted = thread("thr_notice", ThreadNotify::Muted);
    assert_eq!(attention(&asked, Some(&muted), NotifyLevel::All), None);
    assert_eq!(attention(&event, None, NotifyLevel::All), None);
    let other = thread("thr_other", ThreadNotify::Default);
    assert_eq!(attention(&event, Some(&other), NotifyLevel::All), None);
}

#[test]
fn only_notices_and_paused_automations_warrant_attention() {
    let id = ThreadId("thr_quiet".into());
    let record = thread("thr_quiet", ThreadNotify::All);
    for event in [
        WorkspaceEvent::Waiting(id.clone()),
        WorkspaceEvent::Finished(id.clone()),
        WorkspaceEvent::Queue(id),
        WorkspaceEvent::Changed,
    ] {
        assert_eq!(attention(&event, Some(&record), NotifyLevel::All), None);
    }
    assert_eq!(
        attention(
            &WorkspaceEvent::AutomationPaused("nightly".into(), "3 runs failed in a row".into()),
            None,
            NotifyLevel::Off,
        ),
        Some(Attention::AutomationPaused {
            name: "nightly".into(),
            reason: "3 runs failed in a row".into(),
        })
    );
}

#[kg_test]
async fn a_workspace_event_attention_reads_the_thread_and_global_level(cx: &mut TestAppContext) {
    let fixture = Fixture::new(cx).await;
    let id = ThreadId("thr_attention".into());
    fixture.workspace.update(cx, |workspace, _| {
        workspace.threads.insert(
            id.clone(),
            crate::Thread::new(thread("thr_attention", ThreadNotify::Asks)),
        );
    });
    let event = WorkspaceEvent::Notice(id.clone(), NotifyReason::Asked);
    let attention = fixture
        .workspace
        .handle()
        .attention(&event)
        .await
        .unwrap()
        .expect("the default level posts asks");
    assert_eq!(
        attention,
        Attention::Thread {
            thread_id: id,
            title: "Fix tests".into(),
            reason: NotifyReason::Asked,
        }
    );
    let event = WorkspaceEvent::Notice(ThreadId("thr_attention".into()), NotifyReason::TurnEnded);
    assert_eq!(
        fixture.workspace.handle().attention(&event).await.unwrap(),
        None
    );
}
