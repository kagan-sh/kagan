use std::io::{BufRead, BufReader, Write};
use std::net::{SocketAddr, TcpListener, TcpStream};
use std::thread::{self, JoinHandle};
use std::time::Duration;

use kg_protocol::{
    ClientFrame, ClientHello, ClientRole, PROTOCOL_VERSION, ServerHello, Topic, decode_line,
    encode_line,
};
use serde::Serialize;
use serde::de::DeserializeOwned;

use super::RemoteTarget;

pub(super) fn read_frame<T: DeserializeOwned>(reader: &mut impl BufRead) -> T {
    let mut line = String::new();
    let read = reader.read_line(&mut line).unwrap();
    assert!(read > 0, "the client closed before sending a frame");
    decode_line(&line).unwrap()
}

pub(super) fn write_frame(writer: &mut impl Write, frame: &impl Serialize) {
    let mut line = encode_line(frame).unwrap();
    line.push('\n');
    writer.write_all(line.as_bytes()).unwrap();
    writer.flush().unwrap();
}

pub(super) fn handshake(reader: &mut impl BufRead, writer: &mut impl Write, token: Option<&str>) {
    let hello: ClientHello = read_frame(reader);
    assert_eq!(hello.protocol, PROTOCOL_VERSION);
    assert_eq!(hello.role, ClientRole::Ui);
    assert_eq!(hello.client, "kg-ui");
    assert_eq!(hello.token.as_deref(), token);
    write_frame(
        writer,
        &ServerHello {
            protocol: PROTOCOL_VERSION,
            host_id: "test-host".into(),
            version: "0.0.0".into(),
            capabilities: Vec::new(),
            capabilities_v2: None,
        },
    );
    let subscribe: ClientFrame = read_frame(reader);
    assert!(matches!(
        subscribe,
        ClientFrame::Subscribe { topics, since_seq: None }
            if topics.contains(&Topic::Workspace) && topics.contains(&Topic::Interactions)
    ));
}

pub(super) fn spawn_server<F>(token: Option<&str>, run: F) -> (SocketAddr, JoinHandle<()>)
where
    F: FnOnce(TcpStream, BufReader<TcpStream>) + Send + 'static,
{
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let addr = listener.local_addr().unwrap();
    let token = token.map(str::to_owned);
    let handle = thread::spawn(move || {
        let (stream, _) = listener.accept().unwrap();
        stream.set_nodelay(true).unwrap();
        stream
            .set_read_timeout(Some(Duration::from_secs(10)))
            .unwrap();
        let mut reader = BufReader::new(stream.try_clone().unwrap());
        let mut writer = stream;
        handshake(&mut reader, &mut writer, token.as_deref());
        run(writer, reader);
    });
    (addr, handle)
}

pub(super) fn loopback(addr: SocketAddr, token: Option<&str>) -> RemoteTarget {
    RemoteTarget::Loopback {
        addr,
        token: token.map(str::to_owned),
    }
}
