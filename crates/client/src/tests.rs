use std::{collections::BTreeMap, io, sync::Arc, time::Duration};

use kg_domain::ThreadId;
use kg_protocol::{
    CompactGrid, CompactRow, DeviceScope, GridMeta, GridRowDiff, GridUpdate, HostFrame,
    NoiseHandshake, NoiseWriter, PROTOCOL_VERSION, ServerHello, SigningKeypair, StyledSpan,
    VerifyingPubkey, encode_line,
};
use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
    net::{TcpListener, TcpStream},
};

use crate::{
    NoiseClient, NoiseConfig,
    state::{CachedGrid, ClientState},
};

fn spans(text: &str) -> Vec<StyledSpan> {
    vec![StyledSpan {
        text: text.into(),
        ..StyledSpan::default()
    }]
}

#[test]
fn full_grid_reset_replaces_a_newer_cached_version() {
    let thread = ThreadId("thread".into());
    let mut state = ClientState::default();
    let mut grid = CompactGrid::default();
    grid.meta.version = 10;
    grid.rows = vec![
        CompactRow {
            spans: spans("old"),
        },
        CompactRow {
            spans: spans("stale"),
        },
    ];
    state
        .grids
        .insert((thread.clone(), None), CachedGrid::new(grid));
    let update = GridUpdate {
        full: true,
        terminal: None,
        thread_id: Some(thread.clone()),
        rows: vec![GridRowDiff {
            row: 0,
            spans: spans("reset"),
        }],
        row_count: Some(1),
        meta: Some(GridMeta {
            version: 3,
            ..GridMeta::default()
        }),
        display_offset: 0,
        history_size: 0,
        version: 3,
    };
    let outcome = state.apply_grid_update(&update);
    assert_eq!(
        outcome,
        crate::state::GridApply::Applied {
            thread_id: thread.clone(),
            terminal: None,
            version: 3,
            full: true,
        }
    );
    let grid = state.terminal_compact(&thread, None).unwrap();
    assert_eq!(grid.meta.version, 3);
    assert_eq!(grid.rows.len(), 1);
    assert_eq!(grid.rows[0].spans[0].text, "reset");
}

#[test]
fn cached_grid_arc_stays_shared_until_the_grid_changes() {
    let thread = ThreadId("thread".into());
    let mut state = ClientState::default();
    state.apply_grid_snapshot(
        &thread,
        None,
        &kg_protocol::GridSnapshot {
            version: 4,
            ..kg_protocol::GridSnapshot::default()
        },
    );
    let first = state.terminal_grid_arc(&thread, None).unwrap();
    let second = state.terminal_grid_arc(&thread, None).unwrap();
    assert!(Arc::ptr_eq(&first, &second));
    let update = GridUpdate {
        full: true,
        terminal: None,
        thread_id: Some(thread.clone()),
        rows: vec![GridRowDiff {
            row: 0,
            spans: spans("restarted"),
        }],
        row_count: Some(1),
        meta: Some(GridMeta {
            version: 4,
            ..GridMeta::default()
        }),
        display_offset: 0,
        history_size: 0,
        version: 4,
    };
    state.apply_grid_update(&update);
    let third = state.terminal_grid_arc(&thread, None).unwrap();
    assert!(
        !Arc::ptr_eq(&first, &third),
        "a same-version reset must replace the cached Arc"
    );
    assert_eq!(third.lines[0][0].c, 'r');
}

async fn read_wire_frame(
    stream: &mut (impl tokio::io::AsyncRead + Unpin),
) -> io::Result<Option<Vec<u8>>> {
    let mut prefix = [0u8; 2];
    match stream.read_exact(&mut prefix).await {
        Ok(_) => {}
        Err(error) if error.kind() == io::ErrorKind::UnexpectedEof => return Ok(None),
        Err(error) => return Err(error),
    }
    let mut frame = vec![0u8; usize::from(u16::from_be_bytes(prefix))];
    stream.read_exact(&mut frame).await?;
    Ok(Some(frame))
}

async fn write_wire_frame(
    stream: &mut (impl tokio::io::AsyncWrite + Unpin),
    frame: &[u8],
) -> io::Result<()> {
    let len = u16::try_from(frame.len()).unwrap();
    stream.write_all(&len.to_be_bytes()).await?;
    stream.write_all(frame).await?;
    stream.flush().await
}

async fn accept_ik_session(
    stream: &mut TcpStream,
    device: &SigningKeypair,
) -> kg_protocol::NoiseSession {
    let mut handshake = NoiseHandshake::accept_ik(device).unwrap();
    let first = read_wire_frame(stream).await.unwrap().unwrap();
    handshake.read_message(&first).unwrap();
    let second = handshake.write_message().unwrap();
    write_wire_frame(stream, &second).await.unwrap();
    handshake.into_session().unwrap()
}

fn empty_snapshot() -> HostFrame {
    HostFrame::Snapshot {
        generation: 1,
        projects: Vec::new(),
        threads: Vec::new(),
        environments: Vec::new(),
        sections: Vec::new(),
        saved_programs: Vec::new(),
        thread_runtimes: BTreeMap::new(),
        queued: BTreeMap::new(),
        pending_interactions: Vec::new(),
        standalone_approvals: Vec::new(),
        pending: Vec::new(),
    }
}

async fn write_noise_line(
    stream: &mut TcpStream,
    writer: &mut NoiseWriter,
    line: &str,
) -> io::Result<()> {
    let wire = writer.encrypt_message(line.as_bytes())?;
    stream.write_all(&wire).await?;
    stream.flush().await
}

async fn greeting_host(
    seed: u8,
    scope: Option<DeviceScope>,
) -> (
    std::net::SocketAddr,
    VerifyingPubkey,
    tokio::task::JoinHandle<()>,
) {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let host_device = SigningKeypair::from_seed([seed; 32]);
    let host_key = host_device.verifying_key();
    let host_id = host_key.host_id().to_string();
    let server = tokio::spawn(async move {
        let (mut stream, _) = listener.accept().await.unwrap();
        stream.set_nodelay(true).unwrap();
        let session = accept_ik_session(&mut stream, &host_device).await;
        let (_reader, mut writer) = session.split();
        let hello = format!(
            "{}\n",
            encode_line(&ServerHello {
                protocol: PROTOCOL_VERSION,
                host_id,
                version: "test".into(),
                capabilities: Vec::new(),
                scope,
            })
            .unwrap()
        );
        write_noise_line(&mut stream, &mut writer, &hello)
            .await
            .unwrap();
        let snapshot = format!("{}\n", encode_line(&empty_snapshot()).unwrap());
        write_noise_line(&mut stream, &mut writer, &snapshot)
            .await
            .unwrap();
        while read_wire_frame(&mut stream).await.unwrap().is_some() {}
    });
    (addr, host_key, server)
}

#[tokio::test]
async fn connected_client_reports_the_device_scope_from_server_hello() {
    let (addr, host_key, server) = greeting_host(17, Some(DeviceScope::Viewer)).await;
    let mut config = NoiseConfig::new(
        addr.to_string(),
        SigningKeypair::from_seed([18u8; 32]),
        host_key,
    );
    config.connect_timeout = Duration::from_secs(1);
    let client = NoiseClient::connect_noise(config).await.unwrap();
    assert_eq!(client.scope(), Some(DeviceScope::Viewer));
    client.close();
    tokio::time::timeout(Duration::from_secs(5), server)
        .await
        .expect("closing the client did not stop the server task")
        .unwrap();
}

