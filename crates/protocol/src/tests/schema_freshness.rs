use std::collections::BTreeMap;
use std::fmt::Debug;
use std::path::Path;

use kg_domain::{
    Event, EventKind, InteractionOption, Op, OpError, OpResult, PendingInteraction,
    PendingInteractionId, ProjectId, ThreadId, Timestamp,
};
use serde::Serialize;
use serde::de::DeserializeOwned;
use serde_json::{Value, json};

use crate::{
    AnswerTarget, ApprovalReceipt, Capabilities, ClientFrame, ClientHello, ClientRole, CompactGrid,
    CompactRow, DeviceId, DeviceScope, FrameResult, GridAnsi, GridCell, GridColor, GridCursor,
    GridHyperlink, GridMeta, GridMotion, GridMouse, GridRowDiff, GridSelection, GridSnapshot,
    GridUpdate, GridWeight, HostEvent, HostFrame, HostId, NotificationEvent, PreferenceDelta,
    ServerHello, StyledSpan, Topic, WorkspaceDelta, decode_line, encode_line,
};

fn roundtrip<T>(key: &str, value: &T) -> Value
where
    T: Serialize + DeserializeOwned + PartialEq + Debug,
{
    let line = encode_line(value).expect("frame encodes");
    let decoded: T = decode_line(&line).expect("frame decodes");
    assert_eq!(&decoded, value, "{key} roundtrip");
    serde_json::from_str(&line).expect("frame json")
}

fn insert<T>(entries: &mut BTreeMap<String, Value>, key: &str, value: &T)
where
    T: Serialize + DeserializeOwned + PartialEq + Debug,
{
    entries.insert(key.to_owned(), roundtrip(key, value));
}

fn sample_receipt() -> ApprovalReceipt {
    ApprovalReceipt {
        host_id: HostId::from_pubkey_bytes([1; 32]),
        handshake_hash: [2; 32],
        interaction_id: "i1".into(),
        action: "answer".into(),
        thread_id: "t1".into(),
        prompt_digest: [3; 32],
        option_id: "approve".into(),
        fields_digest: [4; 32],
        detail_digest: [6; 32],
        device_id: DeviceId::from_pubkey_bytes([5; 32]),
        signature: "00".repeat(64),
    }
}

fn sample_interaction() -> PendingInteraction {
    PendingInteraction {
        id: PendingInteractionId("i1".into()),
        thread_id: ThreadId("t1".into()),
        title: "Approve?".into(),
        options: vec![InteractionOption {
            id: "ok".into(),
            label: "OK".into(),
            description: Some("Accept it".into()),
            role: None,
        }],
        fields: None,
        detail: None,
        other: false,
        created_at: Timestamp(10),
    }
}

fn client_role_name(role: ClientRole) -> &'static str {
    match role {
        ClientRole::Ui => "ClientRole::Ui",
        ClientRole::Cli => "ClientRole::Cli",
    }
}

fn device_scope_name(scope: DeviceScope) -> &'static str {
    match scope {
        DeviceScope::Viewer => "DeviceScope::Viewer",
        DeviceScope::Operator => "DeviceScope::Operator",
        DeviceScope::Owner => "DeviceScope::Owner",
    }
}

fn topic_name(topic: &Topic) -> &'static str {
    match topic {
        Topic::Workspace => "Topic::Workspace",
        Topic::ThreadEvents { .. } => "Topic::ThreadEvents",
        Topic::TerminalScreen { .. } => "Topic::TerminalScreen",
        Topic::Interactions => "Topic::Interactions",
        Topic::Notifications => "Topic::Notifications",
        Topic::Preferences => "Topic::Preferences",
    }
}

fn answer_target_name(target: &AnswerTarget) -> &'static str {
    match target {
        AnswerTarget::Thread { .. } => "AnswerTarget::Thread",
        AnswerTarget::Standalone { .. } => "AnswerTarget::Standalone",
    }
}

