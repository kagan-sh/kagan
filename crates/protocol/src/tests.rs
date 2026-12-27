use std::collections::BTreeMap;
use std::path::PathBuf;

use kg_domain::{
    ApprovalDetail, BrowserOp, DiffOp, Environment, EnvironmentId, EnvironmentProvider,
    EnvironmentStatus, Event, EventKind, InteractionOption, Link, Op, OpError, OpResult,
    PendingInteraction, PendingInteractionId, PluginId, Project, ProjectId, ProjectKind,
    SavedProgram, Section, SectionId, SurfaceOp, Thread, ThreadId, ThreadMark, ThreadNotify,
    ThreadStatus, Timestamp, UiOp, Visibility,
};
use kg_terminal::{Ansi, Cell, Color, Cursor, Grid, Motion, Mouse, Weight, ZeroWidth};
use serde::{Serialize, de::DeserializeOwned};
use serde_json::{Value, json};

mod crypto;
mod framing;
mod noise;
mod wire;

use crate::{
    AnswerTarget, Capabilities, ClientFrame, ClientHello, ClientRole, CompactGrid, CompactRow,
    FrameResult, GridAnsi, GridCell, GridColor, GridCursor, GridHyperlink, GridMotion, GridMouse,
    GridSelection, GridSnapshot, GridWeight, HostEvent, HostFrame, HostUiJob, Keepalive,
    MAX_FRAME_BYTES, NotificationEvent, PROTOCOL_VERSION, PreferenceDelta, ProtocolError,
    ServerHello, StyledSpan, Topic, WorkspaceDelta, WorkspaceState, decode_line, encode_line,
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
                capabilities: Capabilities::default(),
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
        capabilities_v2: None,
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
            terminal: None,
        },
        ClientFrame::PersonAnswer {
            id: 3,
            target: AnswerTarget::Thread {
                thread_id: ThreadId("t1".into()),
                interaction_id: PendingInteractionId("i1".into()),
            },
            option_id: "approve".into(),
            fields: BTreeMap::from([("answer".into(), json!("yes")), ("count".into(), json!(2))]),
            receipt: None,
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
            terminal: None,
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
            terminal: None,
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

fn plain_cell(c: char) -> Cell {
    Cell::from(GridCell {
        c,
        zerowidth: Vec::new(),
        fg: GridColor::Foreground,
        bg: GridColor::Background,
        weight: GridWeight::Normal,
        italic: false,
        underline: false,
        strikeout: false,
    })
}

fn text_line(text: &str) -> Vec<Cell> {
    text.chars().map(plain_cell).collect()
}

fn text_row(text: &str) -> CompactRow {
    let cells: Vec<GridCell> = text_line(text).iter().map(GridCell::from).collect();
    CompactRow::from(cells.as_slice())
}

fn typical_grid() -> Grid {
    let accent = Cell {
        fg: Color::Ansi(Ansi::BrightCyan),
        weight: Weight::Bold,
        ..plain_cell(' ')
    };
    let lines = (0..40)
        .map(|row| {
            let mut line = text_line(&format!(
                "{row:02} cargo build --workspace --all-targets --locked: ok"
            ));
            line.resize(120, plain_cell(' '));
            for cell in &mut line[..12] {
                cell.fg = accent.fg;
                cell.weight = accent.weight;
            }
            line
        })
        .collect();
    Grid {
        lines,
        cursor: Some(Cursor {
            line: 39,
            column: 12,
        }),
        app_cursor: false,
        bracketed_paste: true,
        mouse: None,
        selection: Vec::new(),
        wrapped: vec![false; 40],
        hyperlinks: Vec::new(),
    }
}

#[test]
fn compact_grid_roundtrips_and_preserves_grid() {
    roundtrip(&CompactGrid::default());
    roundtrip(&CompactGrid::from_grid(&Grid::default()));
    let grid = sample_grid();
    let compact = CompactGrid::from_grid(&grid);
    roundtrip(&compact);
    assert_eq!(compact.to_grid(), grid);
    assert_eq!(compact.to_snapshot(), GridSnapshot::from(&grid));
    assert_eq!(compact.terminal, None);
    let mut extra = compact.clone();
    extra.terminal = Some(3);
    roundtrip(&extra);
    assert_eq!(extra.terminal, Some(3));
    assert_eq!(extra.to_grid(), grid);
}

#[test]
fn compact_grid_handles_wide_empty_and_zero_width_cells() {
    let combining = Cell {
        c: 'e',
        zerowidth: ZeroWidth::from(vec!['\u{301}', '\u{fe0f}']),
        ..plain_cell(' ')
    };
    let wide = plain_cell('中');
    let grid = Grid {
        lines: vec![
            Vec::new(),
            vec![wide.clone(), plain_cell(' '), combining.clone()],
            Vec::new(),
        ],
        ..Grid::default()
    };
    let compact = CompactGrid::from_grid(&grid);
    assert_eq!(compact.rows[0].spans, Vec::new());
    assert_eq!(compact.rows[1].spans.len(), 1);
    roundtrip(&compact);
    assert_eq!(compact.to_grid(), grid);
    let cells = compact.rows[1].to_cells();
    assert_eq!(cells[0].c, '中');
    assert_eq!(cells[2].c, 'e');
    assert_eq!(cells[2].zerowidth, vec!['\u{301}', '\u{fe0f}']);
}

#[test]
fn compact_grid_roundtrips_emoji_sequences_and_standalone_zero_width() {
    let woman = Cell {
        c: '👩',
        zerowidth: ZeroWidth::from(vec!['\u{200d}']),
        ..plain_cell(' ')
    };
    let laptop = plain_cell('💻');
    let thumb = Cell {
        c: '👍',
        zerowidth: ZeroWidth::from(vec!['\u{1f3fd}']),
        ..plain_cell(' ')
    };
    let zero_width = plain_cell('\u{200b}');
    let grid = Grid {
        lines: vec![
            vec![woman.clone(), laptop.clone()],
            vec![thumb.clone(), plain_cell('a'), zero_width.clone()],
        ],
        ..Grid::default()
    };
    let compact = CompactGrid::from_grid(&grid);
    assert_eq!(compact.rows[0].spans.len(), 1);
    assert_eq!(compact.rows[0].spans[0].text, "👩💻");
    assert_eq!(
        compact.rows[0].spans[0].zerowidth,
        vec![(0, vec!['\u{200d}'])]
    );
    assert_eq!(
        compact.rows[1].spans[0].zerowidth,
        vec![(0, vec!['\u{1f3fd}'])]
    );
    roundtrip(&compact);
    assert_eq!(compact.to_grid(), grid);
    assert_eq!(
        compact.to_grid().lines[0][0].zerowidth.as_slice(),
        &['\u{200d}']
    );
    assert_eq!(
        compact.to_grid().lines[1][0].zerowidth.as_slice(),
        &['\u{1f3fd}']
    );
    assert_eq!(compact.to_grid().lines[1][2].c, '\u{200b}');
    assert!(compact.to_grid().lines[1][2].zerowidth.is_empty());
}

#[test]
fn compact_grid_omits_zerowidth_when_empty() {
    let compact = CompactGrid::from_grid(&typical_grid());
    let encoded = encode_line(&compact).unwrap();
    assert!(!encoded.contains("zerowidth"));
}

#[test]
fn styled_span_with_inverse_swaps_colors() {
    let row = CompactRow {
        spans: vec![StyledSpan {
            text: "ab".into(),
            fg: GridColor::Rgb(1, 2, 3),
            bg: GridColor::Rgb(4, 5, 6),
            inverse: true,
            ..StyledSpan::default()
        }],
    };
    let cells = row.to_cells();
    assert_eq!(cells.len(), 2);
    for cell in cells {
        assert_eq!(cell.fg, GridColor::Rgb(4, 5, 6));
        assert_eq!(cell.bg, GridColor::Rgb(1, 2, 3));
    }
}

#[test]
fn compact_grid_diff_applies_rows_and_metadata() {
    let mut previous = CompactGrid::from_grid(&sample_grid());
    previous.terminal = Some(1);
    let mut current = previous.clone();
    current.rows[1] = CompactRow::from(
        &[
            GridCell {
                c: 'x',
                zerowidth: vec!['\u{301}'],
                fg: GridColor::Rgb(9, 8, 7),
                bg: GridColor::Ansi(GridAnsi::Blue),
                weight: GridWeight::Bold,
                italic: false,
                underline: true,
                strikeout: false,
            },
            GridCell {
                c: ' ',
                zerowidth: Vec::new(),
                fg: GridColor::Foreground,
                bg: GridColor::Background,
                weight: GridWeight::Normal,
                italic: false,
                underline: false,
                strikeout: false,
            },
        ][..],
    );
    current.meta.cursor = Some(GridCursor { line: 2, column: 9 });
    current.meta.app_cursor = false;
    current.meta.bracketed_paste = false;
    current.meta.mouse = None;
    current.meta.selection.push(GridSelection {
        line: 0,
        start: 1,
        end: 2,
    });
    current.meta.wrapped[0] = true;
    current.meta.hyperlinks.push(GridHyperlink {
        line: 2,
        start: 3,
        end: 4,
        uri: "https://example.org".into(),
    });
    let update = CompactGrid::diff(&previous, &current);
    assert_eq!(update.rows.len(), 1);
    assert_eq!(update.rows[0].row, 1);
    assert!(update.meta.is_some());
    assert_eq!(update.terminal, Some(1));
    roundtrip(&update);
    let mut applied = previous.clone();
    applied.apply(&update);
    assert_eq!(applied, current);
    assert_eq!(applied.to_grid(), current.to_grid());
    let mut by_value = previous;
    by_value.apply(update);
    assert_eq!(by_value, current);
}

#[test]
fn compact_grid_diff_resizes_and_switches_terminal() {
    let previous = CompactGrid::from_grid(&sample_grid());
    let mut shorter = previous.clone();
    shorter.terminal = Some(2);
    shorter.rows.truncate(2);
    let shrink = CompactGrid::diff(&previous, &shorter);
    assert_eq!(shrink.row_count, Some(2));
    assert_eq!(shrink.rows.len(), 0);
    let mut applied = previous.clone();
    applied.apply(&shrink);
    assert_eq!(applied, shorter);
    let mut longer = shorter.clone();
    longer.terminal = None;
    longer.rows.push(text_row("tail"));
    longer.rows.push(CompactRow::default());
    let grow = CompactGrid::diff(&shorter, &longer);
    assert_eq!(grow.row_count, Some(4));
    assert_eq!(grow.rows.len(), 2);
    assert_eq!(grow.terminal, None);
    let mut applied = shorter;
    applied.apply(&grow);
    assert_eq!(applied, longer);
}

#[test]
fn compact_grid_compresses_typical_screens_and_row_diffs() {
    let grid = typical_grid();
    let compact = CompactGrid::from_grid(&grid);
    let snapshot_len = encode_line(&GridSnapshot::from(&grid)).unwrap().len();
    let compact_len = encode_line(&compact).unwrap().len();
    assert!(
        snapshot_len > compact_len * 5,
        "snapshot {snapshot_len} vs compact {compact_len}"
    );
    let mut changed = compact.clone();
    changed.rows[20] =
        text_row("20 patched row with a short replacement message that spans the line");
    let update = CompactGrid::diff(&compact, &changed);
    assert_eq!(update.rows.len(), 1);
    let update_len = encode_line(&update).unwrap().len();
    assert!(
        snapshot_len > update_len * 20,
        "snapshot {snapshot_len} vs update {update_len}"
    );
    assert!(
        compact_len > update_len * 20,
        "compact {compact_len} vs update {update_len}"
    );
    let mut applied = compact;
    applied.apply(&update);
    assert_eq!(applied, changed);
    assert_eq!(applied.to_grid(), changed.to_grid());
}

fn sample_saved_program(name: &str, line: &str) -> SavedProgram {
    SavedProgram {
        name: name.into(),
        line: line.into(),
        pinned: false,
        acp: false,
        icon: None,
    }
}

fn sample_workspace_state() -> WorkspaceState {
    let mut project3 = sample_project();
    project3.id = ProjectId("p3".into());
    let mut environment3 = sample_environment();
    environment3.id = EnvironmentId("e3".into());
    let mut thread3 = sample_thread();
    thread3.id = ThreadId("t3".into());
    WorkspaceState {
        generation: 1,
        projects: vec![sample_project(), project3],
        environments: vec![sample_environment(), environment3],
        threads: vec![sample_thread(), thread3],
        sections: vec![
            Section {
                id: SectionId("sec1".into()),
                name: "Todo".into(),
            },
            Section {
                id: SectionId("sec3".into()),
                name: "Old".into(),
            },
        ],
        saved_programs: vec![
            sample_saved_program("one", "claude"),
            sample_saved_program("three", "codex"),
        ],
    }
}

fn sample_workspace_delta() -> WorkspaceDelta {
    let mut project1 = sample_project();
    project1.name = "kagan-renamed".into();
    let mut project2 = sample_project();
    project2.id = ProjectId("p2".into());
    project2.name = "second".into();
    let mut environment1 = sample_environment();
    environment1.branch = Some("feat/next".into());
    let mut thread1 = sample_thread();
    thread1.title = "Updated title".into();
    let mut thread2 = sample_thread();
    thread2.id = ThreadId("t2".into());
    WorkspaceDelta {
        generation: 2,
        upserted_projects: vec![project1, project2],
        removed_projects: vec![ProjectId("p3".into())],
        upserted_environments: vec![environment1],
        removed_environments: vec![EnvironmentId("e3".into())],
        upserted_threads: vec![thread1, thread2],
        removed_threads: vec![ThreadId("t3".into())],
        upserted_sections: vec![
            Section {
                id: SectionId("sec1".into()),
                name: "Renamed".into(),
            },
            Section {
                id: SectionId("sec2".into()),
                name: "New".into(),
            },
        ],
        removed_sections: vec![SectionId("sec3".into())],
        upserted_saved_programs: vec![
            sample_saved_program("one", "claude --verbose"),
            sample_saved_program("two", "codex"),
        ],
        removed_saved_programs: vec!["three".into()],
    }
}

#[test]
fn workspace_delta_roundtrips_and_applies() {
    let delta = sample_workspace_delta();
    roundtrip(&delta);
    let mut state = sample_workspace_state();
    delta.apply_delta(&mut state);
    assert_eq!(state.generation, 2);
    assert_eq!(
        state
            .projects
            .iter()
            .map(|project| project.id.clone())
            .collect::<Vec<_>>(),
        vec![ProjectId("p1".into()), ProjectId("p2".into())]
    );
    assert_eq!(state.projects[0].name, "kagan-renamed");
    assert_eq!(state.environments.len(), 1);
    assert_eq!(state.environments[0].branch.as_deref(), Some("feat/next"));
    assert_eq!(
        state
            .threads
            .iter()
            .map(|thread| thread.id.clone())
            .collect::<Vec<_>>(),
        vec![ThreadId("t1".into()), ThreadId("t2".into())]
    );
    assert_eq!(state.threads[0].title, "Updated title");
    assert_eq!(
        state
            .sections
            .iter()
            .map(|section| (section.id.clone(), section.name.clone()))
            .collect::<Vec<_>>(),
        vec![
            (SectionId("sec1".into()), "Renamed".into()),
            (SectionId("sec2".into()), "New".into()),
        ]
    );
    assert_eq!(
        state
            .saved_programs
            .iter()
            .map(|program| (program.name.clone(), program.line.clone()))
            .collect::<Vec<_>>(),
        vec![
            ("one".into(), "claude --verbose".into()),
            ("two".into(), "codex".into()),
        ]
    );
    let before = state.clone();
    let mut old_delta = delta.clone();
    old_delta.generation = 1;
    old_delta.upserted_projects.clear();
    old_delta.apply_delta(&mut state);
    assert_eq!(state, before);
}

#[test]
fn keepalive_roundtrips() {
    for keepalive in [
        Keepalive::Ping { id: 7 },
        Keepalive::Pong { id: 7 },
        Keepalive::Ping { id: u64::MAX },
    ] {
        roundtrip(&keepalive);
    }
    let outbound = serde_json::to_value(Keepalive::Ping { id: 7 }).unwrap();
    assert_eq!(outbound, json!({"type": "ping", "id": 7}));
    let reply = serde_json::to_value(Keepalive::Pong { id: 8 }).unwrap();
    assert_eq!(reply, json!({"type": "pong", "id": 8}));
}

#[test]
fn notification_and_preference_deltas_roundtrip() {
    roundtrip(&NotificationEvent {
        thread_id: ThreadId("t1".into()),
        kind: "turn_ended".into(),
        title: "Thread finished".into(),
        body: "The build passed".into(),
        at: Timestamp(1234),
    });
    roundtrip(&PreferenceDelta {
        key: "notify".into(),
        value: json!("asks"),
    });
    roundtrip(&PreferenceDelta {
        key: "sidebar-order".into(),
        value: json!({"direction": "attention", "limit": 3}),
    });
    let value = serde_json::to_value(&PreferenceDelta {
        key: "density".into(),
        value: json!("compact"),
    })
    .unwrap();
    assert_eq!(value, json!({"key": "density", "value": "compact"}));
}

#[test]
fn capabilities_roundtrip_and_default_missing_flags() {
    roundtrip(&Capabilities::default());
    roundtrip(&Capabilities {
        remote_approvals: true,
        compact_grid: true,
        workspace_deltas: true,
        extra_terminals: true,
        notifications: true,
        screen_interval_ms: Some(33),
    });
    roundtrip(&Capabilities {
        compact_grid: true,
        screen_interval_ms: None,
        ..Capabilities::default()
    });
    let parsed: Capabilities = decode_line(r#"{"compact_grid":true}"#).unwrap();
    assert!(parsed.compact_grid);
    assert!(!parsed.remote_approvals);
    assert!(!parsed.notifications);
    assert_eq!(parsed.screen_interval_ms, None);
    let parsed: Capabilities = decode_line("{}").unwrap();
    assert_eq!(parsed, Capabilities::default());
}
