use kg_domain::{
    InteractionOption, OpResult, PendingInteraction, PendingInteractionId, Thread, ThreadId,
    ThreadIndicator, ThreadMark, ThreadStatus, Timestamp,
};

fn thread() -> Thread {
    serde_json::from_value(serde_json::json!({
        "id": "thr_0", "projectId": "prj_1", "environmentId": null, "title": "T",
        "titleLocked": false, "provider": "sh", "link": "terminal", "status": "idle",
        "visibility": "visible", "parentThreadId": null, "lifecycleOwnerThreadId": null,
        "sectionId": null, "pinned": false, "lastReadAt": 1, "latestAttentionAt": 1,
        "mark": "none", "archivedAt": null, "createdAt": 0, "updatedAt": 0
    }))
    .unwrap()
}

#[test]
fn sidebar_threads_carry_the_host_indicator_and_label_in_precedence_order() {
    let specs = [
        (
            "needs",
            "needs you",
            (true, true, true),
            ThreadStatus::Error,
            ThreadMark::Done,
            None,
        ),
        (
            "failed",
            "failed",
            (true, false, false),
            ThreadStatus::Error,
            ThreadMark::None,
            None,
        ),
        (
            "working",
            "busy",
            (true, false, false),
            ThreadStatus::Active,
            ThreadMark::None,
            None,
        ),
        (
            "ended",
            "ended",
            (false, true, false),
            ThreadStatus::Idle,
            ThreadMark::Done,
            Some(1),
        ),
        (
            "unread",
            "done",
            (false, false, false),
            ThreadStatus::Idle,
            ThreadMark::Done,
            Some(1),
        ),
        (
            "idle",
            "idle",
            (false, false, false),
            ThreadStatus::Idle,
            ThreadMark::None,
            Some(1),
        ),
    ];
    let mut threads = Vec::new();
    for (index, (.., status, mark, read)) in specs.iter().enumerate() {
        let mut item = thread();
        item.id = kg_domain::ThreadId(format!("thr_{index}"));
        item.status = *status;
        item.mark = *mark;
        item.last_read_at = read.map(Timestamp);
        threads.push(item);
    }
    let sidebar = kg_domain::Sidebar {
        projects: vec![],
        sections: vec![],
        threads,
    };
    let view = super::PluginSidebar::new(&sidebar, |item| {
        let index = sidebar
            .threads
            .iter()
            .position(|thread| thread.id == item.id)
            .unwrap();
        let (busy, ended, asked) = specs[index].2;
        ThreadIndicator::of(item, kg_domain::ThreadActivity { busy, ended, asked })
    });
    let value = serde_json::to_value(view).unwrap();
    let rows = value["threads"].as_array().unwrap();
    for (row, (indicator, label, ..)) in rows.iter().zip(&specs) {
        assert_eq!(row["indicator"], *indicator);
        assert_eq!(row["indicatorLabel"], *label);
    }
}

#[test]
fn pending_interactions_expose_only_id_title_and_options() {
    let interaction = PendingInteraction {
        id: PendingInteractionId("int_1".into()),
        thread_id: ThreadId("thr_1".into()),
        title: "Ship it?".into(),
        options: vec![InteractionOption {
            id: "yes".into(),
            label: "Yes".into(),
            description: Some("Take it".into()),
            role: None,
        }],
        fields: Some(Vec::new()),
        detail: None,
        other: true,
        created_at: Timestamp(7),
    };
    let shown = super::shown(OpResult::Interactions(vec![interaction])).unwrap();
    assert_eq!(
        shown,
        serde_json::json!([{
            "id": "int_1",
            "title": "Ship it?",
            "options": [{
                "id": "yes",
                "label": "Yes",
                "description": "Take it",
            }],
        }])
    );
}
