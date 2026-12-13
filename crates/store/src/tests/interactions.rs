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
