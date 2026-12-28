#![expect(
    clippy::disallowed_types,
    reason = "temporary W0-B allowlist: std::process::Command call sites are cleaned up in W1 and W2"
)]
use std::{
    net::{SocketAddr, TcpListener},
    path::Path,
    process::Command,
    thread,
};

#[cfg(unix)]
use std::io::{BufRead as _, BufReader, Write as _};

use kg_domain::{Op, OpError, OpResult};
#[cfg(unix)]
use kg_protocol::encode_line;
use kg_protocol::{
    ClientFrame, ClientHello, ClientRole, FrameResult, HostFrame, NoiseStream, PROTOCOL_VERSION,
    ServerHello, SigningKeypair, decode_line,
};
use serde_json::Value;

fn kg(args: &[&str], home: &Path, data: Option<&Path>) -> Command {
    let mut command = Command::new(env!("CARGO_BIN_EXE_kg"));
    command
        .args(args)
        .env("HOME", home)
        .env("USERPROFILE", home)
        .env_remove("KG_SOCKET")
        .env_remove("KG_THREAD_ID")
        .env_remove("KG_PROJECT_ID")
        .env_remove("KG_ENVIRONMENT_ID")
        .env_remove("KG_HOST_TOKEN")
        .env_remove("KG_HOST_PORT")
        .env_remove("XDG_CONFIG_HOME");
    if let Some(data) = data {
        command.env("KG_DATA_DIR", data);
    } else {
        command.env_remove("KG_DATA_DIR");
    }
    command
}

#[test]
fn host_token_creates_and_rotates_a_private_token() {
    let dir = tempfile::tempdir().unwrap();
    let data = dir.path().join("data");
    let first = kg(&["host", "token"], dir.path(), Some(&data))
        .output()
        .unwrap();
    assert!(first.status.success(), "{first:?}");
    let token = String::from_utf8(first.stdout).unwrap();
    let token = token.trim();
    assert_eq!(token.len(), 64);
    assert!(token.bytes().all(|byte| byte.is_ascii_hexdigit()));
    let path = data.join("host.token");
    assert_eq!(std::fs::read_to_string(&path).unwrap().trim(), token);
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt as _;
        assert_eq!(
            std::fs::metadata(&path).unwrap().permissions().mode() & 0o777,
            0o600
        );
    }
    let same = kg(&["host", "token"], dir.path(), Some(&data))
        .output()
        .unwrap();
    assert!(same.status.success());
    assert_eq!(String::from_utf8(same.stdout).unwrap().trim(), token);
    let rotated = kg(&["host", "token", "--rotate"], dir.path(), Some(&data))
        .output()
        .unwrap();
    assert!(rotated.status.success(), "{rotated:?}");
    let rotated_token = String::from_utf8(rotated.stdout).unwrap();
    let rotated_token = rotated_token.trim();
    assert_ne!(token, rotated_token);
    assert_eq!(
        std::fs::read_to_string(&path).unwrap().trim(),
        rotated_token
    );
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt as _;
        assert_eq!(
            std::fs::metadata(&path).unwrap().permissions().mode() & 0o777,
            0o600
        );
    }
}