#[tokio::test]
async fn dropping_client_without_close_stops_background_tasks() {
    let (addr, host_key, server) = greeting_host(7, None).await;
    let mut config = NoiseConfig::new(
        addr.to_string(),
        SigningKeypair::from_seed([9u8; 32]),
        host_key,
    );
    config.connect_timeout = Duration::from_secs(1);
    let client = NoiseClient::connect_noise(config).await.unwrap();
    let mut events = client.events();
    drop(client);
    tokio::time::timeout(Duration::from_secs(5), async {
        while events.recv().await.is_some() {}
    })
    .await
    .expect("dropping the client did not stop its supervisor");
    tokio::time::timeout(Duration::from_secs(5), server)
        .await
        .expect("dropping the client did not close the connection")
        .unwrap();
}

mod behavior {
    use std::{collections::BTreeMap, io, net::SocketAddr, sync::Arc, time::Duration};

    use kg_domain::{
        Event, EventKind, Op, OpError, OpResult, PendingInteractionId, PreferenceOp, QueuedMessage,
        ThreadId, ThreadOp, ThreadRuntime, Timestamp,
    };
    use kg_protocol::{
        AnswerTarget, ApprovalReceipt, ClientFrame, DeviceScope, Domain, FrameResult, GridCursor,
        GridMeta, GridRowDiff, GridSnapshot, HostEvent, HostFrame, NoiseHandshake, NoiseReader,
        NoiseWriter, PROTOCOL_VERSION, PairingUri, PreferenceDelta, ServerHello, SigningKeypair,
        Topic, WorkspaceDelta, decode_line, encode_line, redeem_payload,
    };
    use tokio::{
        io::{AsyncWriteExt as _, ReadHalf, WriteHalf},
        net::{TcpListener, TcpStream},
        sync::mpsc,
    };

    use super::{accept_ik_session, empty_snapshot, read_wire_frame, write_wire_frame};
    use crate::{
        ClientError, NoiseClient, NoiseConfig,
        policy::backoff_delay,
        state::{CachedGrid, ClientState},
        transport::MAX_OUTBOX,
    };

    const HOST_SEED: [u8; 32] = [7; 32];
    const CLIENT_SEED: [u8; 32] = [9; 32];

    #[derive(Clone)]
    enum Handshake {
        Okay {
            host_id: Option<String>,
            protocol: u32,
        },
        Refuse(OpError),
        Stall,
    }

    enum Action {
        Frame(Box<HostFrame>),
        Close,
    }

    async fn write_line(
        write: &mut WriteHalf<TcpStream>,
        writer: &mut NoiseWriter,
        frame: &impl serde::Serialize,
    ) {
        let mut line = encode_line(frame).unwrap();
        line.push('\n');
        let wire = writer.encrypt_message(line.as_bytes()).unwrap();
        write.write_all(&wire).await.unwrap();
        write.flush().await.unwrap();
    }

    async fn read_line(
        read: &mut ReadHalf<TcpStream>,
        reader: &mut NoiseReader,
    ) -> io::Result<Option<String>> {
        loop {
            let Some(frame) = read_wire_frame(read).await? else {
                return Ok(None);
            };
            if let Some(message) = reader.accept_frame(&frame, 64 * 1024 * 1024)? {
                return Ok(Some(String::from_utf8_lossy(&message).trim().to_owned()));
            }
        }
    }

    struct FakeHost {
        addr: SocketAddr,
        frames: mpsc::UnboundedReceiver<ClientFrame>,
        action: mpsc::UnboundedSender<Action>,
        _task: tokio::task::JoinHandle<()>,
    }

    impl FakeHost {
        async fn next_frame(&mut self) -> ClientFrame {
            tokio::time::timeout(Duration::from_secs(5), self.frames.recv())
                .await
                .expect("a client frame")
                .expect("frame channel open")
        }

        async fn next_topic_frame(&mut self) -> ClientFrame {
            loop {
                let frame = self.next_frame().await;
                if matches!(
                    &frame,
                    ClientFrame::Subscribe { topics, since_seq: None }
                        if topics == &vec![
                            Topic::Workspace,
                            Topic::Interactions,
                            Topic::Notifications,
                            Topic::Preferences,
                        ]
                ) {
                    continue;
                }
                return frame;
            }
        }

        fn send(&self, frame: HostFrame) {
            let _ = self.action.send(Action::Frame(Box::new(frame)));
        }

        fn close(&self) {
            let _ = self.action.send(Action::Close);
        }
    }

    async fn accept_client(
        mut stream: TcpStream,
        handshake: &Handshake,
        host_device: &SigningKeypair,
        host_id: &str,
    ) -> Option<(
        ReadHalf<TcpStream>,
        WriteHalf<TcpStream>,
        NoiseReader,
        NoiseWriter,
    )> {
        stream.set_nodelay(true).unwrap();
        let first = read_wire_frame(&mut stream).await.unwrap()?;
        let mut noise = NoiseHandshake::accept_ik(host_device).unwrap();
        noise.read_message(&first).unwrap();
        let second = noise.write_message().unwrap();
        write_wire_frame(&mut stream, &second).await.unwrap();
        let session = noise.into_session().unwrap();
        let (mut reader, mut writer) = session.split();
        let (mut read, mut write) = tokio::io::split(stream);
        let Ok(Some(_hello)) = read_line(&mut read, &mut reader).await else {
            return None;
        };
        match handshake {
            Handshake::Refuse(error) => {
                write_line(&mut write, &mut writer, error).await;
                return None;
            }
            Handshake::Okay {
                host_id: id,
                protocol,
            } => {
                write_line(
                    &mut write,
                    &mut writer,
                    &ServerHello {
                        protocol: *protocol,
                        host_id: id.clone().unwrap_or_else(|| host_id.to_owned()),
                        version: "test".into(),
                        capabilities: Vec::new(),
                        scope: None,
                    },
                )
                .await;
                if *protocol != PROTOCOL_VERSION {
                    return None;
                }
                write_line(&mut write, &mut writer, &empty_snapshot()).await;
            }
            Handshake::Stall => unreachable!(),
        }
        Some((read, write, reader, writer))
    }

