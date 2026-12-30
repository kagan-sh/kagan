use crate::tests::test_support::{TestAppContext, kg_test};
use crate::{Thread, WorkspaceEvent};
use kg_domain::{NotifyReason, ProjectId, ThreadId, ThreadNotify};

use super::{Fixture, idle_thread};
use crate::Attention;

#[kg_test]
async fn a_workspace_event_attention_reads_the_thread_and_global_level(cx: &mut TestAppContext) {
    let fixture = Fixture::new(cx).await;
    let mut t = idle_thread("thr_attention", ProjectId("project".into()));
    t.title = "Fix tests".into();
    t.notify = ThreadNotify::Asks;
    let id = ThreadId("thr_attention".into());
    fixture.workspace.update(cx, |workspace, _| {
        workspace.threads.insert(id.clone(), Thread::new(t));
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
