use std::collections::BTreeMap;
use std::path::PathBuf;

use kg_domain::{
    ApprovalDetail, BrowserOp, DiffOp, Environment, EnvironmentId, EnvironmentProvider,
    EnvironmentStatus, Event, EventKind, InteractionOption, Link, Op, OpError, OpResult,
    PendingInteraction, PendingInteractionId, PluginId, Project, ProjectId, ProjectKind, SurfaceOp,
    Thread, ThreadId, ThreadMark, ThreadNotify, ThreadStatus, Timestamp, UiOp, Visibility,
};
use kg_terminal::{Ansi, Cell, Color, Cursor, Grid, Motion, Mouse, Weight, ZeroWidth};
use serde::{Serialize, de::DeserializeOwned};
use serde_json::{Value, json};

use crate::{
    AnswerTarget, ClientFrame, ClientHello, ClientRole, FrameResult, GridAnsi, GridCell, GridColor,
    GridCursor, GridHyperlink, GridMotion, GridMouse, GridSelection, GridSnapshot, GridWeight,
    HostEvent, HostFrame, HostUiJob, MAX_FRAME_BYTES, PROTOCOL_VERSION, ProtocolError, ServerHello,
    Topic, decode_line, encode_line,
};

const SAMPLE_ANSI: [Ansi; 4] = [
    Ansi::Black,
    Ansi::Cyan,
    Ansi::BrightBlack,
    Ansi::BrightWhite,
];

fn roundtrip<T>(value: &T)
where
    T: Serialize + DeserializeOwned + PartialEq + std::fmt::Debug,
{
    let line = encode_line(value).expect("frame encodes");
    let decoded: T = decode_line(&line).expect("frame decodes");
    assert_eq!(&decoded, value);
}

fn sample_project() -> Project {
    Project {
        id: ProjectId("p1".into()),
        kind: ProjectKind::Standard,
        name: "kagan".into(),
        path: PathBuf::from("/tmp/kagan"),
        git_remote_url: Some("git@example.com:kagan.git".into()),
        sort: 2,
        program: Some("claude".into()),
    }
}

fn sample_thread() -> Thread {
    Thread {
        id: ThreadId("t1".into()),
        project_id: ProjectId("p1".into()),
        environment_id: Some(EnvironmentId("e1".into())),
        title: "Wire protocol".into(),
        title_locked: true,
        provider: "claude".into(),
        link: Link::Acp,
        status: ThreadStatus::Active,
        visibility: Visibility::Visible,
        parent_thread_id: None,
        quiet: false,
        notify: ThreadNotify::All,
        lifecycle_owner_thread_id: None,
        section_id: None,
        pinned: true,
        last_read_at: Some(Timestamp(10)),
        latest_attention_at: Timestamp(20),
        mark: ThreadMark::Done,
        archived_at: None,
        created_at: Timestamp(1),
        updated_at: Timestamp(2),
    }
}

fn sample_environment() -> Environment {
    Environment {
        id: EnvironmentId("e1".into()),
        project_id: ProjectId("p1".into()),
        path: PathBuf::from("/tmp/kagan/worktree"),
        status: EnvironmentStatus::Ready,
        provider: EnvironmentProvider::Worktree,
        branch: Some("feat/protocol".into()),
        base_branch: Some("main".into()),
        retire_at: Some(Timestamp(30)),
        error: Some("stale".into()),
    }
}

fn sample_pending() -> PendingInteraction {
    PendingInteraction {
        id: PendingInteractionId("i1".into()),
        thread_id: ThreadId("t1".into()),
        title: "Allow this command?".into(),
        options: vec![InteractionOption {
            id: "approve".into(),
            label: "Allow".into(),
            description: Some("Run once".into()),
            role: None,
        }],
        fields: None,
        detail: Some(ApprovalDetail {
            source: Some("plugin".into()),
            path: Some("/tmp".into()),
            command: Some("rm -rf build".into()),
            powers: vec!["process".into()],
            caution: Some("deletes build".into()),
        }),
        other: true,
        created_at: Timestamp(40),
    }
}

fn sample_event() -> Event {
    Event {
        thread_id: ThreadId("t1".into()),
        seq: 7,
        at: Timestamp(50),
        kind: EventKind::Created,
    }
}

