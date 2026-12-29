use serde_json::{Value, json};

use kg_domain::{ThreadId, Timestamp};

use crate::{
    ApprovalReceipt, Capabilities, ClientFrame, ClientHello, DeviceId, DeviceScope, FrameResult,
    GridRowDiff, GridUpdate, HostEvent, HostFrame, HostId, NotificationEvent, PROTOCOL_VERSION,
    PreferenceDelta, StyledSpan, WorkspaceDelta, decode_line, encode_line,
};

fn sample_receipt() -> ApprovalReceipt {
    ApprovalReceipt {
        host_id: HostId::from_pubkey_bytes([1u8; 32]),
        handshake_hash: [2u8; 32],
        interaction_id: "i1".into(),
        action: "answer".into(),
        thread_id: String::new(),
        prompt_digest: [3u8; 32],
        option_id: "approve".into(),
        fields_digest: [4u8; 32],
        detail_digest: [6u8; 32],
        device_id: DeviceId::from_pubkey_bytes([5u8; 32]),
        signature: "00".repeat(64),
    }
}

fn roundtrip<T>(value: &T)
where
    T: serde::Serialize + serde::de::DeserializeOwned + PartialEq + std::fmt::Debug,
{
    let line = encode_line(value).expect("frame encodes");
    let decoded: T = decode_line(&line).expect("frame decodes");
    assert_eq!(&decoded, value);
}