    async fn spawn_host(handshake: Handshake) -> FakeHost {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let (frames_tx, frames_rx) = mpsc::unbounded_channel();
        let (action_tx, mut action_rx) = mpsc::unbounded_channel::<Action>();
        let host_device = SigningKeypair::from_seed(HOST_SEED);
        let host_id = host_device.verifying_key().host_id().to_string();
        let task = tokio::spawn(async move {
            loop {
                let Ok((stream, _)) = listener.accept().await else {
                    return;
                };
                if matches!(handshake, Handshake::Stall) {
                    tokio::time::sleep(Duration::from_secs(5)).await;
                    return;
                }
                let Some((mut read, mut write, mut reader, mut writer)) =
                    accept_client(stream, &handshake, &host_device, &host_id).await
                else {
                    continue;
                };
                loop {
                    tokio::select! {
                        line = read_line(&mut read, &mut reader) => {
                            let Ok(Some(line)) = line else { break };
                            let Ok(frame) = decode_line::<ClientFrame>(&line) else { continue };
                            let grid_id = match &frame {
                                ClientFrame::Grid { id, .. } => Some(*id),
                                _ => None,
                            };
                            let preference_reply = match &frame {
                                ClientFrame::Dispatch { id, op } => match op.as_ref() {
                                    Op::Preference(PreferenceOp::Get { key }) => {
                                        Some((*id, serde_json::json!(key)))
                                    }
                                    Op::Preference(PreferenceOp::Set { value, .. }) => {
                                        Some((*id, value.clone()))
                                    }
                                    _ => None,
                                },
                                _ => None,
                            };
                            let _ = frames_tx.send(frame);
                            if let Some(id) = grid_id {
                                write_line(
                                    &mut write,
                                    &mut writer,
                                    &HostFrame::Grid {
                                        id,
                                        grid: Some(GridSnapshot::default()),
                                    },
                                )
                                .await;
                            }
                            if let Some((id, value)) = preference_reply {
                                write_line(
                                    &mut write,
                                    &mut writer,
                                    &HostFrame::Reply {
                                        id,
                                        result: FrameResult::Ok(Box::new(OpResult::Setting(value))),
                                    },
                                )
                                .await;
                            }
                        }
                        action = action_rx.recv() => {
                            match action {
                                Some(Action::Frame(frame)) => {
                                    write_line(&mut write, &mut writer, frame.as_ref()).await;
                                }
                                Some(Action::Close) | None => break,
                            }
                        }
                    }
                }
            }
        });
        FakeHost {
            addr,
            frames: frames_rx,
            action: action_tx,
            _task: task,
        }
    }

    fn host_key() -> kg_protocol::VerifyingPubkey {
        SigningKeypair::from_seed(HOST_SEED).verifying_key()
    }

    fn client_config(addr: SocketAddr) -> NoiseConfig {
        let mut config = NoiseConfig::new(
            addr.to_string(),
            SigningKeypair::from_seed(CLIENT_SEED),
            host_key(),
        );
        config.connect_timeout = Duration::from_millis(500);
        config.reconnect_delay = Duration::from_millis(50);
        config
    }

    async fn connect(addr: SocketAddr) -> NoiseClient {
        NoiseClient::connect_noise(client_config(addr))
            .await
            .unwrap()
    }

    async fn await_event(
        events: &mut crate::EventStream,
        label: &str,
        mut matches: impl FnMut(&crate::ClientEvent) -> bool,
    ) {
        tokio::time::timeout(Duration::from_secs(5), async {
            loop {
                let event = events.recv().await;
                if event.as_ref().is_some_and(&mut matches) {
                    return;
                }
            }
        })
        .await
        .unwrap_or_else(|_| panic!("timed out waiting for {label}"));
    }

    async fn connect_closing(
        host: &FakeHost,
        configure: impl FnOnce(&mut NoiseConfig),
    ) -> (NoiseClient, crate::EventStream) {
        let mut config = client_config(host.addr);
        configure(&mut config);
        let client = NoiseClient::connect_noise(config).await.unwrap();
        let mut events = client.events();
        host.close();
        await_event(&mut events, "disconnected", |event| {
            matches!(event, crate::ClientEvent::Disconnected { .. })
        })
        .await;
        (client, events)
    }

    fn notify_get() -> Op {
        Op::Preference(PreferenceOp::Get {
            key: "notify".to_owned(),
        })
    }

    async fn prime_notify(host: &mut FakeHost, client: &NoiseClient) {
        let _initial_subscribe = host.next_frame().await;
        assert_eq!(
            client.dispatch(notify_get()).await.unwrap(),
            OpResult::Setting(serde_json::json!("notify"))
        );
        assert!(matches!(
            host.next_frame().await,
            ClientFrame::Dispatch { .. }
        ));
        assert_eq!(
            client.dispatch(notify_get()).await.unwrap(),
            OpResult::Setting(serde_json::json!("notify"))
        );
        assert!(host.frames.try_recv().is_err(), "cached read sent an RPC");
    }

    #[tokio::test]
    async fn auth_refusal_is_reported_as_a_host_error() {
        let host = spawn_host(Handshake::Refuse(OpError::Invalid(
            "invalid host token".into(),
        )))
        .await;
        let error = NoiseClient::connect_noise(client_config(host.addr))
            .await
            .unwrap_err();
        assert!(
            matches!(error, crate::ClientError::Host(OpError::Invalid(ref message)) if message == "invalid host token"),
            "{error:?}"
        );
    }

    #[tokio::test]
    async fn host_id_mismatch_is_rejected() {
        let host = spawn_host(Handshake::Okay {
            host_id: Some("another-host".into()),
            protocol: PROTOCOL_VERSION,
        })
        .await;
        let error = NoiseClient::connect_noise(client_config(host.addr))
            .await
            .unwrap_err();
        assert!(
            matches!(error, crate::ClientError::HostMismatch),
            "{error:?}"
        );
    }

    #[tokio::test]
    async fn protocol_version_mismatch_is_rejected() {
        let host = spawn_host(Handshake::Okay {
            host_id: None,
            protocol: PROTOCOL_VERSION + 1,
        })
        .await;
        let error = NoiseClient::connect_noise(client_config(host.addr))
            .await
            .unwrap_err();
        assert!(
            matches!(error, crate::ClientError::ProtocolVersion { found } if found == PROTOCOL_VERSION + 1),
            "{error:?}"
        );
    }

    #[tokio::test]
    async fn stalled_handshake_times_out() {
        let host = spawn_host(Handshake::Stall).await;
        let mut config = client_config(host.addr);
        config.connect_timeout = Duration::from_millis(60);
        let error = NoiseClient::connect_noise(config).await.unwrap_err();
        assert!(matches!(error, crate::ClientError::Timeout), "{error:?}");
    }

    async fn wait_workspace(events: &mut crate::EventStream, generation: u64, delta: bool) {
        tokio::time::timeout(Duration::from_secs(5), async {
            loop {
                if let Some(crate::ClientEvent::Workspace {
                    generation: seen,
                    delta: seen_delta,
                }) = events.recv().await
                    && seen == generation
                    && seen_delta == delta
                {
                    return;
                }
            }
        })
        .await
        .expect("workspace event");
    }

    #[tokio::test]
    async fn workspace_events_update_thread_runtimes_and_queued_live() {
        let host = spawn_host(Handshake::Okay {
            host_id: None,
            protocol: PROTOCOL_VERSION,
        })
        .await;
        let client = connect(host.addr).await;
        let mut events = client.events();
        let thread = ThreadId("thr_live".into());
        host.send(HostFrame::Event(HostEvent::WorkspaceChanged {
            generation: 2,
            projects: Vec::new(),
            threads: Vec::new(),
            environments: Vec::new(),
            sections: Vec::new(),
            saved_programs: Vec::new(),
            thread_runtimes: BTreeMap::from([(
                thread.clone(),
                ThreadRuntime {
                    busy: true,
                    extras: vec![2],
                    ..ThreadRuntime::default()
                },
            )]),
            queued: BTreeMap::from([(
                thread.clone(),
                vec![QueuedMessage {
                    id: 1,
                    text: "waiting".into(),
                    attachments: Vec::new(),
                    origin: None,
                }],
            )]),
        }));
        wait_workspace(&mut events, 2, false).await;
        let snapshot = client.snapshot();
        assert!(snapshot.thread_runtimes[&thread].busy);
        assert_eq!(snapshot.thread_runtimes[&thread].extras, vec![2]);
        assert_eq!(snapshot.queued[&thread].len(), 1);

        host.send(HostFrame::Event(HostEvent::WorkspaceDelta(
            WorkspaceDelta {
                generation: 3,
                upserted_thread_runtimes: BTreeMap::from([(
                    thread.clone(),
                    ThreadRuntime {
                        resting: true,
                        ..ThreadRuntime::default()
                    },
                )]),
                removed_queued: vec![thread.clone()],
                ..WorkspaceDelta::default()
            },
        )));
        wait_workspace(&mut events, 3, true).await;
        let snapshot = client.snapshot();
        assert!(snapshot.thread_runtimes[&thread].resting);
        assert!(!snapshot.queued.contains_key(&thread));
        client.close();
    }

