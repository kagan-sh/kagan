#![cfg(unix)]
#![expect(clippy::unwrap_used, reason = "a test stops at the first broken step")]
use std::io::{BufRead as _, BufReader, Write};
use std::os::unix::net::UnixListener;

use crate::helpers::kg_bin;

use kg_domain::{Op, OpError, OpResult, PluginOp};
use kg_protocol::{
    ClientFrame, ClientHello, FrameResult, HostFrame, PROTOCOL_VERSION, ServerHello, decode_line,
    encode_line,
};

fn write_frame(writer: &mut impl Write, frame: &impl serde::Serialize) {
    let mut line = encode_line(frame).unwrap();
    line.push('\n');
    writer.write_all(line.as_bytes()).unwrap();
    writer.flush().unwrap();
}

fn serve_host(
    listener: UnixListener,
    reply: FrameResult<Box<OpResult>>,
) -> std::thread::JoinHandle<Op> {
    std::thread::spawn(move || {
        let (mut stream, mut reader, mut line) = loop {
            let (stream, _) = listener.accept().unwrap();
            let mut reader = BufReader::new(stream.try_clone().unwrap());
            let mut line = String::new();
            if reader.read_line(&mut line).unwrap() == 0 {
                continue;
            }
            break (stream, reader, line);
        };
        let _: ClientHello = decode_line(&line).unwrap();
        write_frame(
            &mut stream,
            &ServerHello {
                protocol: PROTOCOL_VERSION,
                host_id: "test".into(),
                version: "1".into(),
                capabilities: Vec::new(),
                scope: None,
            },
        );
        line.clear();
        reader.read_line(&mut line).unwrap();
        let ClientFrame::Dispatch { id, op } = decode_line(&line).unwrap() else {
            panic!("expected a dispatch frame");
        };
        write_frame(&mut stream, &HostFrame::Reply { id, result: reply });
        *op
    })
}

fn dispatch_to_host(
    args: &[&str],
    via_connect: bool,
    reply: FrameResult<Box<OpResult>>,
) -> (std::process::Output, Op) {
    let dir = tempfile::tempdir().unwrap();
    let socket = dir.path().join("kg.sock");
    let listener = UnixListener::bind(&socket).unwrap();
    let server = serve_host(listener, reply);
    let mut command = kg_bin();
    if via_connect {
        command.arg("--connect").arg(&socket);
    }
    let output = command
        .args(args)
        .env("KG_SOCKET", &socket)
        .output()
        .unwrap();
    (output, server.join().unwrap())
}

fn call(args: &[&str]) -> std::process::Output {
    dispatch_to_host(args, false, FrameResult::Ok(Box::new(OpResult::Done))).0
}

#[test]
fn a_listening_host_receives_plugin_cli_even_near_a_builtin_name() {
    for via_connect in [false, true] {
        let (output, op) = dispatch_to_host(
            &["--json", "threads"],
            via_connect,
            FrameResult::Ok(Box::new(OpResult::Done)),
        );
        assert!(
            output.status.success(),
            "via_connect={via_connect}; stderr={}",
            String::from_utf8_lossy(&output.stderr)
        );
        let Op::Plugin(PluginOp::Cli {
            name,
            command,
            argv,
            ..
        }) = op
        else {
            panic!("via_connect={via_connect}: expected a plugin cli dispatch, got {op:?}");
        };
        assert_eq!(
            (name.as_str(), command.as_str(), argv),
            ("threads", "", Vec::new()),
            "via_connect={via_connect}"
        );
    }
}

#[test]
fn a_listening_host_not_found_still_suggests_the_builtin_command() {
    let (output, _) = dispatch_to_host(
        &["--json", "threads"],
        false,
        FrameResult::Err(OpError::NotFound(
            "no enabled plugin provides kg threads".into(),
        )),
    );
    assert!(!output.status.success());
    let json: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
    let message = json["error"]["message"].as_str().unwrap_or("");
    assert!(message.contains("Did you mean `kg thread`?"), "json={json}");
}

#[test]
fn plugin_authoring_prints_next_steps() {
    let created = call(&["plugin", "new", "hello"]);
    assert!(created.status.success());
    assert!(String::from_utf8_lossy(&created.stdout).contains("Next: kg plugin check hello"));
    let checked = call(&["plugin", "check", "hello"]);
    assert!(checked.status.success());
    assert!(String::from_utf8_lossy(&checked.stdout).contains("Next: kg plugin install ./hello"));
}

#[test]
fn approval_commands_describe_what_may_happen() {
    for (args, message) in [
        (&["plugin", "install", "hello"][..], "Installing hello"),
        (&["plugin", "remove", "hello"][..], "Removing hello"),
        (&["project", "remove", "prj_1"][..], "Removing prj_1"),
    ] {
        let output = call(args);
        assert!(output.status.success());
        assert_eq!(
            String::from_utf8_lossy(&output.stderr),
            format!("{message}. kagan may ask for your OK in its window.\n")
        );

        let mut json_args = args.to_vec();
        json_args.push("--json");
        let output = call(&json_args);
        assert!(output.status.success());
        assert_eq!(
            String::from_utf8_lossy(&output.stderr),
            format!("{message}. kagan may ask for your OK in its window.\n")
        );
        let stdout: serde_json::Value = serde_json::from_slice(&output.stdout)
            .unwrap_or_else(|error| panic!("stdout is not JSON: {error}"));
        assert_eq!(stdout, serde_json::json!("done"));
    }
}
