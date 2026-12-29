use std::{
    io::{self, Read, Write},
    net::TcpStream,
    time::Duration,
};

use kg_protocol::NoiseStream;

pub(super) struct NoiseConn {
    stream: NoiseStream<TcpStream>,
    control: TcpStream,
    pending: Vec<u8>,
    offset: usize,
}

impl NoiseConn {
    pub(super) fn new(stream: NoiseStream<TcpStream>, control: TcpStream) -> Self {
        Self {
            stream,
            control,
            pending: Vec::new(),
            offset: 0,
        }
    }

    pub(super) fn set_read_timeout(&self, timeout: Option<Duration>) {
        let _ = self.control.set_read_timeout(timeout);
    }
}

impl Read for NoiseConn {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        if self.offset >= self.pending.len() {
            let Some(line) = self.stream.read_frame_line()? else {
                return Ok(0);
            };
            self.pending = line.into_bytes();
            self.offset = 0;
        }
        let remaining = &self.pending[self.offset..];
        let count = buf.len().min(remaining.len());
        buf[..count].copy_from_slice(&remaining[..count]);
        self.offset += count;
        Ok(count)
    }
}

impl Write for NoiseConn {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        self.stream.write_message(buf)?;
        Ok(buf.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}