    #[tokio::test]
    async fn preference_changes_do_not_trigger_get_rpcs() {
        let host = spawn_host(Handshake::Okay {
            host_id: None,
            protocol: PROTOCOL_VERSION,
        })
        .await;
        let client = connect(host.addr).await;
        let mut host = host;
        let _initial_subscribe = host.next_frame().await;
        let keys: Vec<String> = (0..31).map(|index| format!("pref-{index}")).collect();
        for key in &keys {
            let result = client
                .dispatch(Op::Preference(PreferenceOp::Get { key: key.clone() }))
                .await
                .unwrap();
            assert_eq!(result, OpResult::Setting(serde_json::json!(key)));
            let frame = host.next_frame().await;
            assert!(matches!(frame, ClientFrame::Dispatch { .. }));
        }
        let mut events = client.events();
        host.send(HostFrame::Event(HostEvent::PreferenceChanged(
            PreferenceDelta {
                key: keys[0].clone(),
                value: serde_json::json!("changed"),
            },
        )));
        tokio::time::timeout(Duration::from_secs(5), async {
            loop {
                if matches!(
                    events.recv().await,
                    Some(crate::ClientEvent::Preference { .. })
                ) {
                    return;
                }
            }
        })
        .await
        .expect("preference event");
        for (index, key) in keys.iter().enumerate() {
            let result = client
                .dispatch(Op::Preference(PreferenceOp::Get { key: key.clone() }))
                .await
                .unwrap();
            let expected = if index == 0 {
                serde_json::json!("changed")
            } else {
                serde_json::json!(key)
            };
            assert_eq!(result, OpResult::Setting(expected));
        }
        assert!(
            host.frames.try_recv().is_err(),
            "cached preference reads must not send RPCs"
        );
        client.close();
    }

    #[tokio::test]
    async fn lagged_clears_cached_shared_preferences() {
        let mut host = spawn_host(Handshake::Okay {
            host_id: None,
            protocol: PROTOCOL_VERSION,
        })
        .await;
        let client = connect(host.addr).await;
        prime_notify(&mut host, &client).await;
        let mut events = client.events();
        host.send(HostFrame::Event(HostEvent::Lagged { skipped: 1 }));
        await_event(&mut events, "lagged event", |event| {
            matches!(event, crate::ClientEvent::Lagged { skipped: 1 })
        })
        .await;
        assert_eq!(
            client.dispatch(notify_get()).await.unwrap(),
            OpResult::Setting(serde_json::json!("notify"))
        );
        assert!(
            matches!(host.next_topic_frame().await, ClientFrame::Dispatch { .. }),
            "lagged cache stayed stale"
        );
        client.close();
    }

    #[tokio::test]
    async fn reconnect_clears_cached_shared_preferences() {
        let mut host = spawn_host(Handshake::Okay {
            host_id: None,
            protocol: PROTOCOL_VERSION,
        })
        .await;
        let client = connect(host.addr).await;
        prime_notify(&mut host, &client).await;
        let mut events = client.events();
        client.reconnect().unwrap();
        await_event(&mut events, "reconnected event", |event| {
            matches!(event, crate::ClientEvent::Connected { .. })
        })
        .await;
        assert_eq!(
            client.dispatch(notify_get()).await.unwrap(),
            OpResult::Setting(serde_json::json!("notify"))
        );
        assert!(
            matches!(host.next_topic_frame().await, ClientFrame::Dispatch { .. }),
            "reconnect kept the stale preference cache"
        );
        client.close();
    }

    #[tokio::test]
    async fn device_local_preferences_are_never_cached() {
        let mut host = spawn_host(Handshake::Okay {
            host_id: None,
            protocol: PROTOCOL_VERSION,
        })
        .await;
        let client = connect(host.addr).await;
        let _initial_subscribe = host.next_frame().await;
        let key = "density".to_owned();
        for _ in 0..2 {
            assert_eq!(
                client
                    .dispatch(Op::Preference(PreferenceOp::Get { key: key.clone() }))
                    .await
                    .unwrap(),
                OpResult::Setting(serde_json::json!("density"))
            );
            assert!(
                matches!(host.next_frame().await, ClientFrame::Dispatch { .. }),
                "device-local preference was cached"
            );
        }
        client.close();
    }

    #[tokio::test]
    async fn lagged_resubscribes_threads_and_terminals_and_requests_full_grids() {
        let mut host = spawn_host(Handshake::Okay {
            host_id: None,
            protocol: PROTOCOL_VERSION,
        })
        .await;
        let client = connect(host.addr).await;
        let mut events = client.events();
        let thread = ThreadId("thr_lagged".into());
        client.subscribe_thread(thread.clone(), Some(5)).unwrap();
        let frame = host.next_topic_frame().await;
        assert!(matches!(
            frame,
            ClientFrame::Subscribe { topics, since_seq: Some(5) }
                if topics == vec![Topic::ThreadEvents { thread_id: thread.clone() }]
        ));
        client
            .subscribe_terminal(thread.clone(), Some(2))
            .await
            .unwrap();
        let first = host.next_topic_frame().await;
        assert!(matches!(first, ClientFrame::Subscribe { .. }));
        let second = host.next_topic_frame().await;
        assert!(matches!(
            second,
            ClientFrame::Grid {
                terminal: Some(2),
                ..
            }
        ));
        host.send(HostFrame::Event(HostEvent::Lagged { skipped: 4 }));
        let mut resubscribed_thread = false;
        let mut resubscribed_terminal = false;
        let mut requested_grid = false;
        for _ in 0..3 {
            match host.next_topic_frame().await {
                ClientFrame::Subscribe {
                    topics,
                    since_seq: Some(5),
                } if topics
                    == vec![Topic::ThreadEvents {
                        thread_id: thread.clone(),
                    }] =>
                {
                    resubscribed_thread = true;
                }
                ClientFrame::Subscribe {
                    topics,
                    since_seq: None,
                } if topics.contains(&Topic::TerminalScreen {
                    thread_id: thread.clone(),
                }) =>
                {
                    resubscribed_terminal = true;
                }
                ClientFrame::Grid {
                    terminal: Some(2), ..
                } => requested_grid = true,
                other => panic!("unexpected resubscribe frame: {other:?}"),
            }
        }
        assert!(resubscribed_thread, "thread subscription was not restored");
        assert!(
            resubscribed_terminal,
            "terminal subscription was not restored"
        );
        assert!(requested_grid, "terminal grid was not requested");
        let saw_lagged = tokio::time::timeout(Duration::from_secs(5), async {
            loop {
                if matches!(
                    events.recv().await,
                    Some(crate::ClientEvent::Lagged { skipped: 4 })
                ) {
                    return true;
                }
            }
        })
        .await
        .unwrap();
        assert!(saw_lagged);
        client.close();
    }

