use std::{
    collections::VecDeque,
    io::{self, Read, Write},
    net::TcpStream,
    time::Duration,
};

use kg_protocol::{MAX_FRAME_BYTES, NoiseStream};

pub(super) struct NoiseConn {
    stream: NoiseStream<TcpStream>,
    control: TcpStream,
    incoming: VecDeque<u8>,
}

impl NoiseConn {
    pub(super) fn new(stream: NoiseStream<TcpStream>, control: TcpStream) -> Self {
        Self {
            stream,
            control,
            incoming: VecDeque::new(),
        }
    }

    pub(super) fn set_read_timeout(&self, timeout: Option<Duration>) {
        let _ = self.control.set_read_timeout(timeout);
    }
}

impl Read for NoiseConn {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        loop {
            if !self.incoming.is_empty() {
                let count = buf.len().min(self.incoming.len());
                for slot in buf.iter_mut().take(count) {
                    *slot = self.incoming.pop_front().unwrap_or(0);
                }
                return Ok(count);
            }
            let Some(message) = self
                .stream
                .read_message(MAX_FRAME_BYTES.saturating_add(2))?
            else {
                return Ok(0);
            };
            if message.is_empty() {
                continue;
            }
            let missing_newline = message.last() != Some(&b'\n');
            self.incoming.extend(message);
            if missing_newline {
                self.incoming.push_back(b'\n');
            }
        }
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