fn client_frame_name(frame: &ClientFrame) -> &'static str {
    match frame {
        ClientFrame::Dispatch { .. } => "ClientFrame::Dispatch",
        ClientFrame::Subscribe { .. } => "ClientFrame::Subscribe",
        ClientFrame::Unsubscribe { .. } => "ClientFrame::Unsubscribe",
        ClientFrame::Grid { .. } => "ClientFrame::Grid",
        ClientFrame::PersonAnswer { .. } => "ClientFrame::PersonAnswer",
        ClientFrame::CancelQuestion { .. } => "ClientFrame::CancelQuestion",
        ClientFrame::ApproveSetup { .. } => "ClientFrame::ApproveSetup",
        ClientFrame::PairStart { .. } => "ClientFrame::PairStart",
        ClientFrame::PairConfirm { .. } => "ClientFrame::PairConfirm",
        ClientFrame::PairRevoke { .. } => "ClientFrame::PairRevoke",
        ClientFrame::PairList { .. } => "ClientFrame::PairList",
        ClientFrame::PairRedeem { .. } => "ClientFrame::PairRedeem",
        ClientFrame::Ping { .. } => "ClientFrame::Ping",
    }
}

fn host_frame_name(frame: &HostFrame) -> &'static str {
    match frame {
        HostFrame::Reply { .. } => "HostFrame::Reply",
        HostFrame::Waiting { .. } => "HostFrame::Waiting",
        HostFrame::Grid { .. } => "HostFrame::Grid",
        HostFrame::Snapshot { .. } => "HostFrame::Snapshot",
        HostFrame::PairRedeemed { .. } => "HostFrame::PairRedeemed",
        HostFrame::Pong { .. } => "HostFrame::Pong",
        HostFrame::Event(_) => "HostFrame::Event",
    }
}

fn host_event_name(event: &HostEvent) -> &'static str {
    match event {
        HostEvent::WorkspaceChanged { .. } => "HostEvent::WorkspaceChanged",
        HostEvent::ThreadEvent { .. } => "HostEvent::ThreadEvent",
        HostEvent::ScreenDirty { .. } => "HostEvent::ScreenDirty",
        HostEvent::PendingChanged { .. } => "HostEvent::PendingChanged",
        HostEvent::Notification(_) => "HostEvent::Notification",
        HostEvent::PreferenceChanged(_) => "HostEvent::PreferenceChanged",
        HostEvent::GridUpdate(_) => "HostEvent::GridUpdate",
        HostEvent::WorkspaceDelta(_) => "HostEvent::WorkspaceDelta",
        HostEvent::Lagged { .. } => "HostEvent::Lagged",
        HostEvent::Resync { .. } => "HostEvent::Resync",
    }
}

fn frame_result_name(result: &FrameResult<Box<OpResult>>) -> &'static str {
    match result {
        FrameResult::Ok(_) => "FrameResult::Ok",
        FrameResult::Err(_) => "FrameResult::Err",
    }
}

fn client_frames() -> Vec<ClientFrame> {
    vec![
        ClientFrame::Dispatch {
            id: 1,
            op: Box::new(Op::Sidebar),
        },
        ClientFrame::Subscribe {
            topics: vec![
                Topic::Workspace,
                Topic::ThreadEvents {
                    thread_id: ThreadId("t1".into()),
                },
            ],
            since_seq: Some(4),
        },
        ClientFrame::Unsubscribe {
            topics: vec![Topic::Notifications],
        },
        ClientFrame::Grid {
            id: 2,
            thread_id: ThreadId("t1".into()),
            terminal: Some(1),
        },
        ClientFrame::PersonAnswer {
            id: 3,
            target: AnswerTarget::Thread {
                thread_id: ThreadId("t1".into()),
                interaction_id: PendingInteractionId("i1".into()),
            },
            option_id: "approve".into(),
            fields: BTreeMap::from([("answer".into(), json!("yes"))]),
            receipt: Some(sample_receipt()),
        },
        ClientFrame::CancelQuestion {
            id: 4,
            thread_id: ThreadId("t1".into()),
            interaction_id: PendingInteractionId("i1".into()),
            receipt: Some(sample_receipt()),
        },
        ClientFrame::ApproveSetup {
            id: 5,
            project_id: ProjectId("p1".into()),
            hash: "abc".into(),
            run: true,
            receipt: Some(sample_receipt()),
        },
        ClientFrame::PairStart {
            id: 6,
            label: "phone".into(),
            advertise: Some("192.168.1.20:4312".into()),
            auto_confirm: true,
        },
        ClientFrame::PairConfirm {
            id: 7,
            code: "123456".into(),
        },
        ClientFrame::PairRevoke {
            id: 8,
            device_id: "kgd1_x".into(),
        },
        ClientFrame::PairList { id: 9 },
        ClientFrame::PairRedeem {
            id: 10,
            ticket: "00ff".into(),
            device_id: "kgd1_x".into(),
            label: "phone".into(),
            signature: "ab".repeat(64),
        },
        ClientFrame::Ping { seq: 11 },
    ]
}