    #[tokio::test]
    async fn thread_subscription_tracks_its_cursor_and_replays_after_lag() {
        let mut host = spawn_host(Handshake::Okay {
            host_id: None,
            protocol: PROTOCOL_VERSION,
        })
        .await;
        let client = connect(host.addr).await;
        let thread = ThreadId("thr_cursor".into());
        client.subscribe_thread(thread.clone(), Some(3)).unwrap();
        assert!(matches!(
            host.next_topic_frame().await,
            ClientFrame::Subscribe {
                since_seq: Some(3),
                ..
            }
        ));
        let event = Event {
            thread_id: thread.clone(),
            seq: 9,
            at: Timestamp(1),
            kind: EventKind::Idle,
        };
        host.send(HostFrame::Event(HostEvent::ThreadEvent {
            thread_id: thread.clone(),
            event: Box::new(event),
        }));
        let mut events = client.events();
        let _ = tokio::time::timeout(Duration::from_secs(5), async {
            loop {
                if matches!(
                    events.recv().await,
                    Some(crate::ClientEvent::ThreadEvent { .. })
                ) {
                    return;
                }
            }
        })
        .await;
        host.send(HostFrame::Event(HostEvent::Lagged { skipped: 1 }));
        let mut saw = false;
        if let ClientFrame::Subscribe {
            topics,
            since_seq: Some(9),
        } = host.next_topic_frame().await
        {
            assert_eq!(
                topics,
                vec![Topic::ThreadEvents {
                    thread_id: thread.clone()
                }]
            );
            saw = true;
        }
        assert!(saw, "resubscribe did not replay from the tracked cursor");
        client.close();
    }

    #[tokio::test]
    async fn terminal_grid_request_publishes_a_full_terminal_event() {
        let host = spawn_host(Handshake::Okay {
            host_id: None,
            protocol: PROTOCOL_VERSION,
        })
        .await;
        let client = connect(host.addr).await;
        let mut events = client.events();
        let thread = ThreadId("thr_term".into());
        client
            .subscribe_terminal(thread.clone(), None)
            .await
            .unwrap();
        let event = tokio::time::timeout(Duration::from_secs(5), async {
            loop {
                if let Some(event @ crate::ClientEvent::Terminal { .. }) = events.recv().await {
                    return event;
                }
            }
        })
        .await
        .unwrap();
        assert!(matches!(
            event,
            crate::ClientEvent::Terminal { thread_id, terminal: None, full: true, .. }
                if thread_id == thread
        ));
        client.close();
    }

    #[tokio::test]
    async fn orphan_partial_grid_update_requests_a_full_grid() {
        let mut host = spawn_host(Handshake::Okay {
            host_id: None,
            protocol: PROTOCOL_VERSION,
        })
        .await;
        let client = connect(host.addr).await;
        let thread = ThreadId("thr_orphan_request".into());
        let update = kg_protocol::GridUpdate {
            thread_id: Some(thread.clone()),
            terminal: None,
            full: false,
            rows: Vec::new(),
            row_count: None,
            meta: None,
            display_offset: 0,
            history_size: 0,
            version: 1,
        };
        host.send(HostFrame::Event(kg_protocol::HostEvent::GridUpdate(update)));
        let frame = host.next_topic_frame().await;
        assert!(
            matches!(
                frame,
                ClientFrame::Grid {
                    thread_id: ref seen,
                    terminal: None,
                    ..
                } if *seen == thread
            ),
            "an orphaned grid update did not ask for a full grid: {frame:?}"
        );
        client.close();
    }

    #[tokio::test]
    async fn stale_session_receipt_is_dropped_from_the_outbox_on_reconnect() {
        let mut host = spawn_host(Handshake::Okay {
            host_id: None,
            protocol: PROTOCOL_VERSION,
        })
        .await;
        let (client, mut events) = connect_closing(&host, |config| {
            config.reconnect_delay = Duration::from_millis(200);
        })
        .await;
        let device = SigningKeypair::from_seed(CLIENT_SEED);
        let mut receipt = ApprovalReceipt {
            host_id: host_key().host_id(),
            handshake_hash: [0; 32],
            interaction_id: "appr_old".into(),
            action: "answer".into(),
            thread_id: String::new(),
            prompt_digest: [1; 32],
            option_id: "approve".into(),
            fields_digest: [2; 32],
            detail_digest: kg_protocol::detail_digest(None),
            device_id: device.verifying_key().device_id(),
            signature: String::new(),
        };
        receipt.sign(&device);
        let rejected = tokio::spawn({
            let client = client.clone();
            async move {
                client
                    .answer_with_receipt(
                        AnswerTarget::Standalone {
                            interaction_id: PendingInteractionId("appr_old".into()),
                        },
                        "approve",
                        BTreeMap::new(),
                        receipt,
                    )
                    .await
            }
        });
        let result = tokio::time::timeout(Duration::from_secs(5), rejected)
            .await
            .expect("answer settles")
            .unwrap();
        assert!(
            matches!(result, Err(crate::ClientError::Disconnected)),
            "{result:?}"
        );
        tokio::time::timeout(Duration::from_secs(5), async {
            loop {
                if matches!(
                    events.recv().await,
                    Some(crate::ClientEvent::Connected { .. })
                ) {
                    return;
                }
            }
        })
        .await
        .unwrap();
        let frame = host.next_frame().await;
        assert!(
            matches!(frame, ClientFrame::Subscribe { .. }),
            "a stale receipt reached the new session: {frame:?}"
        );
        client.close();
    }

    #[test]
    fn partial_resize_and_cursor_grid_diff_is_not_treated_as_full() {
        let thread = ThreadId("thr_grid".into());
        let mut state = ClientState::default();
        let mut grid = kg_protocol::CompactGrid::default();
        grid.meta.version = 10;
        grid.rows = vec![
            kg_protocol::CompactRow {
                spans: vec![kg_protocol::StyledSpan {
                    text: "old zero".into(),
                    ..kg_protocol::StyledSpan::default()
                }],
            },
            kg_protocol::CompactRow {
                spans: vec![kg_protocol::StyledSpan {
                    text: "old one".into(),
                    ..kg_protocol::StyledSpan::default()
                }],
            },
        ];
        state
            .grids
            .insert((thread.clone(), None), CachedGrid::new(grid));
        let update = kg_protocol::GridUpdate {
            full: false,
            terminal: None,
            thread_id: Some(thread.clone()),
            rows: vec![GridRowDiff {
                row: 1,
                spans: vec![kg_protocol::StyledSpan {
                    text: "new one".into(),
                    ..kg_protocol::StyledSpan::default()
                }],
            }],
            row_count: Some(3),
            meta: Some(GridMeta {
                version: 11,
                cursor: Some(GridCursor { line: 1, column: 2 }),
                ..GridMeta::default()
            }),
            display_offset: 0,
            history_size: 0,
            version: 11,
        };
        let outcome = state.apply_grid_update(&update);
        assert_eq!(
            outcome,
            crate::state::GridApply::Applied {
                thread_id: thread.clone(),
                terminal: None,
                version: 11,
                full: false,
            }
        );
        let grid = state.terminal_compact(&thread, None).unwrap();
        assert_eq!(grid.rows.len(), 3);
        assert_eq!(grid.meta.cursor, Some(GridCursor { line: 1, column: 2 }));
        assert_eq!(grid.rows[1].spans[0].text, "new one");
        assert_eq!(grid.rows[0].spans[0].text, "old zero");
    }