fn sample_grid() -> Grid {
    let plain = Cell {
        c: 'a',
        zerowidth: ZeroWidth::from(vec!['\u{301}', '\u{fe0f}']),
        fg: Color::Foreground,
        bg: Color::Background,
        weight: Weight::Normal,
        italic: false,
        underline: false,
        strikeout: false,
    };
    let styled = Cell {
        c: '中',
        zerowidth: ZeroWidth::default(),
        fg: Color::Ansi(Ansi::BrightCyan),
        bg: Color::Rgb(1, 2, 3),
        weight: Weight::Bold,
        italic: true,
        underline: true,
        strikeout: true,
    };
    let mut ansi_row: Vec<Cell> = SAMPLE_ANSI
        .iter()
        .map(|&ansi| Cell {
            c: 'x',
            zerowidth: ZeroWidth::default(),
            fg: Color::Ansi(ansi),
            bg: Color::Ansi(ansi),
            weight: Weight::Dim,
            italic: false,
            underline: false,
            strikeout: false,
        })
        .collect();
    ansi_row.push(Cell {
        c: ' ',
        ..plain.clone()
    });
    Grid {
        lines: vec![vec![plain], vec![styled], ansi_row],
        cursor: Some(Cursor { line: 1, column: 2 }),
        app_cursor: true,
        bracketed_paste: true,
        mouse: Some(Mouse {
            motion: Motion::All,
            sgr: true,
        }),
        selection: vec![(1, 0..3), (2, 4..5)],
        wrapped: vec![false, true, false],
        hyperlinks: vec![(1, 1..3, "https://example.com".into())],
    }
}

#[test]
fn client_hello_roundtrips() {
    for role in [ClientRole::Ui, ClientRole::Cli] {
        for token in [None, Some("secret".into())] {
            roundtrip(&ClientHello {
                protocol: PROTOCOL_VERSION,
                role,
                token,
                client: "kg-test".into(),
            });
        }
    }
    assert_eq!(encode_line(&ClientRole::Ui).unwrap(), "\"ui\"");
    assert_eq!(encode_line(&ClientRole::Cli).unwrap(), "\"cli\"");
}

#[test]
fn server_hello_roundtrips() {
    roundtrip(&ServerHello {
        protocol: PROTOCOL_VERSION,
        host_id: "host-1".into(),
        version: "0.29.1".into(),
        capabilities: vec!["grid".into(), "persons".into()],
    });
}

