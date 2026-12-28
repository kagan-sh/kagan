use std::{collections::BTreeMap, io, time::Duration};

use kg_domain::ThreadId;
use kg_protocol::{
    CompactGrid, CompactRow, GridMeta, GridRowDiff, GridUpdate, HostFrame, NoiseHandshake,
    NoiseWriter, PROTOCOL_VERSION, ServerHello, SigningKeypair, StyledSpan, encode_line,
};
use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
    net::{TcpListener, TcpStream},
};

use crate::{NoiseClient, NoiseConfig, state::ClientState};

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
    state.grids.insert((thread.clone(), None), grid);
    let update = GridUpdate {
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
    assert_eq!(outcome, Some((thread.clone(), None, 3, true)));
    let grid = state.terminal_compact(&thread, None).unwrap();
    assert_eq!(grid.meta.version, 3);
    assert_eq!(grid.rows.len(), 1);
    assert_eq!(grid.rows[0].spans[0].text, "reset");
}

async fn read_wire_frame(stream: &mut TcpStream) -> io::Result<Option<Vec<u8>>> {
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

async fn write_wire_frame(stream: &mut TcpStream, frame: &[u8]) -> io::Result<()> {
    let len = u16::try_from(frame.len()).unwrap();
    stream.write_all(&len.to_be_bytes()).await?;
    stream.write_all(frame).await?;
    stream.flush().await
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

#[tokio::test]
async fn dropping_client_without_close_stops_background_tasks() {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let host_device = SigningKeypair::from_seed([7u8; 32]);
    let host_key = host_device.verifying_key();
    let host_id = host_key.host_id().to_string();
    let (closed_tx, closed_rx) = tokio::sync::oneshot::channel();
    let server = tokio::spawn(async move {
        let (mut stream, _) = listener.accept().await.unwrap();
        stream.set_nodelay(true).unwrap();
        let mut handshake = NoiseHandshake::accept_ik(&host_device).unwrap();
        let first = read_wire_frame(&mut stream).await.unwrap().unwrap();
        handshake.read_message(&first).unwrap();
        let second = handshake.write_message().unwrap();
        write_wire_frame(&mut stream, &second).await.unwrap();
        let session = handshake.into_session().unwrap();
        let (_reader, mut writer) = session.split();
        let hello = format!(
            "{}\n",
            encode_line(&ServerHello {
                protocol: PROTOCOL_VERSION,
                host_id,
                version: "test".into(),
                capabilities: Vec::new(),
            })
            .unwrap()
        );
        write_noise_line(&mut stream, &mut writer, &hello)
            .await
            .unwrap();
        let snapshot = format!(
            "{}\n",
            encode_line(&HostFrame::Snapshot {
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
            })
            .unwrap()
        );
        write_noise_line(&mut stream, &mut writer, &snapshot)
            .await
            .unwrap();
        while read_wire_frame(&mut stream).await.unwrap().is_some() {}
        let _ = closed_tx.send(());
    });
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
    tokio::time::timeout(Duration::from_secs(5), closed_rx)
        .await
        .expect("dropping the client did not close the connection")
        .unwrap();
    server.await.unwrap();
}