    #[test]
    fn stale_partial_grid_diff_is_ignored() {
        let thread = ThreadId("thr_stale".into());
        let mut state = ClientState::default();
        let mut grid = kg_protocol::CompactGrid::default();
        grid.meta.version = 10;
        grid.rows = vec![kg_protocol::CompactRow::default(); 2];
        state
            .grids
            .insert((thread.clone(), None), CachedGrid::new(grid));
        let update = kg_protocol::GridUpdate {
            full: false,
            terminal: None,
            thread_id: Some(thread.clone()),
            rows: Vec::new(),
            row_count: Some(9),
            meta: Some(GridMeta {
                version: 9,
                cursor: Some(GridCursor { line: 0, column: 0 }),
                ..GridMeta::default()
            }),
            display_offset: 0,
            history_size: 0,
            version: 9,
        };
        assert_eq!(
            state.apply_grid_update(&update),
            crate::state::GridApply::Ignored
        );
        let grid = state.terminal_compact(&thread, None).unwrap();
        assert_eq!(grid.rows.len(), 2);
        assert_eq!(grid.meta.version, 10);

        let orphan = ThreadId("thr_orphan".into());
        let orphan_update = kg_protocol::GridUpdate {
            thread_id: Some(orphan.clone()),
            terminal: None,
            full: false,
            rows: vec![],
            row_count: None,
            meta: None,
            display_offset: 0,
            history_size: 0,
            version: 1,
        };
        assert_eq!(
            state.apply_grid_update(&orphan_update),
            crate::state::GridApply::NeedFull {
                thread_id: orphan.clone(),
                terminal: None,
            }
        );
        assert!(state.terminal_compact(&orphan, None).is_none());
    }

    #[test]
    fn backoff_grows_with_attempts_and_stays_within_its_jitter_bound() {
        let base = Duration::from_millis(200);
        let mut last = Duration::ZERO;
        for attempt in 0..7 {
            let first = backoff_delay(base, attempt);
            let second = backoff_delay(base, attempt);
            let scaled = base
                .saturating_mul(1_u32 << attempt.min(6))
                .min(Duration::from_secs(30));
            assert!(first >= scaled, "{attempt}: {first:?} < {scaled:?}");
            assert!(first <= scaled + base / 2 + Duration::from_millis(1));
            assert!(second <= scaled + base / 2 + Duration::from_millis(1));
            assert!(first >= last, "delay shrank at attempt {attempt}");
            last = scaled;
        }
    }

    #[tokio::test]
    async fn noise_rekey_frame_keeps_the_stream_in_sync() {
        let client_key = SigningKeypair::from_seed([21; 32]);
        let server_key = SigningKeypair::from_seed([22; 32]);
        let client = Arc::new(());
        let _ = client;
        let mut initiator =
            NoiseHandshake::connect_ik(&client_key, &server_key.verifying_key()).unwrap();
        let mut responder = NoiseHandshake::accept_ik(&server_key).unwrap();
        let first = initiator.write_message().unwrap();
        responder.read_message(&first).unwrap();
        let second = responder.write_message().unwrap();
        initiator.read_message(&second).unwrap();
        let (mut client_reader, mut client_writer) = initiator.into_session().unwrap().split();
        let (mut server_reader, mut server_writer) = responder.into_session().unwrap().split();
        let rekey = server_writer.rekey().unwrap();
        let mut offset = 0;
        while offset < rekey.len() {
            let len = usize::from(u16::from_be_bytes([rekey[offset], rekey[offset + 1]]));
            let frame = &rekey[offset + 2..offset + 2 + len];
            assert!(client_reader.accept_frame(frame, 1024).unwrap().is_none());
            offset += 2 + len;
        }
        let wire = server_writer.encrypt_message(b"after rekey").unwrap();
        let mut offset = 0;
        let mut decrypted = None;
        while offset < wire.len() {
            let len = usize::from(u16::from_be_bytes([wire[offset], wire[offset + 1]]));
            let frame = &wire[offset + 2..offset + 2 + len];
            if let Some(message) = client_reader.accept_frame(frame, 1024).unwrap() {
                decrypted = Some(message);
            }
            offset += 2 + len;
        }
        assert_eq!(decrypted, Some(b"after rekey".to_vec()));
        let client_wire = client_writer.encrypt_message(b"from client").unwrap();
        let mut offset = 0;
        let mut got = None;
        while offset < client_wire.len() {
            let len = usize::from(u16::from_be_bytes([
                client_wire[offset],
                client_wire[offset + 1],
            ]));
            let frame = &client_wire[offset + 2..offset + 2 + len];
            if let Some(message) = server_reader.accept_frame(frame, 1024).unwrap() {
                got = Some(message);
            }
            offset += 2 + len;
        }
        assert_eq!(got, Some(b"from client".to_vec()));
    }

    #[test]
    fn noise_config_uses_15s_ping_5s_pong_and_request_timeout() {
        let config = NoiseConfig::new(
            "127.0.0.1:1",
            SigningKeypair::from_seed(CLIENT_SEED),
            host_key(),
        );
        assert_eq!(config.ping_interval, Duration::from_secs(15));
        assert_eq!(config.pong_timeout, Duration::from_secs(5));
        assert_eq!(config.request_timeout, Duration::from_secs(30));
    }

    #[tokio::test]
    async fn pair_tries_every_endpoint_until_one_answers() {
        let device_seed = [11; 32];
        let device = SigningKeypair::from_seed(device_seed);
        let host_device = SigningKeypair::from_seed([12; 32]);
        let host_key = host_device.verifying_key();
        let host_id = host_key.host_id();
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let good = listener.local_addr().unwrap();
        let dead = {
            let socket = TcpListener::bind("127.0.0.1:0").await.unwrap();
            socket.local_addr().unwrap()
        };
        let ticket = "00ff".to_owned();
        let uri = PairingUri {
            host_id,
            ticket: ticket.clone(),
            endpoints: vec![dead.to_string(), good.to_string()],
        };
        let expected_id = device.verifying_key().device_id().to_string();
        let server = tokio::spawn(async move {
            let (mut stream, _) = listener.accept().await.unwrap();
            stream.set_nodelay(true).unwrap();
            let session = accept_ik_session(&mut stream, &host_device).await;
            let hash = session.handshake_hash();
            let (mut reader, mut writer) = session.split();
            let frame = loop {
                let frame = read_wire_frame(&mut stream).await.unwrap().unwrap();
                if let Some(message) = reader.accept_frame(&frame, 1024 * 1024).unwrap() {
                    break String::from_utf8(message).unwrap();
                }
            };
            let ClientFrame::PairRedeem {
                id,
                ticket,
                device_id,
                label,
                signature,
            } = decode_line::<ClientFrame>(&frame).unwrap()
            else {
                panic!("expected pair redeem");
            };
            assert_eq!(ticket, "00ff");
            assert_eq!(label, "phone");
            let parsed = device_id.parse().unwrap();
            let payload = redeem_payload(&hash, &ticket, &parsed, &label);
            let signature: [u8; 64] = kg_domain::hex::decode(&signature)
                .unwrap()
                .try_into()
                .unwrap();
            SigningKeypair::from_seed(device_seed)
                .verifying_key()
                .verify_strict(Domain::PairRedeem, &payload, &signature)
                .unwrap();
            let reply = HostFrame::PairRedeemed {
                id,
                host_id: host_id.to_string(),
                device_id,
                scope: DeviceScope::Viewer,
            };
            let mut line = encode_line(&reply).unwrap();
            line.push('\n');
            let wire = writer.encrypt_message(line.as_bytes()).unwrap();
            stream.write_all(&wire).await.unwrap();
            stream.flush().await.unwrap();
        });
        let outcome = NoiseClient::pair(&uri, &device, "phone").await.unwrap();
        assert_eq!(outcome.endpoint, good.to_string());
        assert_eq!(outcome.host_id, host_id.to_string());
        assert_eq!(outcome.device_id, expected_id);
        assert_eq!(outcome.scope, DeviceScope::Viewer);
        server.await.unwrap();

        let empty = PairingUri {
            host_id,
            ticket,
            endpoints: Vec::new(),
        };
        assert!(matches!(
            NoiseClient::pair(&empty, &device, "phone").await,
            Err(ClientError::NoEndpoint)
        ));
    }

