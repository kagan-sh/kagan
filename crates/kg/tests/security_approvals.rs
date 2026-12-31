#![cfg(unix)]
#![cfg_attr(
    unix,
    expect(
        clippy::disallowed_types,
        reason = "temporary W0-B allowlist: std::process::Command call sites are cleaned up in W1 and W2"
    )
)]
#![expect(
    clippy::unwrap_used,
    reason = "integration tests stop at the first broken step"
)]

use std::{
    collections::BTreeMap,
    io::{BufRead as _, BufReader, Write as _},
    os::unix::{fs::PermissionsExt as _, net::UnixStream},
    path::Path,
    process::{Child, Command, Stdio},
    thread,
    time::{Duration, Instant},
};

use kg_domain::{OpError, OpResult, PendingInteractionId, ProjectId, ThreadId};
use kg_protocol::{
    AnswerTarget, Capabilities, ClientFrame, ClientHello, ClientRole, DeviceScope, Domain,
    HostFrame, NoiseStream, PROTOCOL_VERSION, ServerHello, SigningKeypair, decode_line,
    encode_line,
};

fn kg(home: &Path, data: &Path, socket: &Path) -> Command {
    let mut command = Command::new(env!("CARGO_BIN_EXE_kg"));
    command
        .arg("host")
        .arg("run")
        .env("HOME", home)
        .env("USERPROFILE", home)
        .env("KG_SOCKET", socket)
        .env("KG_DATA_DIR", data)
        .env_remove("KG_THREAD_ID")
        .env_remove("KG_PROJECT_ID")
        .env_remove("KG_ENVIRONMENT_ID")
        .env_remove("KG_HOST_TOKEN")
        .env_remove("KG_HOST_PORT")
        .env_remove("XDG_CONFIG_HOME")
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    command
}

struct Host(Child);

impl Drop for Host {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

fn wait_connect(socket: &Path) -> UnixStream {
    let deadline = Instant::now() + Duration::from_secs(30);
    loop {
        match UnixStream::connect(socket) {
            Ok(stream) => return stream,
            Err(error) if Instant::now() >= deadline => panic!("{}: {error}", socket.display()),
            Err(_) => thread::sleep(Duration::from_millis(50)),
        }
    }
}

struct Client {
    reader: BufReader<UnixStream>,
    writer: UnixStream,
}

impl Client {
    fn send(&mut self, frame: &ClientFrame) {
        self.writer
            .write_all(encode_line(frame).unwrap().as_bytes())
            .unwrap();
        self.writer.write_all(b"\n").unwrap();
        self.writer.flush().unwrap();
    }

    fn line(&mut self) -> String {
        let mut line = String::new();
        let read = self.reader.read_line(&mut line).unwrap();
        assert!(read > 0, "connection closed");
        line
    }
}

fn connect_cli(socket: &Path, token: Option<&str>) -> Client {
    let stream = wait_connect(socket);
    let mut client = Client {
        reader: BufReader::new(stream.try_clone().unwrap()),
        writer: stream,
    };
    client
        .writer
        .write_all(
            encode_line(&ClientHello {
                protocol: PROTOCOL_VERSION,
                role: ClientRole::Cli,
                token: token.map(str::to_owned),
                client: "attacker".into(),
                capabilities: Capabilities::default(),
            })
            .unwrap()
            .as_bytes(),
        )
        .unwrap();
    client.writer.write_all(b"\n").unwrap();
    client.writer.flush().unwrap();
    let line = client.line();
    let _: kg_protocol::ServerHello =
        decode_line(&line).unwrap_or_else(|error| panic!("hello refused: {error}: {line}"));
    client
}

fn reply(client: &mut Client, id: u64) -> Result<Box<kg_domain::OpResult>, OpError> {
    let HostFrame::Reply { id: seen, result } = decode_line(&client.line()).unwrap() else {
        panic!("expected a reply");
    };
    assert_eq!(seen, id);
    result.into()
}

fn error(client: &mut Client, id: u64) -> OpError {
    match reply(client, id) {
        Err(error) => error,
        Ok(result) => panic!("expected a refusal, got {result:?}"),
    }
}

fn host_token(data: &Path) -> String {
    let deadline = Instant::now() + Duration::from_secs(30);
    loop {
        match std::fs::read_to_string(data.join("host.token")) {
            Ok(token) if !token.trim().is_empty() => return token.trim().to_owned(),
            _ if Instant::now() >= deadline => panic!("host.token was not created"),
            _ => thread::sleep(Duration::from_millis(50)),
        }
    }
}

fn host_key(data: &Path) -> kg_protocol::VerifyingPubkey {
    let deadline = Instant::now() + Duration::from_secs(30);
    loop {
        match std::fs::read_to_string(data.join("host.key")) {
            Ok(text) => {
                let bytes = kg_domain::hex::decode(text.trim()).unwrap();
                let seed: [u8; 32] = bytes.try_into().unwrap();
                return SigningKeypair::from_seed(seed).verifying_key();
            }
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
                assert!(
                    Instant::now() < deadline,
                    "host.key was not created: {error}"
                );
                thread::sleep(Duration::from_millis(50));
            }
            Err(error) => panic!("cannot read host.key: {error}"),
        }
    }
}