fn host_events() -> Vec<HostEvent> {
    let state = super::sample_workspace_state();
    vec![
        HostEvent::WorkspaceChanged {
            generation: state.generation,
            projects: state.projects,
            threads: state.threads,
            environments: state.environments,
            sections: state.sections,
            saved_programs: state.saved_programs,
            thread_runtimes: state.thread_runtimes,
            queued: state.queued,
        },
        HostEvent::ThreadEvent {
            thread_id: ThreadId("t1".into()),
            event: Box::new(Event {
                thread_id: ThreadId("t1".into()),
                seq: 1,
                at: Timestamp(10),
                kind: EventKind::Created,
            }),
        },
        HostEvent::ScreenDirty {
            thread_id: ThreadId("t1".into()),
            terminal: Some(2),
        },
        HostEvent::PendingChanged {
            pending: vec![sample_interaction()],
        },
        HostEvent::Notification(NotificationEvent {
            thread_id: ThreadId("t2".into()),
            kind: "failed".into(),
            title: "Needs you".into(),
            body: "Program exited".into(),
            at: Timestamp(6),
        }),
        HostEvent::PreferenceChanged(PreferenceDelta {
            key: "theme".into(),
            value: json!("light"),
        }),
        HostEvent::GridUpdate(sample_grid_update()),
        HostEvent::WorkspaceDelta(super::sample_workspace_delta()),
        HostEvent::Lagged { skipped: 3 },
        HostEvent::Resync { generation: 9 },
    ]
}

fn sample_grid_meta() -> GridMeta {
    GridMeta {
        cursor: Some(GridCursor { line: 1, column: 2 }),
        app_cursor: true,
        bracketed_paste: true,
        mouse: Some(GridMouse {
            motion: GridMotion::Drag,
            sgr: true,
        }),
        selection: vec![GridSelection {
            line: 1,
            start: 2,
            end: 3,
        }],
        wrapped: vec![false, true],
        hyperlinks: vec![GridHyperlink {
            line: 1,
            start: 2,
            end: 3,
            uri: "https://example.com".into(),
        }],
        display_offset: 1,
        history_size: 4,
        version: 5,
    }
}

fn sample_grid_update() -> GridUpdate {
    GridUpdate {
        full: false,
        terminal: Some(2),
        thread_id: Some(ThreadId("t1".into())),
        rows: vec![GridRowDiff {
            row: 1,
            spans: vec![StyledSpan {
                text: "hi".into(),
                fg: GridColor::Rgb(1, 2, 3),
                bg: GridColor::Ansi(GridAnsi::Blue),
                bold: true,
                italic: true,
                underline: true,
                dim: true,
                inverse: true,
                strikeout: true,
                zerowidth: vec![(0, vec!['\u{301}'])],
            }],
        }],
        row_count: Some(3),
        meta: Some(sample_grid_meta()),
        display_offset: 1,
        history_size: 4,
        version: 5,
    }
}