#[test]
fn topics_roundtrip() {
    let topics = [
        Topic::Workspace,
        Topic::ThreadEvents {
            thread_id: ThreadId("t1".into()),
        },
        Topic::TerminalScreen {
            thread_id: ThreadId("t2".into()),
        },
        Topic::Interactions,
    ];
    for topic in &topics {
        roundtrip(topic);
    }
    let decoded: Topic =
        decode_line(r#"{"type":"terminal_screen","thread_id":"t2"}"#).expect("topic decodes");
    assert_eq!(decoded, topics[2]);
}

#[test]
fn answer_targets_roundtrip() {
    let targets = [
        AnswerTarget::Thread {
            thread_id: ThreadId("t1".into()),
            interaction_id: PendingInteractionId("i1".into()),
        },
        AnswerTarget::Standalone {
            interaction_id: PendingInteractionId("i2".into()),
        },
    ];
    for target in &targets {
        roundtrip(target);
    }
    let decoded: AnswerTarget =
        decode_line(r#"{"type":"standalone","interaction_id":"i2"}"#).expect("target decodes");
    assert_eq!(decoded, targets[1]);
}

#[test]
fn client_frames_roundtrip() {
    let frames = [
        ClientFrame::Dispatch {
            id: 1,
            op: Box::new(Op::Sidebar),
        },
        ClientFrame::Subscribe {
            topics: vec![Topic::Workspace, Topic::Interactions],
            since_seq: Some(4),
        },
        ClientFrame::Unsubscribe {
            topics: vec![Topic::ThreadEvents {
                thread_id: ThreadId("t1".into()),
            }],
        },
        ClientFrame::Grid {
            id: 2,
            thread_id: ThreadId("t1".into()),
        },
        ClientFrame::PersonAnswer {
            id: 3,
            target: AnswerTarget::Thread {
                thread_id: ThreadId("t1".into()),
                interaction_id: PendingInteractionId("i1".into()),
            },
            option_id: "approve".into(),
            fields: BTreeMap::from([("answer".into(), json!("yes")), ("count".into(), json!(2))]),
        },
        ClientFrame::UiDriverReply {
            job_id: 4,
            result: FrameResult::from(Ok(json!({"ok": true}))),
        },
        ClientFrame::UiDriverReply {
            job_id: 5,
            result: FrameResult::from(Err(OpError::Failed("no window".into()))),
        },
    ];
    for frame in &frames {
        roundtrip(frame);
    }
    let ok = serde_json::to_value(&frames[5]).unwrap();
    assert_eq!(
        ok,
        json!({"type": "ui_driver_reply", "payload": {"job_id": 4, "result": {"ok": {"ok": true}}}})
    );
    let err = serde_json::to_value(&frames[6]).unwrap();
    assert_eq!(
        err,
        json!({"type": "ui_driver_reply", "payload": {"job_id": 5, "result": {"err": {"error": {"kind": "failed", "message": "no window"}}}}})
    );
    let value: Value = serde_json::from_str(
        &encode_line(&ClientFrame::Grid {
            id: 9,
            thread_id: ThreadId("t1".into()),
        })
        .unwrap(),
    )
    .unwrap();
    assert_eq!(
        value,
        json!({"type": "grid", "payload": {"id": 9, "thread_id": "t1"}})
    );
}

#[test]
fn host_frames_roundtrip() {
    let snapshot = GridSnapshot::from(&sample_grid());
    let frames = [
        HostFrame::Reply {
            id: 1,
            result: FrameResult::from(Ok(Box::new(OpResult::Done))),
        },
        HostFrame::Reply {
            id: 2,
            result: FrameResult::from(Err(OpError::NotFound("missing".into()))),
        },
        HostFrame::Waiting {
            id: 3,
            question: "Approve?".into(),
        },
        HostFrame::Grid {
            id: 4,
            grid: Some(snapshot.clone()),
        },
        HostFrame::Grid { id: 5, grid: None },
        HostFrame::Snapshot {
            generation: 6,
            projects: vec![sample_project()],
            threads: vec![sample_thread()],
            environments: vec![sample_environment()],
            pending: vec![sample_pending()],
        },
        HostFrame::Event(sample_event_frame()),
    ];
    for frame in &frames {
        roundtrip(frame);
    }
}

fn sample_event_frame() -> HostEvent {
    HostEvent::ThreadEvent {
        thread_id: ThreadId("t1".into()),
        event: Box::new(sample_event()),
    }
}

#[test]
fn host_events_roundtrip() {
    let events = [
        HostEvent::WorkspaceChanged {
            generation: 8,
            projects: vec![sample_project()],
            threads: vec![sample_thread()],
            environments: vec![sample_environment()],
        },
        sample_event_frame(),
        HostEvent::ScreenDirty {
            thread_id: ThreadId("t1".into()),
        },
        HostEvent::PendingChanged {
            pending: vec![sample_pending()],
        },
        HostEvent::UiJob {
            job_id: 9,
            job: HostUiJob::Preview {
                thread: Some(ThreadId("t1".into())),
                path: "/tmp/shot.png".into(),
            },
        },
    ];
    for event in &events {
        roundtrip(event);
    }
}

#[test]
fn host_ui_jobs_roundtrip() {
    let jobs = [
        HostUiJob::Op(UiOp::Snapshot { window: 0 }),
        HostUiJob::Op(UiOp::Design),
        HostUiJob::Op(UiOp::Type {
            text: "hi".into(),
            window: 0,
        }),
        HostUiJob::Surface(SurfaceOp::List),
        HostUiJob::Surface(SurfaceOp::Open {
            plugin: PluginId("dev.example.surface".into()),
            id: "main".into(),
        }),
        HostUiJob::Browser(BrowserOp::Open {
            url: "https://example.com".into(),
            tab: Some(1),
            thread_id: ThreadId("t1".into()),
        }),
        HostUiJob::Diff(DiffOp::Annotate {
            thread_id: ThreadId("t1".into()),
            scope: kg_domain::DiffScope::Uncommitted,
            path: "notes.txt".into(),
            line: 2,
            end: Some(3),
            side: kg_domain::DiffSide::New,
            kind: kg_domain::AnnotationKind::Warn,
            body: "Check this".into(),
        }),
        HostUiJob::NewTheme {
            id: "midnight".into(),
            from: Some("default".into()),
        },
        HostUiJob::Preview {
            thread: Some(ThreadId("t1".into())),
            path: "/tmp/shot.png".into(),
        },
    ];
    for job in &jobs {
        roundtrip(job);
        roundtrip(&HostEvent::UiJob {
            job_id: 1,
            job: job.clone(),
        });
    }
}

#[test]
fn grid_snapshot_roundtrips() {
    roundtrip(&GridSnapshot::default());
    let grid = sample_grid();
    let snapshot = GridSnapshot::from(&grid);
    roundtrip(&snapshot);
    assert_eq!(Grid::from(snapshot), grid);
}

#[test]
fn grid_components_roundtrip() {
    roundtrip(&GridCursor { line: 1, column: 2 });
    roundtrip(&GridMotion::All);
    roundtrip(&GridSelection {
        line: 1,
        start: 2,
        end: 3,
    });
    roundtrip(&GridHyperlink {
        line: 1,
        start: 2,
        end: 3,
        uri: "https://example.com".into(),
    });
    roundtrip(&GridAnsi::BrightMagenta);
    let cell = GridCell::from(&sample_grid().lines[0][0]);
    roundtrip(&cell);
    assert_eq!(cell.zerowidth, vec!['\u{301}', '\u{fe0f}']);
    let grid = Grid {
        mouse: Some(Mouse {
            motion: Motion::Drag,
            sgr: false,
        }),
        selection: vec![(0, 1..3)],
        hyperlinks: vec![(0, 2..4, "https://example.com".into())],
        ..Grid::default()
    };
    let snapshot = GridSnapshot::from(&grid);
    roundtrip(&snapshot);
    assert_eq!(Grid::from(snapshot), grid);
}

#[test]
fn grid_colors_weights_and_mouse_modes_convert_both_ways() {
    for ansi in Ansi::ALL {
        assert_eq!(Ansi::from(GridAnsi::from(ansi)), ansi);
        let color = Color::Ansi(ansi);
        assert_eq!(Color::from(GridColor::from(color)), color);
    }
    for color in [Color::Foreground, Color::Background, Color::Rgb(9, 8, 7)] {
        assert_eq!(Color::from(GridColor::from(color)), color);
    }
    for weight in [Weight::Normal, Weight::Bold, Weight::Dim] {
        assert_eq!(Weight::from(GridWeight::from(weight)), weight);
    }
    for motion in [Motion::Click, Motion::Drag, Motion::All] {
        let mouse = Mouse { motion, sgr: true };
        assert_eq!(Mouse::from(GridMouse::from(mouse)), mouse);
    }
    let cursor = Cursor { line: 3, column: 4 };
    assert_eq!(Cursor::from(GridCursor::from(cursor)), cursor);
}

#[test]
fn oversized_frames_are_rejected() {
    let empty = encode_line(&HostFrame::Waiting {
        id: 1,
        question: String::new(),
    })
    .unwrap();
    let max_question = "x".repeat(MAX_FRAME_BYTES - empty.len());
    let frame = HostFrame::Waiting {
        id: 1,
        question: max_question.clone(),
    };
    let boundary = encode_line(&frame).unwrap();
    assert_eq!(boundary.len(), MAX_FRAME_BYTES);

    assert_eq!(decode_line::<HostFrame>(&boundary).unwrap(), frame);
    assert_eq!(
        decode_line::<HostFrame>(&format!("{boundary}\n")).unwrap(),
        frame
    );
    assert_eq!(
        decode_line::<HostFrame>(&format!("{boundary}\r\n")).unwrap(),
        frame
    );

    let mut too_big_question = max_question;
    too_big_question.push('x');
    let error = encode_line(&HostFrame::Waiting {
        id: 1,
        question: too_big_question,
    })
    .unwrap_err();
    assert!(matches!(
        error,
        ProtocolError::FrameTooLarge { size } if size > MAX_FRAME_BYTES
    ));

    let line = " ".repeat(MAX_FRAME_BYTES + 1);
    let error = decode_line::<ClientHello>(&line).unwrap_err();
    assert!(matches!(
        error,
        ProtocolError::FrameTooLarge { size } if size == MAX_FRAME_BYTES + 1
    ));

    let embedded = format!("{}\n{}", &boundary[..empty.len()], &boundary[empty.len()..]);
    let error = decode_line::<HostFrame>(&embedded).unwrap_err();
    assert!(matches!(error, ProtocolError::InvalidFraming));
    let carriage_return = boundary.replacen('"', "\r\"", 1);
    let error = decode_line::<HostFrame>(&carriage_return).unwrap_err();
    assert!(matches!(error, ProtocolError::InvalidFraming));
}

#[test]
fn invalid_json_is_a_decode_error() {
    let error = decode_line::<ClientHello>("{not json").unwrap_err();
    assert!(matches!(error, ProtocolError::Decode(_)));
    assert!(std::error::Error::source(&error).is_some());
    let error = decode_line::<ClientRole>("\"moderator\"").unwrap_err();
    assert!(matches!(error, ProtocolError::Decode(_)));
    assert!(std::error::Error::source(&error).is_some());
}

#[test]
fn unencodable_values_are_encode_errors() {
    let error = encode_line(&BTreeMap::from([((1_u8, 2_u8), 3_u8)])).unwrap_err();
    assert!(matches!(error, ProtocolError::Encode(_)));
    assert!(std::error::Error::source(&error).is_some());
}