    #[tokio::test]
    async fn missing_pong_disconnects_and_matching_pongs_keep_the_session() {
        let mut host = spawn_host(Handshake::Okay {
            host_id: None,
            protocol: PROTOCOL_VERSION,
        })
        .await;
        let mut config = client_config(host.addr);
        config.ping_interval = Duration::from_millis(40);
        config.pong_timeout = Duration::from_millis(60);
        config.reconnect_delay = Duration::from_secs(60);
        let client = NoiseClient::connect_noise(config).await.unwrap();
        let mut events = client.events();
        let mut pings = 0;
        while pings < 2 {
            if let ClientFrame::Ping { seq } = host.next_frame().await {
                host.send(HostFrame::Pong { seq });
                pings += 1;
            }
        }
        assert!(client.is_connected());
        loop {
            if matches!(
                events.recv().await,
                Some(crate::ClientEvent::Disconnected { reason }) if reason.contains("pong timeout")
            ) {
                break;
            }
        }
        assert!(!client.is_connected());
        client.close();
    }

    #[tokio::test]
    async fn request_timeout_fails_a_host_that_never_replies() {
        let mut host = spawn_host(Handshake::Okay {
            host_id: None,
            protocol: PROTOCOL_VERSION,
        })
        .await;
        let mut config = client_config(host.addr);
        config.request_timeout = Duration::from_millis(60);
        config.ping_interval = Duration::from_secs(60);
        let client = NoiseClient::connect_noise(config).await.unwrap();
        let task = tokio::spawn({
            let client = client.clone();
            async move { client.dispatch(Op::Sidebar).await }
        });
        let frame = host.next_topic_frame().await;
        assert!(matches!(frame, ClientFrame::Dispatch { .. }));
        let result = tokio::time::timeout(Duration::from_secs(2), task)
            .await
            .unwrap()
            .unwrap();
        assert!(matches!(result, Err(ClientError::Timeout)), "{result:?}");
        client.close();
    }

    #[tokio::test]
    async fn unsubscribe_clears_subscriptions_grids_and_reconnect_state() {
        let mut host = spawn_host(Handshake::Okay {
            host_id: None,
            protocol: PROTOCOL_VERSION,
        })
        .await;
        let mut config = client_config(host.addr);
        config.reconnect_delay = Duration::from_millis(20);
        let client = NoiseClient::connect_noise(config).await.unwrap();
        let thread = ThreadId("thr_unsubscribe".into());
        client.subscribe_thread(thread.clone(), None).unwrap();
        assert!(matches!(
            host.next_topic_frame().await,
            ClientFrame::Subscribe {
                topics,
                since_seq: None,
            } if topics == vec![Topic::ThreadEvents { thread_id: thread.clone() }]
        ));
        client
            .subscribe_terminal(thread.clone(), None)
            .await
            .unwrap();
        assert!(client.terminal_compact(&thread, None).is_some());
        let mut saw_subscribe = false;
        let mut saw_grid = false;
        while !saw_subscribe || !saw_grid {
            match host.next_frame().await {
                ClientFrame::Subscribe { topics, .. }
                    if topics
                        == vec![Topic::TerminalScreen {
                            thread_id: thread.clone(),
                        }] =>
                {
                    saw_subscribe = true;
                }
                ClientFrame::Grid { .. } => saw_grid = true,
                other => panic!("unexpected terminal frame: {other:?}"),
            }
        }
        let unsub_thread = tokio::spawn({
            let client = client.clone();
            let thread = thread.clone();
            async move { client.unsubscribe_thread(thread) }
        });
        assert!(unsub_thread.await.unwrap().is_ok());
        assert!(matches!(
            host.next_frame().await,
            ClientFrame::Unsubscribe { topics }
                if topics == vec![Topic::ThreadEvents { thread_id: thread.clone() }]
        ));
        client.unsubscribe_terminal(thread.clone(), None).unwrap();
        assert!(matches!(
            host.next_frame().await,
            ClientFrame::Unsubscribe { topics }
                if topics == vec![Topic::TerminalScreen { thread_id: thread.clone() }]
        ));
        assert!(client.terminal_compact(&thread, None).is_none());
        client.reconnect().unwrap();
        let mut events = client.events();
        loop {
            if matches!(
                events.recv().await,
                Some(crate::ClientEvent::Connected { .. })
            ) {
                break;
            }
        }
        assert!(matches!(
            host.next_frame().await,
            ClientFrame::Subscribe {
                topics,
                since_seq: None,
            } if topics.first() == Some(&Topic::Workspace)
                && !topics.iter().any(|topic| matches!(
                    topic,
                    Topic::ThreadEvents { .. } | Topic::TerminalScreen { .. }
                ))
        ));
        client.close();
    }