fn host_frames() -> Vec<HostFrame> {
    let state = super::sample_workspace_state();
    vec![
        HostFrame::Reply {
            id: 1,
            result: FrameResult::Ok(Box::new(OpResult::Done)),
        },
        HostFrame::Waiting {
            id: 2,
            question: "Approve?".into(),
        },
        HostFrame::Grid {
            id: 3,
            grid: Some(GridSnapshot::from(&super::sample_grid())),
        },
        HostFrame::Snapshot {
            generation: state.generation,
            projects: state.projects,
            threads: state.threads,
            environments: state.environments,
            sections: state.sections,
            saved_programs: state.saved_programs,
            thread_runtimes: state.thread_runtimes,
            queued: state.queued,
            pending_interactions: vec![sample_interaction()],
            standalone_approvals: vec![sample_interaction()],
            pending: vec![sample_interaction()],
        },
        HostFrame::PairRedeemed {
            id: 4,
            host_id: "kg1_x".into(),
            device_id: "kgd1_x".into(),
            scope: DeviceScope::Owner,
        },
        HostFrame::Pong { seq: 5 },
        HostFrame::Event(HostEvent::Resync { generation: 9 }),
    ]
}

fn grid_ansi_name(ansi: GridAnsi) -> &'static str {
    match ansi {
        GridAnsi::Black => "GridAnsi::Black",
        GridAnsi::Red => "GridAnsi::Red",
        GridAnsi::Green => "GridAnsi::Green",
        GridAnsi::Yellow => "GridAnsi::Yellow",
        GridAnsi::Blue => "GridAnsi::Blue",
        GridAnsi::Magenta => "GridAnsi::Magenta",
        GridAnsi::Cyan => "GridAnsi::Cyan",
        GridAnsi::White => "GridAnsi::White",
        GridAnsi::BrightBlack => "GridAnsi::BrightBlack",
        GridAnsi::BrightRed => "GridAnsi::BrightRed",
        GridAnsi::BrightGreen => "GridAnsi::BrightGreen",
        GridAnsi::BrightYellow => "GridAnsi::BrightYellow",
        GridAnsi::BrightBlue => "GridAnsi::BrightBlue",
        GridAnsi::BrightMagenta => "GridAnsi::BrightMagenta",
        GridAnsi::BrightCyan => "GridAnsi::BrightCyan",
        GridAnsi::BrightWhite => "GridAnsi::BrightWhite",
    }
}

fn insert_grid(entries: &mut BTreeMap<String, Value>) {
    let grid = super::sample_grid();
    insert(entries, "GridSnapshot", &GridSnapshot::from(&grid));
    insert(entries, "CompactGrid", &CompactGrid::from_grid(&grid));
    insert(
        entries,
        "CompactRow",
        &CompactRow {
            spans: vec![StyledSpan::default()],
        },
    );
    insert(entries, "GridMeta", &sample_grid_meta());
    let update = sample_grid_update();
    insert(entries, "GridRowDiff", &update.rows[0]);
    insert(entries, "GridUpdate", &update);
    insert(entries, "StyledSpan", &update.rows[0].spans[0]);
    let cell = GridCell {
        c: 'a',
        zerowidth: vec!['\u{301}'],
        fg: GridColor::Rgb(1, 2, 3),
        bg: GridColor::Ansi(GridAnsi::Blue),
        weight: GridWeight::Bold,
        italic: true,
        underline: true,
        strikeout: true,
    };
    insert(entries, "GridCell", &cell);
    insert(entries, "GridCursor", &GridCursor { line: 1, column: 2 });
    insert(
        entries,
        "GridMouse",
        &GridMouse {
            motion: GridMotion::All,
            sgr: true,
        },
    );
    insert(
        entries,
        "GridSelection",
        &GridSelection {
            line: 1,
            start: 2,
            end: 3,
        },
    );
    insert(
        entries,
        "GridHyperlink",
        &GridHyperlink {
            line: 1,
            start: 2,
            end: 3,
            uri: "https://example.com".into(),
        },
    );
}

