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

    #[must_use]
    pub const fn max_frame_bytes(&self) -> usize {
        self.max_frame_bytes
    }

    #[cfg(test)]
    pub fn set_max_frame_bytes(&mut self, limit: usize) {
        self.max_frame_bytes = limit;
    }

    /// # Errors
    /// Returns an I/O error when the input is over the limit, the buffer was left incomplete, or
    /// its bytes are not UTF-8.
    pub fn take_line(&mut self, input: &[u8]) -> io::Result<(usize, Option<String>)> {
        if input.is_empty() {
            if self.buffer.is_empty() {
                return Ok((0, None));
            }
            return Err(io::Error::new(
                io::ErrorKind::UnexpectedEof,
                "the peer closed the connection inside a frame",
            ));
        }
        let limit = self.max_frame_bytes.saturating_add(2);
        let (take, ended) = match input.iter().position(|byte| *byte == b'\n') {
            Some(index) => (index + 1, true),
            None => (input.len(), false),
        };
        if self.buffer.len().saturating_add(take) > limit {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "the frame is over the size limit",
            ));
        }
        self.buffer.extend_from_slice(&input[..take]);
        if !ended {
            return Ok((take, None));
        }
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
        String::from_utf8(bytes)
            .map(|line| (take, Some(line)))
            .map_err(|error| io::Error::new(io::ErrorKind::InvalidData, error))
    }

    /// # Errors
    /// Returns an I/O error when reading fails, the frame is over the limit, or its bytes are not
    /// UTF-8.
    pub fn read_line(&mut self, reader: &mut impl BufRead) -> io::Result<Option<String>> {
        loop {
            let buf = match reader.fill_buf() {
                Ok(buf) => buf,
                Err(error) if error.kind() == io::ErrorKind::Interrupted => continue,
                Err(error) => return Err(error),
            };
            let (take, line) = self.take_line(buf)?;
            reader.consume(take);
            if let Some(line) = line {
                return Ok(Some(line));
            }
            if take == 0 {
                return Ok(None);
            }
        }
    }
}