#[cfg(unix)]
#[test]
fn host_status_reports_stopped_and_running() {
    use std::os::unix::fs::PermissionsExt as _;
    use std::os::unix::net::UnixListener;

    let dir = tempfile::tempdir().unwrap();
    std::fs::set_permissions(dir.path(), std::fs::Permissions::from_mode(0o700)).unwrap();
    let home = dir.path().join("home");
    std::fs::create_dir(&home).unwrap();
    let data = dir.path().join("data");
    let socket = dir.path().join("kg.sock");
    let run = |args: &[&str]| {
        let mut command = kg(args, &home, Some(&data));
        command.env("KG_SOCKET", &socket);
        command.output().unwrap()
    };
    let stopped = run(&["host", "status", "--json"]);
    assert!(
        stopped.status.success(),
        "{}",
        String::from_utf8_lossy(&stopped.stderr)
    );
    let value: Value = serde_json::from_slice(&stopped.stdout).unwrap();
    assert_eq!(value["running"], false);
    assert_eq!(value["serviceInstalled"], false);
    assert_eq!(value["socket"], socket.to_string_lossy().as_ref());
    assert_eq!(value["token"], false);
    assert_eq!(
        Path::new(value["dataDir"].as_str().unwrap()),
        data.as_path()
    );
    let human = run(&["host", "status"]);
    let text = String::from_utf8_lossy(&human.stdout);
    assert!(text.contains("host: stopped"), "{text}");
    assert!(text.contains("host token: missing"), "{text}");

    let token = String::from_utf8(run(&["host", "token"]).stdout)
        .unwrap()
        .trim()
        .to_owned();
    let with_token = run(&["host", "status", "--json"]);
    let value: Value = serde_json::from_slice(&with_token.stdout).unwrap();
    assert_eq!(value["token"], true);
    assert!(!String::from_utf8_lossy(&with_token.stdout).contains(&token));
    let human = run(&["host", "status"]);
    assert!(!String::from_utf8_lossy(&human.stdout).contains(&token));

    #[cfg(any(target_os = "macos", target_os = "linux"))]
    {
        #[cfg(target_os = "macos")]
        let unit = home.join("Library/LaunchAgents/sh.kagan.host.plist");
        #[cfg(target_os = "linux")]
        let unit = home.join(".config/systemd/user/kagan-host.service");
        std::fs::create_dir_all(unit.parent().unwrap()).unwrap();
        std::fs::write(&unit, "").unwrap();
        let installed = run(&["host", "status", "--json"]);
        let value: Value = serde_json::from_slice(&installed.stdout).unwrap();
        assert_eq!(value["serviceInstalled"], true);
        assert_eq!(value["serviceUnit"], unit.to_string_lossy().as_ref());
        std::fs::remove_file(&unit).unwrap();
    }

    let listener = UnixListener::bind(&socket).unwrap();
    let server = thread::spawn(move || {
        for _ in 0..2 {
            let (stream, _) = listener.accept().unwrap();
            let mut reader = BufReader::new(stream.try_clone().unwrap());
            let mut line = String::new();
            reader.read_line(&mut line).unwrap();
            let hello = ServerHello {
                protocol: PROTOCOL_VERSION,
                host_id: "mock".into(),
                version: "1".into(),
                capabilities: Vec::new(),
            };
            let mut out = encode_line(&hello).unwrap();
            out.push('\n');
            let mut writer = stream;
            writer.write_all(out.as_bytes()).unwrap();
            writer.flush().unwrap();
        }
    });
    let running = run(&["host", "status", "--json"]);
    let value: Value = serde_json::from_slice(&running.stdout).unwrap();
    assert_eq!(value["running"], true);
    let human = run(&["host", "status"]);
    assert!(
        String::from_utf8_lossy(&human.stdout).contains("host: running"),
        "{}",
        String::from_utf8_lossy(&human.stdout)
    );
    server.join().unwrap();
}

#[cfg(unix)]
#[test]
fn host_status_reports_a_hung_socket_as_stopped() {
    use std::os::unix::fs::PermissionsExt as _;
    use std::os::unix::net::UnixListener;
    use std::sync::mpsc;

    let dir = tempfile::tempdir().unwrap();
    std::fs::set_permissions(dir.path(), std::fs::Permissions::from_mode(0o700)).unwrap();
    let home = dir.path().join("home");
    std::fs::create_dir(&home).unwrap();
    let data = dir.path().join("data");
    let socket = dir.path().join("kg.sock");
    let listener = UnixListener::bind(&socket).unwrap();
    let (release, held) = mpsc::channel::<()>();
    let server = thread::spawn(move || {
        let (_stream, _) = listener.accept().unwrap();
        let _ = held.recv();
    });
    let output = kg(&["host", "status", "--json"], &home, Some(&data))
        .env("KG_SOCKET", &socket)
        .output()
        .unwrap();
    assert!(output.status.success());
    let value: Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(value["running"], false);
    drop(release);
    server.join().unwrap();
}