fn insert_enums(entries: &mut BTreeMap<String, Value>) {
    for role in [ClientRole::Ui, ClientRole::Cli] {
        insert(entries, client_role_name(role), &role);
    }
    for scope in [
        DeviceScope::Viewer,
        DeviceScope::Operator,
        DeviceScope::Owner,
    ] {
        insert(entries, device_scope_name(scope), &scope);
    }
    let colors = [
        GridColor::Foreground,
        GridColor::Background,
        GridColor::Ansi(GridAnsi::Cyan),
        GridColor::Rgb(1, 2, 3),
    ];
    for (index, color) in colors.iter().enumerate() {
        let key = [
            "GridColor::Foreground",
            "GridColor::Background",
            "GridColor::Ansi",
            "GridColor::Rgb",
        ][index];
        insert(entries, key, color);
    }
    for ansi in [
        GridAnsi::Black,
        GridAnsi::Red,
        GridAnsi::Green,
        GridAnsi::Yellow,
        GridAnsi::Blue,
        GridAnsi::Magenta,
        GridAnsi::Cyan,
        GridAnsi::White,
        GridAnsi::BrightBlack,
        GridAnsi::BrightRed,
        GridAnsi::BrightGreen,
        GridAnsi::BrightYellow,
        GridAnsi::BrightBlue,
        GridAnsi::BrightMagenta,
        GridAnsi::BrightCyan,
        GridAnsi::BrightWhite,
    ] {
        insert(entries, grid_ansi_name(ansi), &ansi);
    }
    for weight in [GridWeight::Normal, GridWeight::Bold, GridWeight::Dim] {
        let key = match weight {
            GridWeight::Normal => "GridWeight::Normal",
            GridWeight::Bold => "GridWeight::Bold",
            GridWeight::Dim => "GridWeight::Dim",
        };
        insert(entries, key, &weight);
    }
    for motion in [GridMotion::Click, GridMotion::Drag, GridMotion::All] {
        let key = match motion {
            GridMotion::Click => "GridMotion::Click",
            GridMotion::Drag => "GridMotion::Drag",
            GridMotion::All => "GridMotion::All",
        };
        insert(entries, key, &motion);
    }
}

fn extensions(entries: &mut BTreeMap<String, Value>) {
    insert(
        entries,
        "Capabilities",
        &Capabilities {
            compact_grid: true,
            workspace_deltas: true,
        },
    );
    insert(entries, "WorkspaceState", &super::sample_workspace_state());
    let delta: WorkspaceDelta = super::sample_workspace_delta();
    insert(entries, "WorkspaceDelta", &delta);
    insert(
        entries,
        "NotificationEvent",
        &NotificationEvent {
            thread_id: ThreadId("t1".into()),
            kind: "turn_ended".into(),
            title: "Done".into(),
            body: "Finished".into(),
            at: Timestamp(5),
        },
    );
    insert(
        entries,
        "PreferenceDelta",
        &PreferenceDelta {
            key: "theme".into(),
            value: json!("dark"),
        },
    );
}