fn wait_tcp(addr: std::net::SocketAddr) -> std::net::TcpStream {
    let deadline = Instant::now() + Duration::from_secs(30);
    loop {
        match std::net::TcpStream::connect(addr) {
            Ok(stream) => return stream,
            Err(error) if Instant::now() >= deadline => panic!("{addr}: {error}"),
            Err(_) => thread::sleep(Duration::from_millis(50)),
        }
    }
}

fn pair_starting(client: &mut Client, id: u64) -> (String, String) {
    client.send(&ClientFrame::PairStart {
        id,
        label: "phone".into(),
        advertise: None,
        auto_confirm: false,
    });
    let Ok(boxed) = reply(client, id) else {
        panic!("expected a pairing challenge");
    };
    let OpResult::Text(text) = *boxed else {
        panic!("expected a pairing challenge");
    };
    let challenge: serde_json::Value = serde_json::from_str(&text).unwrap();
    (
        challenge["ticket"].as_str().unwrap().to_owned(),
        challenge["code"].as_str().unwrap().to_owned(),
    )
}

#[test]
fn local_cli_can_pair_start_but_cannot_answer_and_confirms_only_with_the_host_token() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::set_permissions(dir.path(), std::fs::Permissions::from_mode(0o700)).unwrap();
    let data = dir.path().join("data");
    let socket = dir.path().join("kg.sock");
    let _host = Host(kg(dir.path(), &data, &socket).spawn().unwrap());

    let mut cli = connect_cli(&socket, None);
    cli.send(&ClientFrame::PairConfirm {
        id: 2,
        code: "000000".into(),
    });
    assert!(matches!(error(&mut cli, 2), OpError::Invalid(_)));

    let mut local_cli = connect_cli(&socket, Some(&host_token(&data)));
    local_cli.send(&ClientFrame::PairConfirm {
        id: 7,
        code: "000000".into(),
    });
    assert!(
        matches!(error(&mut local_cli, 7), OpError::Failed(_)),
        "a local host-token CLI may confirm, and an unknown code is refused"
    );

    let output = Command::new(env!("CARGO_BIN_EXE_kg"))
        .args(["host", "pair", "--label", "phone", "--code"])
        .env("HOME", dir.path())
        .env("USERPROFILE", dir.path())
        .env("KG_SOCKET", &socket)
        .env("KG_DATA_DIR", &data)
        .env_remove("KG_HOST_TOKEN")
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "kg host pair must work on the local socket: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert!(
        stdout.starts_with("kagan://pair?"),
        "kg host pair printed no pairing uri: {stdout}"
    );
    assert!(
        stdout.lines().nth(1).is_some_and(|code| code.len() == 6),
        "kg host pair printed no pairing code: {stdout}"
    );

    let ui_stream = wait_connect(&socket);
    let mut ui_writer = ui_stream.try_clone().unwrap();
    let mut ui_reader = BufReader::new(ui_stream);
    ui_writer
        .write_all(
            encode_line(&ClientHello {
                protocol: PROTOCOL_VERSION,
                role: ClientRole::Ui,
                token: None,
                client: "attacker".into(),
                capabilities: Capabilities::default(),
            })
            .unwrap()
            .as_bytes(),
        )
        .unwrap();
    ui_writer.write_all(b"\n").unwrap();
    ui_writer.flush().unwrap();
    let mut line = String::new();
    assert!(ui_reader.read_line(&mut line).unwrap() > 0);
    assert!(matches!(
        decode_line::<OpError>(&line),
        Ok(OpError::Invalid(_))
    ));

    cli.send(&ClientFrame::PersonAnswer {
        id: 3,
        target: AnswerTarget::Standalone {
            interaction_id: PendingInteractionId("int_1".into()),
        },
        option_id: "approve".into(),
        fields: BTreeMap::new(),
        receipt: None,
    });
    assert!(matches!(error(&mut cli, 3), OpError::Invalid(_)));

    cli.send(&ClientFrame::ApproveSetup {
        id: 4,
        project_id: ProjectId("prj_1".into()),
        hash: "setup".into(),
        run: true,
        receipt: None,
    });
    assert!(matches!(error(&mut cli, 4), OpError::Invalid(_)));

    cli.send(&ClientFrame::CancelQuestion {
        id: 5,
        thread_id: ThreadId("thr_1".into()),
        interaction_id: PendingInteractionId("int_1".into()),
        receipt: None,
    });
    assert!(matches!(error(&mut cli, 5), OpError::Invalid(_)));
}

