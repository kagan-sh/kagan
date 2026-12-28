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

use kg_domain::{OpError, PendingInteractionId, ProjectId, ThreadId};
use kg_protocol::{
    AnswerTarget, Capabilities, ClientFrame, ClientHello, ClientRole, HostFrame, PROTOCOL_VERSION,
    decode_line, encode_line,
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

#[test]
fn local_cli_cannot_pair_or_answer_for_the_person() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::set_permissions(dir.path(), std::fs::Permissions::from_mode(0o700)).unwrap();
    let data = dir.path().join("data");
    let socket = dir.path().join("kg.sock");
    let _host = Host(kg(dir.path(), &data, &socket).spawn().unwrap());

    let mut cli = connect_cli(&socket, None);
    cli.send(&ClientFrame::PairStart {
        id: 1,
        label: "attacker".into(),
    });
    assert!(matches!(error(&mut cli, 1), OpError::Invalid(_)));

    cli.send(&ClientFrame::PairConfirm {
        id: 2,
        code: "000000".into(),
    });
    assert!(matches!(error(&mut cli, 2), OpError::Invalid(_)));

    let mut local_cli = connect_cli(&socket, Some(&host_token(&data)));
    local_cli.send(&ClientFrame::PairStart {
        id: 6,
        label: "attacker".into(),
    });
    let Ok(result) = reply(&mut local_cli, 6) else {
        panic!("PairStart was refused for a token-bearing CLI session");
    };
    let kg_domain::OpResult::Text(text) = *result else {
        panic!("PairStart returned an unexpected result");
    };
    let challenge: serde_json::Value = serde_json::from_str(&text).unwrap();
    let code = challenge["code"].as_str().unwrap().to_owned();
    local_cli.send(&ClientFrame::PairConfirm { id: 7, code });
    assert!(matches!(error(&mut local_cli, 7), OpError::Invalid(_)));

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

    let output = Command::new(env!("CARGO_BIN_EXE_kg"))
        .args(["host", "pair", "--label", "phone"])
        .env("HOME", dir.path())
        .env("USERPROFILE", dir.path())
        .env("KG_SOCKET", &socket)
        .env("KG_DATA_DIR", &data)
        .env_remove("KG_HOST_TOKEN")
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    assert!(
        String::from_utf8_lossy(&output.stdout).starts_with("kagan://pair?"),
        "{}",
        String::from_utf8_lossy(&output.stdout)
    );
}