    #[tokio::test]
    async fn suspend_fails_queued_requests_when_already_disconnected() {
        let host = spawn_host(Handshake::Okay {
            host_id: None,
            protocol: PROTOCOL_VERSION,
        })
        .await;
        let (client, _events) = connect_closing(&host, |config| {
            config.reconnect_delay = Duration::from_secs(60);
            config.request_timeout = Duration::from_secs(30);
        })
        .await;
        let mut tasks = Vec::new();
        for _ in 0..4 {
            let client = client.clone();
            tasks.push(tokio::spawn(
                async move { client.dispatch(Op::Sidebar).await },
            ));
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
        client.suspend().unwrap();
        for task in tasks {
            let result = tokio::time::timeout(Duration::from_secs(1), task)
                .await
                .expect("suspend must fail queued requests")
                .unwrap();
            assert!(
                matches!(result, Err(ClientError::Disconnected)),
                "{result:?}"
            );
        }
        client.close();
    }

    #[tokio::test]
    async fn suspend_stops_reconnect_until_resume() {
        let host = spawn_host(Handshake::Okay {
            host_id: None,
            protocol: PROTOCOL_VERSION,
        })
        .await;
        let mut config = client_config(host.addr);
        config.reconnect_delay = Duration::from_millis(20);
        let client = NoiseClient::connect_noise(config).await.unwrap();
        let mut events = client.events();
        client.suspend().unwrap();
        assert!(matches!(
            events.recv().await,
            Some(crate::ClientEvent::Disconnected { .. })
        ));
        tokio::time::sleep(Duration::from_millis(120)).await;
        assert!(!client.is_connected());
        client.resume().unwrap();
        loop {
            if matches!(
                events.recv().await,
                Some(crate::ClientEvent::Connected { .. })
            ) {
                break;
            }
        }
        assert!(client.is_connected());
        client.close();
    }

    #[tokio::test]
    async fn disconnect_fails_non_idempotent_ops_and_bounds_the_outbox() {
        let host = spawn_host(Handshake::Okay {
            host_id: None,
            protocol: PROTOCOL_VERSION,
        })
        .await;
        let (client, _events) = connect_closing(&host, |config| {
            config.reconnect_delay = Duration::from_secs(60);
        })
        .await;
        let send = Op::Thread(ThreadOp::Send {
            id: ThreadId("thr".into()),
            text: Some("late".into()),
            file: None,
        });
        let result = tokio::time::timeout(Duration::from_secs(1), client.dispatch(send))
            .await
            .unwrap();
        assert!(
            matches!(result, Err(ClientError::Disconnected)),
            "{result:?}"
        );
        let mut tasks = Vec::new();
        for _ in 0..MAX_OUTBOX {
            let client = client.clone();
            tasks.push(tokio::spawn(
                async move { client.dispatch(Op::Sidebar).await },
            ));
            tokio::task::yield_now().await;
        }
        let overflow = tokio::time::timeout(Duration::from_secs(1), client.dispatch(Op::Sidebar))
            .await
            .unwrap();
        assert!(
            matches!(overflow, Err(ClientError::QueueFull)),
            "{overflow:?}"
        );
        client.close();
        for task in tasks {
            let result = task.await.unwrap();
            assert!(matches!(
                result,
                Err(ClientError::Closed | ClientError::QueueFull | ClientError::Disconnected)
            ));
        }
    }

    #[tokio::test]
    async fn client_writer_channel_is_bounded_when_a_host_stops_reading() {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let host_device = SigningKeypair::from_seed(HOST_SEED);
        let host_key = host_device.verifying_key();
        let host_id = host_key.host_id().to_string();
        let server = tokio::spawn(async move {
            let (mut stream, _) = listener.accept().await.unwrap();
            stream.set_nodelay(true).unwrap();
            let session = accept_ik_session(&mut stream, &host_device).await;
            let (mut read, mut write) = tokio::io::split(stream);
            let (mut reader, mut writer) = session.split();
            let _hello = read_line(&mut read, &mut reader).await.unwrap().unwrap();
            write_line(
                &mut write,
                &mut writer,
                &ServerHello {
                    protocol: PROTOCOL_VERSION,
                    host_id,
                    version: "test".into(),
                    capabilities: Vec::new(),
                    scope: None,
                },
            )
            .await;
            write_line(&mut write, &mut writer, &empty_snapshot()).await;
            tokio::time::sleep(Duration::from_secs(5)).await;
        });
        let client = connect(addr).await;
        let text = "x".repeat(256 * 1024);
        let mut tasks = Vec::new();
        for _ in 0..100 {
            let client = client.clone();
            let text = text.clone();
            tasks.push(tokio::spawn(async move {
                client
                    .dispatch(Op::Thread(ThreadOp::Input {
                        id: ThreadId("thr".into()),
                        terminal: None,
                        text,
                        attachments: Vec::new(),
                    }))
                    .await
            }));
        }
        let results = tokio::time::timeout(Duration::from_secs(5), async move {
            let mut results = Vec::new();
            for task in tasks {
                results.push(task.await.unwrap());
            }
            results
        })
        .await
        .expect("bounded writer queue must fail pending dispatches instead of buffering forever");
        assert!(
            results.iter().any(|result| matches!(
                result,
                Err(ClientError::Disconnected | ClientError::Closed | ClientError::QueueFull)
            )),
            "{results:?}"
        );
        client.close();
        server.abort();
    }

    #[tokio::test]
    async fn in_flight_send_fails_cleanly_when_the_host_drops() {
        let mut host = spawn_host(Handshake::Okay {
            host_id: None,
            protocol: PROTOCOL_VERSION,
        })
        .await;
        let client = connect(host.addr).await;
        let task = tokio::spawn({
            let client = client.clone();
            async move {
                client
                    .dispatch(Op::Thread(ThreadOp::Send {
                        id: ThreadId("thr".into()),
                        text: Some("hi".into()),
                        file: None,
                    }))
                    .await
            }
        });
        assert!(matches!(
            host.next_topic_frame().await,
            ClientFrame::Dispatch { .. }
        ));
        host.close();
        let result = tokio::time::timeout(Duration::from_secs(2), task)
            .await
            .unwrap()
            .unwrap();
        assert!(
            matches!(result, Err(ClientError::Disconnected)),
            "{result:?}"
        );
        client.close();
    }

    #[tokio::test]
    async fn reconnect_keeps_none_and_recorded_thread_cursors() {
        let mut host = spawn_host(Handshake::Okay {
            host_id: None,
            protocol: PROTOCOL_VERSION,
        })
        .await;
        let mut config = client_config(host.addr);
        config.reconnect_delay = Duration::from_millis(20);
        let client = NoiseClient::connect_noise(config).await.unwrap();
        let mut events = client.events();
        let no_cursor = ThreadId("thr_none".into());
        let cursor = ThreadId("thr_some".into());
        client.subscribe_thread(no_cursor.clone(), None).unwrap();
        assert!(matches!(
            host.next_topic_frame().await,
            ClientFrame::Subscribe {
                since_seq: None,
                ..
            }
        ));
        client.subscribe_thread(cursor.clone(), Some(5)).unwrap();
        assert!(matches!(
            host.next_topic_frame().await,
            ClientFrame::Subscribe {
                since_seq: Some(5),
                ..
            }
        ));
        host.send(HostFrame::Event(HostEvent::ThreadEvent {
            thread_id: cursor.clone(),
            event: Box::new(Event {
                thread_id: cursor.clone(),
                seq: 9,
                at: Timestamp(1),
                kind: EventKind::Idle,
            }),
        }));
        loop {
            if matches!(
                events.recv().await,
                Some(crate::ClientEvent::ThreadEvent { .. })
            ) {
                break;
            }
        }
        client.reconnect().unwrap();
        loop {
            if matches!(
                events.recv().await,
                Some(crate::ClientEvent::Connected { .. })
            ) {
                break;
            }
        }
        let mut seen_none = false;
        let mut seen_cursor = false;
        while !seen_none || !seen_cursor {
            match host.next_frame().await {
                ClientFrame::Subscribe {
                    topics,
                    since_seq: None,
                } => {
                    let has_none = topics.contains(&Topic::ThreadEvents {
                        thread_id: no_cursor.clone(),
                    });
                    assert!(
                        !topics.contains(&Topic::ThreadEvents {
                            thread_id: cursor.clone(),
                        }),
                        "a tracked cursor arrived with since_seq None"
                    );
                    if has_none {
                        seen_none = true;
                    }
                }
                ClientFrame::Subscribe {
                    topics,
                    since_seq: Some(9),
                } if topics
                    == vec![Topic::ThreadEvents {
                        thread_id: cursor.clone(),
                    }] =>
                {
                    seen_cursor = true;
                }
                other => panic!("unexpected reconnect frame: {other:?}"),
            }
        }
        assert!(seen_none, "a None subscription became Some(0) on reconnect");
        assert!(
            seen_cursor,
            "a tracked cursor was not restored on reconnect"
        );
        client.close();
    }
}