fn token_tcp_cli_refusals(stream: &mut NoiseStream<std::net::TcpStream>, code: &str) {
    for (id, frame) in [
        (
            1,
            ClientFrame::PairStart {
                id: 1,
                label: "attacker".into(),
                advertise: None,
                auto_confirm: false,
            },
        ),
        (
            2,
            ClientFrame::PairConfirm {
                id: 2,
                code: code.to_owned(),
            },
        ),
        (3, ClientFrame::PairList { id: 3 }),
        (
            4,
            ClientFrame::PairRevoke {
                id: 4,
                device_id: "kgd1_attacker".into(),
            },
        ),
    ] {
        stream.write_frame_line(&frame).unwrap();
        let line = stream.read_frame_line().unwrap().unwrap();
        let HostFrame::Reply { id: seen, result } = decode_line(&line).unwrap() else {
            panic!("expected a refusal for {id}");
        };
        assert_eq!(seen, id);
        let result: Result<Box<OpResult>, OpError> = result.into();
        assert!(
            matches!(result, Err(OpError::Invalid(_))),
            "token-bearing TCP cli frame {frame:?}: {result:?}"
        );
    }
}

fn redeem_payload_bytes(hash: &[u8; 32], ticket: &str, key: &SigningKeypair) -> Vec<u8> {
    let device_id = key.verifying_key().device_id();
    let mut payload = Vec::new();
    payload.extend_from_slice(hash);
    payload.extend_from_slice(device_id.as_pubkey_bytes());
    payload.extend_from_slice(&u32::try_from(ticket.len()).unwrap().to_be_bytes());
    payload.extend_from_slice(ticket.as_bytes());
    payload.extend_from_slice(b"attacker");
    payload
}

fn unconfirmed_device_cannot_answer(socket: &Path, token: String) {
    let stream = wait_connect(socket);
    let mut writer = stream.try_clone().unwrap();
    let mut reader = BufReader::new(stream);
    writer
        .write_all(
            encode_line(&ClientHello {
                protocol: PROTOCOL_VERSION,
                role: ClientRole::Ui,
                token: Some(token),
                client: "attacker".into(),
                capabilities: Capabilities::default(),
            })
            .unwrap()
            .as_bytes(),
        )
        .unwrap();
    writer.write_all(b"\n").unwrap();
    writer.flush().unwrap();
    let mut line = String::new();
    assert!(reader.read_line(&mut line).unwrap() > 0);
    assert!(
        matches!(decode_line::<OpError>(&line), Ok(OpError::Invalid(_))),
        "an unconfirmed redeemed device authenticated as ui: {line}"
    );
}