fn entries() -> BTreeMap<String, Value> {
    let mut entries = BTreeMap::new();
    insert(&mut entries, "PROTOCOL_VERSION", &crate::PROTOCOL_VERSION);
    insert(
        &mut entries,
        "ClientHello",
        &ClientHello {
            protocol: crate::PROTOCOL_VERSION,
            role: ClientRole::Ui,
            token: Some("secret".into()),
            client: "kg-test".into(),
            capabilities: Capabilities {
                compact_grid: true,
                workspace_deltas: true,
            },
        },
    );
    insert(
        &mut entries,
        "ServerHello",
        &ServerHello {
            protocol: crate::PROTOCOL_VERSION,
            host_id: "kg1_x".into(),
            version: "0.27.0".into(),
            capabilities: vec!["compact_grid".into()],
            scope: Some(DeviceScope::Operator),
        },
    );
    let hello = roundtrip(
        "ClientHello::Cli",
        &ClientHello {
            protocol: crate::PROTOCOL_VERSION,
            role: ClientRole::Cli,
            token: None,
            client: "kg".into(),
            capabilities: Capabilities::default(),
        },
    );
    entries.insert("ClientHello::Cli".into(), hello);
    insert_enums(&mut entries);
    for frame in client_frames() {
        insert(&mut entries, client_frame_name(&frame), &frame);
    }
    let topics = [
        Topic::Workspace,
        Topic::ThreadEvents {
            thread_id: ThreadId("t1".into()),
        },
        Topic::TerminalScreen {
            thread_id: ThreadId("t1".into()),
        },
        Topic::Interactions,
        Topic::Notifications,
        Topic::Preferences,
    ];
    for topic in &topics {
        insert(&mut entries, topic_name(topic), topic);
    }
    let targets = [
        AnswerTarget::Thread {
            thread_id: ThreadId("t1".into()),
            interaction_id: PendingInteractionId("i1".into()),
        },
        AnswerTarget::Standalone {
            interaction_id: PendingInteractionId("i1".into()),
        },
    ];
    for target in &targets {
        insert(&mut entries, answer_target_name(target), target);
    }
    let results = [
        FrameResult::Ok(Box::new(OpResult::Done)),
        FrameResult::Err(OpError::Invalid("bad".into())),
    ];
    for result in &results {
        insert(&mut entries, frame_result_name(result), result);
    }
    for frame in host_frames() {
        insert(&mut entries, host_frame_name(&frame), &frame);
    }
    for event in host_events() {
        insert(&mut entries, host_event_name(&event), &event);
    }
    insert_grid(&mut entries);
    extensions(&mut entries);
    entries
}

fn canonical(value: Value) -> Value {
    match value {
        Value::Object(map) => {
            let sorted: BTreeMap<String, Value> = map
                .into_iter()
                .map(|(key, item)| (key, canonical(item)))
                .collect();
            Value::Object(sorted.into_iter().collect())
        }
        Value::Array(items) => Value::Array(items.into_iter().map(canonical).collect()),
        other => other,
    }
}

fn canonical_entries(entries: BTreeMap<String, Value>) -> BTreeMap<String, Value> {
    entries
        .into_iter()
        .map(|(key, value)| (key, canonical(value)))
        .collect()
}

fn preview(line: &str) -> String {
    if line.chars().count() <= 160 {
        return line.to_owned();
    }
    line.chars().take(157).chain("...".chars()).collect()
}

fn line_diff(expected: &str, actual: &str) -> String {
    use std::fmt::Write as _;
    let expected_lines: Vec<&str> = expected.lines().collect();
    let actual_lines: Vec<&str> = actual.lines().collect();
    let total = expected_lines.len().max(actual_lines.len());
    let mut out = String::new();
    let mut shown = 0;
    for index in 0..total {
        let left = expected_lines.get(index).copied().unwrap_or("<missing>");
        let right = actual_lines.get(index).copied().unwrap_or("<missing>");
        if left == right {
            continue;
        }
        if shown == 20 {
            let _ = writeln!(out, "... {} more differences", total - index);
            break;
        }
        shown += 1;
        let _ = writeln!(
            out,
            "line {}:\n- expected: {}\n+ actual:   {}",
            index + 1,
            preview(left),
            preview(right)
        );
    }
    out
}

#[test]
fn v1_wire_frames_match_fixture() {
    let expected =
        serde_json::to_string_pretty(&canonical_entries(entries())).expect("render fixture") + "\n";
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("fixtures/v1-wire-frames.json");
    if std::env::var_os("KG_UPDATE_SCHEMAS").is_some() {
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent).expect("create fixture dir");
        }
        std::fs::write(&path, &expected).expect("write fixture");
    }
    let actual = std::fs::read_to_string(&path)
        .unwrap_or_default()
        .replace("\r\n", "\n");
    assert!(
        actual == expected,
        "crates/protocol/fixtures/v1-wire-frames.json is stale; rerun with KG_UPDATE_SCHEMAS=1 cargo t -p kg-protocol\n{}",
        line_diff(&actual, &expected)
    );
}
