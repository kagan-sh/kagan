use std::{
    io,
    net::{IpAddr, Ipv4Addr, SocketAddr, TcpListener},
    path::{Path, PathBuf},
    sync::{Arc, atomic::AtomicUsize},
    thread,
};

use super::{Place, admit, v1};

pub(crate) fn bind_loopback(port: u16) -> io::Result<TcpListener> {
    let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, port))?;
    let local = listener.local_addr()?;
    if local.ip() != IpAddr::V4(Ipv4Addr::LOCALHOST) {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "the host listener must bind 127.0.0.1",
        ));
    }
    Ok(listener)
}

pub(crate) fn serve_loopback(listener: TcpListener, host: Arc<dyn v1::Host>, data_dir: PathBuf) {
    let serving = Arc::new(AtomicUsize::new(0));
    let auth = match v1::HostAuth::load_or_create(data_dir) {
        Ok(auth) => Arc::new(auth),
        Err(error) => {
            eprintln!("kg: host auth failed: {error}");
            return;
        }
    };
    thread::spawn(move || {
        for stream in listener.incoming() {
            let host = Arc::clone(&host);
            match stream {
                Ok(stream) => {
                    if !admit(&serving) {
                        let _ = stream.shutdown(std::net::Shutdown::Both);
                        continue;
                    }
                    let serving = Arc::clone(&serving);
                    let auth = Arc::clone(&auth);
                    thread::spawn(move || {
                        let _place = Place(serving);
                        if let Err(error) = v1::accept_tcp(stream, &host, &auth) {
                            eprintln!("kg: host connection failed: {error}");
                        }
                    });
                }
                Err(error) => eprintln!("kg: host accept failed: {error}"),
            }
        }
    });
}

pub(crate) fn start(data_dir: &Path, port: u16, host: Arc<dyn v1::Host>) -> io::Result<SocketAddr> {
    v1::HostAuth::load_or_create(data_dir.to_path_buf())?;
    let listener = bind_loopback(port)?;
    let addr = listener.local_addr()?;
    serve_loopback(listener, host, data_dir.to_path_buf());
    Ok(addr)
}