#[test]
fn client_hello_capabilities_roundtrip_and_default() {
    let hello = ClientHello {
        protocol: PROTOCOL_VERSION,
        role: crate::ClientRole::Ui,
        token: Some("t".into()),
        client: "kg".into(),
        capabilities: Capabilities {
            compact_grid: true,
            ..Capabilities::default()
        },
    };
    roundtrip(&hello);
    let old: ClientHello =
        decode_line(r#"{"protocol":1,"role":"ui","token":null,"client":"kg"}"#).unwrap();
    assert_eq!(old.capabilities, Capabilities::default());
    let encoded = serde_json::to_value(&old).unwrap();
    assert_eq!(encoded["capabilities"], json!({}));
}

#[test]
fn grid_and_screen_dirty_carry_optional_terminal() {
    let grid = ClientFrame::Grid {
        id: 1,
        thread_id: ThreadId("t1".into()),
        terminal: Some(2),
    };
    roundtrip(&grid);
    assert_eq!(
        serde_json::to_value(&grid).unwrap(),
        json!({"type":"grid","payload":{"id":1,"thread_id":"t1","terminal":2}})
    );
    let old_grid: ClientFrame =
        decode_line(r#"{"type":"grid","payload":{"id":1,"thread_id":"t1"}}"#).unwrap();
    assert_eq!(
        old_grid,
        ClientFrame::Grid {
            id: 1,
            thread_id: ThreadId("t1".into()),
            terminal: None
        }
    );

    let dirty = HostEvent::ScreenDirty {
        thread_id: ThreadId("t1".into()),
        terminal: Some(3),
    };
    roundtrip(&dirty);
    assert_eq!(
        serde_json::to_value(&dirty).unwrap(),
        json!({"type":"screen_dirty","thread_id":"t1","terminal":3})
    );
    let old_dirty: HostEvent = decode_line(r#"{"type":"screen_dirty","thread_id":"t1"}"#).unwrap();
    assert_eq!(
        old_dirty,
        HostEvent::ScreenDirty {
            thread_id: ThreadId("t1".into()),
            terminal: None
        }
    );
    let encoded = serde_json::to_value(&HostEvent::ScreenDirty {
        thread_id: ThreadId("t1".into()),
        terminal: None,
    })
    .unwrap();
    assert!(encoded.get("terminal").is_none());
}

#[test]
fn ping_pong_and_pair_redeem_roundtrip() {
    roundtrip(&ClientFrame::Ping { seq: 9 });
    roundtrip(&HostFrame::Pong { seq: 9 });
    assert_eq!(
        serde_json::to_value(ClientFrame::Ping { seq: 9 }).unwrap(),
        json!({"type":"ping","payload":{"seq":9}})
    );
    assert_eq!(
        serde_json::to_value(HostFrame::Pong { seq: 9 }).unwrap(),
        json!({"type":"pong","payload":{"seq":9}})
    );
    let redeem = ClientFrame::PairRedeem {
        id: 4,
        ticket: "00ff".into(),
        device_id: "kgd1_x".into(),
        label: "phone".into(),
        signature: "ab".repeat(64),
    };
    roundtrip(&redeem);
    let start = ClientFrame::PairStart {
        id: 3,
        label: "phone".into(),
        advertise: Some("192.168.1.20:4312".into()),
        auto_confirm: true,
    };
    roundtrip(&start);
    let old_start: ClientFrame =
        decode_line(r#"{"type":"pair_start","payload":{"id":3,"label":"phone"}}"#).unwrap();
    assert_eq!(
        old_start,
        ClientFrame::PairStart {
            id: 3,
            label: "phone".into(),
            advertise: None,
            auto_confirm: false,
        }
    );
    assert!(
        serde_json::to_value(ClientFrame::PairStart {
            id: 3,
            label: "phone".into(),
            advertise: None,
            auto_confirm: false,
        })
        .unwrap()["payload"]
            .get("advertise")
            .is_none()
    );
    for scope in [
        DeviceScope::Viewer,
        DeviceScope::Operator,
        DeviceScope::Owner,
    ] {
        let redeemed = HostFrame::PairRedeemed {
            id: 4,
            host_id: "kg1_x".into(),
            device_id: "kgd1_x".into(),
            scope,
        };
        roundtrip(&redeemed);
    }
    assert_eq!(
        serde_json::to_value(DeviceScope::Operator).unwrap(),
        json!("operator")
    );
    assert_eq!(
        serde_json::from_value::<DeviceScope>(json!("owner")).unwrap(),
        DeviceScope::Owner
    );
    assert!(serde_json::from_value::<DeviceScope>(json!("admin")).is_err());
}

#[test]
fn approval_receipts_roundtrip_on_answers_and_setup() {
    let receipt = sample_receipt();
    let answer = ClientFrame::PersonAnswer {
        id: 1,
        target: crate::AnswerTarget::Standalone {
            interaction_id: kg_domain::PendingInteractionId("i1".into()),
        },
        option_id: "approve".into(),
        fields: std::collections::BTreeMap::new(),
        receipt: Some(receipt.clone()),
    };
    roundtrip(&answer);
    let setup = ClientFrame::ApproveSetup {
        id: 2,
        project_id: kg_domain::ProjectId("p1".into()),
        hash: "h".into(),
        run: true,
        receipt: Some(receipt),
    };
    roundtrip(&setup);
    let old_answer: ClientFrame = decode_line(
        r#"{"type":"person_answer","payload":{"id":1,"target":{"type":"standalone","interaction_id":"i1"},"option_id":"approve","fields":{}}}"#,
    )
    .unwrap();
    let ClientFrame::PersonAnswer { receipt, .. } = old_answer else {
        panic!("expected person_answer");
    };
    assert_eq!(receipt, None);
    let old_setup: ClientFrame = decode_line(
        r#"{"type":"approve_setup","payload":{"id":2,"project_id":"p1","hash":"h","run":false}}"#,
    )
    .unwrap();
    let ClientFrame::ApproveSetup { receipt, .. } = old_setup else {
        panic!("expected approve_setup");
    };
    assert_eq!(receipt, None);
    let encoded = serde_json::to_value(&ClientFrame::PairRedeem {
        id: 1,
        ticket: "aa".into(),
        device_id: "d".into(),
        label: "l".into(),
        signature: "bb".into(),
    })
    .unwrap();
    assert!(encoded["payload"].get("receipt").is_none());
}

#[test]
fn host_event_v2_variants_roundtrip() {
    let events = [
        HostEvent::Notification(NotificationEvent {
            thread_id: ThreadId("t1".into()),
            kind: "turn_ended".into(),
            title: "Done".into(),
            body: "Finished".into(),
            at: Timestamp(5),
        }),
        HostEvent::PreferenceChanged(PreferenceDelta {
            key: "density".into(),
            value: json!("compact"),
        }),
        HostEvent::GridUpdate(GridUpdate {
            full: false,
            terminal: Some(2),
            thread_id: Some(ThreadId("t1".into())),
            rows: vec![GridRowDiff {
                row: 1,
                spans: vec![StyledSpan {
                    text: "hi".into(),
                    ..StyledSpan::default()
                }],
            }],
            row_count: Some(3),
            meta: None,
            display_offset: 1,
            history_size: 4,
            version: 5,
        }),
        HostEvent::WorkspaceDelta(WorkspaceDelta {
            generation: 7,
            ..WorkspaceDelta::default()
        }),
        HostEvent::Lagged { skipped: 3 },
        HostEvent::Resync { generation: 9 },
    ];
    for event in &events {
        roundtrip(event);
    }
    let notification = serde_json::to_value(&events[0]).unwrap();
    assert_eq!(notification["type"], "notification");
    assert_eq!(notification["title"], "Done");
    let delta = serde_json::to_value(&events[3]).unwrap();
    assert_eq!(delta["type"], "workspace_delta");
    assert_eq!(delta["generation"], 7);
    let decoded: HostEvent =
        decode_line(r#"{"type":"preference_changed","key":"theme","value":"dark"}"#).unwrap();
    assert_eq!(
        decoded,
        HostEvent::PreferenceChanged(PreferenceDelta {
            key: "theme".into(),
            value: Value::String("dark".into())
        })
    );
    let reply: HostFrame = decode_line(
        r#"{"type":"pair_redeemed","payload":{"id":1,"host_id":"h","device_id":"d","scope":"viewer"}}"#,
    )
    .unwrap();
    assert_eq!(
        reply,
        HostFrame::PairRedeemed {
            id: 1,
            host_id: "h".into(),
            device_id: "d".into(),
            scope: DeviceScope::Viewer
        }
    );
    roundtrip(&HostFrame::Reply {
        id: 1,
        result: FrameResult::from(Ok(Box::new(kg_domain::OpResult::Done))),
    });
}
