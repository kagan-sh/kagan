use std::io::{self, BufRead};

#[derive(Debug)]
pub struct FrameReader {
    buffer: Vec<u8>,
    max_frame_bytes: usize,
}

impl FrameReader {
    #[must_use]
    pub const fn new(max_frame_bytes: usize) -> Self {
        Self {
            buffer: Vec::new(),
            max_frame_bytes,
        }
    }

    #[cfg(test)]
    pub fn set_max_frame_bytes(&mut self, limit: usize) {
        self.max_frame_bytes = limit;
    }

    /// # Errors
    /// Returns an I/O error when reading fails, the frame is over the limit, or its bytes are not
    /// UTF-8.
    pub fn read_line(&mut self, reader: &mut impl BufRead) -> io::Result<Option<String>> {
        let limit = self.max_frame_bytes.saturating_add(2);
        loop {
            let buf = match reader.fill_buf() {
                Ok(buf) => buf,
                Err(error) if error.kind() == io::ErrorKind::Interrupted => continue,
                Err(error) => return Err(error),
            };
            if buf.is_empty() {
                if self.buffer.is_empty() {
                    return Ok(None);
                }
                return Err(io::Error::new(
                    io::ErrorKind::UnexpectedEof,
                    "the peer closed the connection inside a frame",
                ));
            }
            let (take, ended) = match buf.iter().position(|byte| *byte == b'\n') {
                Some(index) => (index + 1, true),
                None => (buf.len(), false),
            };
            if self.buffer.len() + take > limit {
                return Err(io::Error::new(
                    io::ErrorKind::InvalidData,
                    "the frame is over the size limit",
                ));
            }
            self.buffer.extend_from_slice(&buf[..take]);
            reader.consume(take);
            if ended {
                let bytes = std::mem::take(&mut self.buffer);
                let content = if bytes.ends_with(b"\r\n") {
                    &bytes[..bytes.len() - 2]
                } else {
                    &bytes[..bytes.len() - 1]
                };
                if content.len() > self.max_frame_bytes {
                    return Err(io::Error::new(
                        io::ErrorKind::InvalidData,
                        "the frame is over the size limit",
                    ));
                }
                return String::from_utf8(bytes)
                    .map(Some)
                    .map_err(|error| io::Error::new(io::ErrorKind::InvalidData, error));
            }
        }
    }
}
