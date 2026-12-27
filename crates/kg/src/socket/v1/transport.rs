use std::{
    collections::VecDeque,
    io::{self, Read, Write},
    net::TcpStream,
    sync::{Arc, Mutex},
    time::Duration,
};

use kg_protocol::{MAX_FRAME_BYTES, NoiseStream};

use crate::local_socket::Stream;

pub(crate) trait Transport: Send + Sync {
    fn read(&self, buf: &mut [u8]) -> io::Result<usize>;
    fn write(&self, buf: &[u8]) -> io::Result<usize>;
    fn flush(&self) -> io::Result<()>;
    fn shutdown(&self);
    fn set_read_timeout(&self, _timeout: Option<Duration>) {}
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct NoiseInfo {
    pub(crate) handshake_hash: [u8; 32],
    pub(crate) remote_static: Option<[u8; 32]>,
    pub(crate) ik: bool,
}

#[derive(Clone)]
pub(crate) struct Conn {
    inner: Arc<dyn Transport>,
    noise: Option<NoiseInfo>,
}

impl Conn {
    pub(crate) fn new<T: Transport + 'static>(transport: T) -> Self {
        Self {
            inner: Arc::new(transport),
            noise: None,
        }
    }

    pub(crate) fn local(stream: Stream) -> Self {
        Self::new(stream)
    }

    pub(crate) fn noise(stream: NoiseStream<TcpStream>, control: TcpStream, ik: bool) -> Self {
        let info = NoiseInfo {
            handshake_hash: stream.handshake_hash(),
            remote_static: stream.remote_static(),
            ik,
        };
        let transport = NoiseTransport {
            stream: Mutex::new(stream),
            control,
            incoming: Mutex::new(VecDeque::new()),
        };
        Self {
            inner: Arc::new(transport),
            noise: Some(info),
        }
    }

    pub(crate) fn noise_info(&self) -> Option<NoiseInfo> {
        self.noise
    }

    pub(crate) fn set_read_timeout(&self, timeout: Option<Duration>) {
        self.inner.set_read_timeout(timeout);
    }

    pub(crate) fn shutdown(&self) {
        self.inner.shutdown();
    }
}

impl Read for Conn {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        self.inner.read(buf)
    }
}

impl Write for Conn {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        self.inner.write(buf)
    }

    fn flush(&mut self) -> io::Result<()> {
        self.inner.flush()
    }
}

struct NoiseTransport {
    stream: Mutex<NoiseStream<TcpStream>>,
    control: TcpStream,
    incoming: Mutex<VecDeque<u8>>,
}

impl NoiseTransport {
    fn wait_for_data(&self) -> io::Result<()> {
        let mut byte = [0_u8; 1];
        loop {
            match self.control.peek(&mut byte) {
                Ok(0) => {
                    return Err(io::Error::new(
                        io::ErrorKind::UnexpectedEof,
                        "the peer closed the noise connection",
                    ));
                }
                Ok(_) => return Ok(()),
                Err(error) if error.kind() == io::ErrorKind::Interrupted => {}
                Err(error) => return Err(error),
            }
        }
    }
}

impl Transport for NoiseTransport {
    fn read(&self, buf: &mut [u8]) -> io::Result<usize> {
        loop {
            {
                let mut incoming = kg_process::lock(&self.incoming);
                if !incoming.is_empty() {
                    let count = buf.len().min(incoming.len());
                    for slot in buf.iter_mut().take(count) {
                        *slot = incoming.pop_front().unwrap_or(0);
                    }
                    return Ok(count);
                }
            }
            self.wait_for_data()?;
            let message = {
                let mut stream = kg_process::lock(&self.stream);
                stream.read_message(MAX_FRAME_BYTES.saturating_add(2))?
            };
            let Some(message) = message else {
                return Ok(0);
            };
            if message.is_empty() {
                continue;
            }
            let mut incoming = kg_process::lock(&self.incoming);
            incoming.extend(message.iter().copied());
            if message.last() != Some(&b'\n') {
                incoming.push_back(b'\n');
            }
        }
    }

    fn write(&self, buf: &[u8]) -> io::Result<usize> {
        let mut stream = kg_process::lock(&self.stream);
        stream.write_message(buf)?;
        Ok(buf.len())
    }

    fn flush(&self) -> io::Result<()> {
        Ok(())
    }

    fn shutdown(&self) {
        let _ = self.control.shutdown(std::net::Shutdown::Both);
    }

    fn set_read_timeout(&self, timeout: Option<Duration>) {
        let _ = self.control.set_read_timeout(timeout);
    }
}

macro_rules! stream_transport {
    ($ty:ty, |$stream:ident| $shutdown:block) => {
        impl Transport for $ty {
            fn read(&self, buf: &mut [u8]) -> io::Result<usize> {
                let mut $stream = self;
                Read::read(&mut $stream, buf)
            }

            fn write(&self, buf: &[u8]) -> io::Result<usize> {
                let mut $stream = self;
                Write::write(&mut $stream, buf)
            }

            fn flush(&self) -> io::Result<()> {
                let mut $stream = self;
                Write::flush(&mut $stream)
            }

            fn shutdown(&self) {
                let $stream = self;
                $shutdown
            }
        }
    };
}

stream_transport!(Stream, |stream| {
    Stream::shutdown(stream);
});

impl Transport for TcpStream {
    fn read(&self, buf: &mut [u8]) -> io::Result<usize> {
        let mut stream = self;
        Read::read(&mut stream, buf)
    }

    fn write(&self, buf: &[u8]) -> io::Result<usize> {
        let mut stream = self;
        Write::write(&mut stream, buf)
    }

    fn flush(&self) -> io::Result<()> {
        let mut stream = self;
        Write::flush(&mut stream)
    }

    fn shutdown(&self) {
        let _ = TcpStream::shutdown(self, std::net::Shutdown::Both);
    }

    fn set_read_timeout(&self, timeout: Option<Duration>) {
        let _ = TcpStream::set_read_timeout(self, timeout);
    }
}