#[cfg(unix)]
#[test]
fn host_run_removes_its_socket_on_sigterm() {
    use std::{
        process::{Child, Stdio},
        time::{Duration, Instant},
    };

    struct Host(Child);

    impl Drop for Host {
        fn drop(&mut self) {
            let _ = self.0.kill();
            let _ = self.0.wait();
        }
    }

    let dir = tempfile::tempdir().unwrap();
    let data = dir.path().join("data");
    let socket = data.join("kg.sock");
    let log = dir.path().join("host.log");
    let log_file = std::fs::File::create(&log).unwrap();
    let mut host = Host(
        kg(&["host", "run", "--listen", "0"], dir.path(), Some(&data))
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::from(log_file.try_clone().unwrap()))
            .spawn()
            .unwrap(),
    );
    let deadline = Instant::now() + Duration::from_secs(30);
    while !socket.exists() {
        assert!(
            Instant::now() < deadline,
            "kg host run never opened {}:\n{}",
            socket.display(),
            std::fs::read_to_string(&log).unwrap_or_default()
        );
        assert!(
            host.0.try_wait().unwrap().is_none(),
            "kg host run exited early:\n{}",
            std::fs::read_to_string(&log).unwrap_or_default()
        );
        thread::sleep(Duration::from_millis(50));
    }
    // Wait until the request loop answers, not only until the socket file appears, so the
    // signal lands on an open host rather than partway through its startup.
    let mut ready = false;
    while Instant::now() < deadline {
        let answered = kg(&["thread", "list", "--json"], dir.path(), Some(&data))
            .output()
            .is_ok_and(|output| output.status.success());
        if answered {
            ready = true;
            break;
        }
        assert!(
            host.0.try_wait().unwrap().is_none(),
            "kg host run exited early:\n{}",
            std::fs::read_to_string(&log).unwrap_or_default()
        );
        thread::sleep(Duration::from_millis(50));
    }
    assert!(
        ready,
        "kg host run never answered a request:\n{}",
        std::fs::read_to_string(&log).unwrap_or_default()
    );
    let pid = libc::c_int::try_from(host.0.id()).unwrap();
    // SAFETY: `pid` is this test's live child process and SIGTERM is a valid signal number.
    assert_eq!(unsafe { libc::kill(pid, libc::SIGTERM) }, 0);
    let deadline = Instant::now() + Duration::from_secs(30);
    let status = loop {
        if let Some(status) = host.0.try_wait().unwrap() {
            break status;
        }
        assert!(
            Instant::now() < deadline,
            "kg host run ignored SIGTERM:\n{}",
            std::fs::read_to_string(&log).unwrap_or_default()
        );
        thread::sleep(Duration::from_millis(50));
    };
    assert!(
        status.success(),
        "{status}:\n{}",
        std::fs::read_to_string(&log).unwrap_or_default()
    );
    assert!(
        !socket.exists(),
        "kg.sock was left behind:\n{}",
        std::fs::read_to_string(&log).unwrap_or_default()
    );
}

#[cfg(unix)]
#[test]
fn host_run_is_gpui_free_and_never_opens_a_window() {
    use std::{
        os::unix::fs::PermissionsExt as _,
        process::{Child, Stdio},
        time::{Duration, Instant},
    };

    struct App(Child);

    impl Drop for App {
        fn drop(&mut self) {
            let _ = self.0.kill();
            let _ = self.0.wait();
        }
    }

    let dir = tempfile::tempdir().unwrap();
    std::fs::set_permissions(dir.path(), std::fs::Permissions::from_mode(0o700)).unwrap();
    let data = dir.path().join("data");
    let socket = data.join("kg.sock");
    let _app = App(kg(&["host", "run"], dir.path(), Some(&data))
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .unwrap());
    let deadline = Instant::now() + Duration::from_secs(30);
    while !socket.exists() {
        assert!(
            Instant::now() < deadline,
            "kg host run never opened {}",
            socket.display()
        );
        thread::sleep(Duration::from_millis(50));
    }
    let open = kg(&["open"], dir.path(), Some(&data)).output().unwrap();
    assert!(
        open.status.success(),
        "{}",
        String::from_utf8_lossy(&open.stderr)
    );
    let snapshot = kg(&["ui", "snapshot", "--json"], dir.path(), Some(&data))
        .output()
        .unwrap();
    assert!(
        !snapshot.status.success(),
        "headless opened a window: {}",
        String::from_utf8_lossy(&snapshot.stdout)
    );
    let value: Value = serde_json::from_slice(&snapshot.stdout).unwrap();
    assert_eq!(value["error"]["kind"], "failed");
    assert!(
        value["error"]["message"]
            .as_str()
            .unwrap()
            .contains("needs a kagan window"),
        "{value}"
    );
    let status = kg(&["status", "--json"], dir.path(), Some(&data))
        .output()
        .unwrap();
    assert!(
        status.status.success(),
        "the headless host stopped after window commands: {}",
        String::from_utf8_lossy(&status.stderr)
    );
}

