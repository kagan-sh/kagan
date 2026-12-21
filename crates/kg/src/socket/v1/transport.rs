use std::{
    io::{self, Read, Write},
    net::TcpStream,
    sync::Arc,
};

use crate::local_socket::Stream;

pub(crate) trait Transport: Send + Sync {
    fn read(&self, buf: &mut [u8]) -> io::Result<usize>;
    fn write(&self, buf: &[u8]) -> io::Result<usize>;
    fn flush(&self) -> io::Result<()>;
    fn shutdown(&self);
}

#[derive(Clone)]
pub(crate) struct Conn(Arc<dyn Transport>);

impl Conn {
    pub(crate) fn new<T: Transport + 'static>(transport: T) -> Self {
        Self(Arc::new(transport))
    }

    pub(crate) fn local(stream: Stream) -> Self {
        Self::new(stream)
    }

    pub(crate) fn tcp(stream: TcpStream) -> Self {
        Self::new(stream)
    }

    pub(crate) fn shutdown(&self) {
        self.0.shutdown();
    }
}

impl Read for Conn {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        self.0.read(buf)
    }
}

impl Write for Conn {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        self.0.write(buf)
    }

    fn flush(&mut self) -> io::Result<()> {
        self.0.flush()
    }
}

macro_rules! transport {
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

transport!(Stream, |stream| {
    Stream::shutdown(stream);
});

transport!(TcpStream, |stream| {
    let _ = TcpStream::shutdown(stream, std::net::Shutdown::Both);
});