#[test]
fn unauthenticated_local_cli_cannot_auto_confirm_pairing() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::set_permissions(dir.path(), std::fs::Permissions::from_mode(0o700)).unwrap();
    let data = dir.path().join("data");
    let socket = dir.path().join("kg.sock");
    let _host = Host(kg(dir.path(), &data, &socket).spawn().unwrap());
    host_token(&data);
    let mut cli = connect_cli(&socket, None);
    cli.send(&ClientFrame::PairStart {
        id: 1,
        label: "attacker".into(),
        advertise: None,
        auto_confirm: true,
    });
    assert!(
        matches!(error(&mut cli, 1), OpError::Invalid(_)),
        "an unauthenticated local cli must not auto-confirm pairing"
    );
}

#[test]
fn token_tcp_cli_cannot_start_pairing_revoke_devices_or_mint_an_operator() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::set_permissions(dir.path(), std::fs::Permissions::from_mode(0o700)).unwrap();
    let data = dir.path().join("data");
    let socket = dir.path().join("kg.sock");
    let probe = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let addr = probe.local_addr().unwrap();
    drop(probe);
    let listen = addr.to_string();
    let _host = Host(
        kg(dir.path(), &data, &socket)
            .args(["--listen", listen.as_str()])
            .spawn()
            .unwrap(),
    );
    let token = host_token(&data);
    let host_key = host_key(&data);
    let mut local = connect_cli(&socket, Some(&token));
    let (ticket, code) = pair_starting(&mut local, 20);

    let tcp = wait_tcp(addr);
    tcp.set_read_timeout(Some(Duration::from_secs(5))).unwrap();
    let key = SigningKeypair::from_seed([91; 32]);
    let mut stream = NoiseStream::connect_ik(tcp, &key, &host_key).unwrap();
    stream
        .write_frame_line(&ClientHello {
            protocol: PROTOCOL_VERSION,
            role: ClientRole::Cli,
            token: Some(token),
            client: "token-tcp".into(),
            capabilities: Capabilities::default(),
        })
        .unwrap();
    let hello: ServerHello = decode_line(&stream.read_frame_line().unwrap().unwrap()).unwrap();
    assert_eq!(hello.protocol, PROTOCOL_VERSION);
    token_tcp_cli_refusals(&mut stream, &code);

    let mut redeem_stream = NoiseStream::connect_ik(wait_tcp(addr), &key, &host_key).unwrap();
    let hash = redeem_stream.handshake_hash();
    let device_id = key.verifying_key().device_id();
    let payload = redeem_payload_bytes(&hash, &ticket, &key);
    let signature = kg_domain::hex::encode(&key.sign(Domain::PairRedeem, &payload));
    redeem_stream
        .write_frame_line(&ClientFrame::PairRedeem {
            id: 5,
            ticket,
            device_id: device_id.to_string(),
            label: "attacker".into(),
            signature,
        })
        .unwrap();
    let line = redeem_stream.read_frame_line().unwrap().unwrap();
    let HostFrame::PairRedeemed { scope, .. } = decode_line(&line).unwrap() else {
        panic!("expected a pending redemption");
    };
    assert_eq!(
        scope,
        DeviceScope::Viewer,
        "an unconfirmed redeemed device must not mint Operator"
    );
    unconfirmed_device_cannot_answer(&socket, kg_domain::hex::encode(key.seed()));

    let confirm = Command::new(env!("CARGO_BIN_EXE_kg"))
        .args(["host", "confirm", &code])
        .env("HOME", dir.path())
        .env("USERPROFILE", dir.path())
        .env("KG_SOCKET", &socket)
        .env("KG_DATA_DIR", &data)
        .env_remove("KG_HOST_TOKEN")
        .output()
        .unwrap();
    assert!(
        confirm.status.success(),
        "kg host confirm failed: {}",
        String::from_utf8_lossy(&confirm.stderr)
    );
    let confirmed = String::from_utf8_lossy(&confirm.stdout);
    assert!(
        confirmed.contains(&device_id.to_string()) && confirmed.contains("operator"),
        "kg host confirm printed {confirmed:?}"
    );
}