fn must<T, E: std::fmt::Display>(result: Result<T, E>, what: &str) -> T {
    result.unwrap_or_else(|error| panic!("{what}: {error}"))
}

enum MockHandshake {
    Xx,
    Ik(Box<SigningKeypair>),
}

fn mock_host_with(
    handshake: MockHandshake,
    expected_token: String,
    host_id: String,
    reply: Result<OpResult, OpError>,
) -> (SocketAddr, thread::JoinHandle<()>) {
    let listener = must(TcpListener::bind("127.0.0.1:0"), "bind mock host");
    let addr = must(listener.local_addr(), "mock host address");
    let server = thread::spawn(move || {
        let (stream, _) = must(listener.accept(), "accept client");
        let mut noise = match handshake {
            MockHandshake::Xx => {
                let key = SigningKeypair::generate();
                must(NoiseStream::accept_xx(stream, &key), "noise handshake")
            }
            MockHandshake::Ik(key) => match NoiseStream::accept_ik(stream, key.as_ref()) {
                Ok(noise) => noise,
                Err(_) => return,
            },
        };
        let Some(line) = must(noise.read_frame_line(), "read hello") else {
            panic!("the client closed before hello");
        };
        let hello: ClientHello = must(decode_line(&line), "decode hello");
        assert_eq!(hello.protocol, PROTOCOL_VERSION);
        assert_eq!(hello.role, ClientRole::Cli);
        assert_eq!(hello.client, format!("kg/{}", env!("CARGO_PKG_VERSION")));
        if hello.token.as_deref() != Some(expected_token.as_str()) {
            must(
                noise.write_frame_line(&OpError::Invalid("invalid host token".into())),
                "write refusal",
            );
            return;
        }
        let hello_reply = ServerHello {
            protocol: PROTOCOL_VERSION,
            host_id,
            version: "1".into(),
            capabilities: Vec::new(),
        };
        must(noise.write_frame_line(&hello_reply), "write hello");
        let Some(line) = must(noise.read_frame_line(), "read dispatch") else {
            panic!("the client closed before dispatch");
        };
        let frame: ClientFrame = must(decode_line(&line), "decode dispatch");
        let ClientFrame::Dispatch { id, op } = frame else {
            panic!("expected a dispatch frame");
        };
        assert!(matches!(*op, Op::Sidebar));
        let reply = match reply {
            Ok(result) => HostFrame::Reply {
                id,
                result: FrameResult::Ok(Box::new(result)),
            },
            Err(error) => HostFrame::Reply {
                id,
                result: FrameResult::Err(error),
            },
        };
        must(noise.write_frame_line(&reply), "write reply");
    });
    (addr, server)
}

fn mock_host(
    expected_token: String,
    reply: Result<OpResult, OpError>,
) -> (SocketAddr, thread::JoinHandle<()>) {
    mock_host_with(MockHandshake::Xx, expected_token, "mock".into(), reply)
}

