use kg_domain::{
    ApprovalDetail, InteractionOption, PendingInteraction, PendingInteractionId, Timestamp,
};

use super::{id, store, thread};

#[test]
fn pending_interactions() {
    let store = store();
    store.put_thread(&thread("thr_1", 1)).unwrap();
    let interaction = PendingInteraction {
        id: PendingInteractionId("pi_1".into()),
        thread_id: id("thr_1"),
        title: "Allow edit of src/lib.rs?".into(),
        options: vec![
            InteractionOption {
                id: "allow".into(),
                label: "Allow".into(),
                description: None,
                role: None,
            },
            InteractionOption {
                id: "reject".into(),
                label: "Reject".into(),
                description: None,
                role: None,
            },
        ],
        fields: None,
        detail: Some(ApprovalDetail {
            source: Some("From the folder you picked.".into()),
            path: Some("/home/me/plugins/demo".into()),
            powers: vec!["runs its own code".into(), "reads its own files".into()],
            caution: Some("It can reach the network.".into()),
            command: None,
        }),
        other: true,
        created_at: Timestamp(3),
    };
    store.put_pending_interaction(&interaction).unwrap();
    assert_eq!(
        store.pending_interactions(&id("thr_1")).unwrap(),
        std::slice::from_ref(&interaction)
    );
    store.delete_pending_interaction(&interaction.id).unwrap();
    assert!(store.pending_interactions(&id("thr_1")).unwrap().is_empty());
}

#[test]
fn active_pending_interactions_excludes_archived_and_matches_project_id() {
    let store = store();
    let active = thread("thr_active", 1);
    let mut archived = thread("thr_archived", 2);
    archived.archived_at = Some(Timestamp(10));
    store.put_thread(&active).unwrap();
    store.put_thread(&archived).unwrap();

    assert_eq!(
        store.thread_project_id(&active.id).unwrap(),
        Some(active.project_id.clone())
    );
    assert_eq!(store.thread_project_id(&id("thr_missing")).unwrap(), None);

    let make = |pid: &str, tid: &str, at: i64| PendingInteraction {
        id: PendingInteractionId(pid.into()),
        thread_id: id(tid),
        title: pid.into(),
        options: vec![InteractionOption {
            id: "yes".into(),
            label: "Yes".into(),
            description: None,
            role: None,
        }],
        fields: None,
        detail: None,
        other: false,
        created_at: Timestamp(at),
    };
    let live = make("pi_live", "thr_active", 5);
    let hidden = make("pi_hidden", "thr_archived", 6);
    store.put_pending_interaction(&live).unwrap();
    store.put_pending_interaction(&hidden).unwrap();

    assert_eq!(store.active_pending_interactions().unwrap(), vec![live]);
}