fn mock_ik_host(
    expected_token: String,
    host_key: SigningKeypair,
    reply: Result<OpResult, OpError>,
) -> (SocketAddr, thread::JoinHandle<()>) {
    let host_id = host_key.verifying_key().host_id().to_string();
    mock_host_with(
        MockHandshake::Ik(Box::new(host_key)),
        expected_token,
        host_id,
        reply,
    )
}

fn save_host_alias(home: &Path, alias: &str, host_id: &str, addr: SocketAddr, token: &str) {
    let data = home.join("data");
    must(std::fs::create_dir_all(&data), "create data folder");
    let hosts = serde_json::json!({
        alias: {
            "host_id": host_id,
            "endpoint": addr.to_string(),
            "token": token,
        }
    });
    must(
        std::fs::write(data.join("hosts.json"), hosts.to_string()),
        "write hosts.json",
    );
}

#[test]
fn host_alias_token_session_pins_the_host_key() {
    let dir = tempfile::tempdir().unwrap();
    let token = "a".repeat(64);
    let good_key = SigningKeypair::from_seed([71; 32]);
    let host_id = good_key.verifying_key().host_id().to_string();
    for (key, succeeds) in [
        (good_key, true),
        (SigningKeypair::from_seed([72; 32]), false),
    ] {
        let (addr, server) =
            mock_ik_host(token.clone(), key, Ok(OpResult::Text("from-host".into())));
        save_host_alias(dir.path(), "lan", &host_id, addr, &token);
        let output = kg(
            &["--host", "lan", "sidebar"],
            dir.path(),
            Some(&dir.path().join("data")),
        )
        .output()
        .unwrap();
        server.join().unwrap();
        assert_eq!(
            output.status.success(),
            succeeds,
            "{}",
            String::from_utf8_lossy(&output.stderr)
        );
        if succeeds {
            assert_eq!(String::from_utf8_lossy(&output.stdout).trim(), "from-host");
        }
    }
}

#[test]
fn connect_flag_dials_a_loopback_v1_host() {
    let dir = tempfile::tempdir().unwrap();
    let token = "a".repeat(64);
    let (addr, server) = mock_host(token.clone(), Ok(OpResult::Text("from-host".into())));
    let target = addr.to_string();
    let output = kg(
        &["--connect", &target, "sidebar"],
        dir.path(),
        Some(dir.path()),
    )
    .env("KG_HOST_TOKEN", token)
    .output()
    .unwrap();
    server.join().unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    assert_eq!(String::from_utf8_lossy(&output.stdout).trim(), "from-host");
}

#[test]
fn connect_flag_reports_an_invalid_token() {
    let dir = tempfile::tempdir().unwrap();
    let (addr, server) = mock_host("a".repeat(64), Ok(OpResult::Done));
    let target = addr.to_string();
    let output = kg(
        &["--connect", &target, "sidebar", "--json"],
        dir.path(),
        Some(dir.path()),
    )
    .env("KG_HOST_TOKEN", "b".repeat(64))
    .output()
    .unwrap();
    server.join().unwrap();
    assert!(!output.status.success());
    let value: Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(value["error"]["kind"], "invalid");
    assert!(
        value["error"]["message"]
            .as_str()
            .unwrap()
            .contains("invalid host token")
    );
}

#[test]
fn connect_flag_is_refused_for_host_commands() {
    let dir = tempfile::tempdir().unwrap();
    let output = kg(
        &["--connect", "127.0.0.1:4312", "host", "status", "--json"],
        dir.path(),
        Some(dir.path()),
    )
    .output()
    .unwrap();
    assert!(!output.status.success());
    let value: Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(value["error"]["kind"], "invalid");
}

#[test]
fn connect_flag_refuses_non_loopback_tcp_targets() {
    let dir = tempfile::tempdir().unwrap();
    let output = kg(
        &["--connect", "192.0.2.1:4312", "sidebar", "--json"],
        dir.path(),
        Some(dir.path()),
    )
    .output()
    .unwrap();
    assert!(!output.status.success());
    let value: Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(value["error"]["kind"], "invalid");
    assert!(
        value["error"]["message"]
            .as_str()
            .unwrap()
            .contains("loopback")
    );
}
