use std::collections::VecDeque;
use std::io::{self, BufRead, Read};

use crate::{FrameReader, MAX_PREAUTH_FRAME_BYTES};

struct Scripted {
    chunks: VecDeque<Result<Vec<u8>, io::ErrorKind>>,
    current: Vec<u8>,
    offset: usize,
}

impl Scripted {
    fn new(chunks: Vec<Result<Vec<u8>, io::ErrorKind>>) -> Self {
        Self {
            chunks: chunks.into(),
            current: Vec::new(),
            offset: 0,
        }
    }
}

impl Read for Scripted {
    fn read(&mut self, _buf: &mut [u8]) -> io::Result<usize> {
        Ok(0)
    }
}

impl BufRead for Scripted {
    fn fill_buf(&mut self) -> io::Result<&[u8]> {
        while self.offset >= self.current.len() {
            self.current.clear();
            self.offset = 0;
            match self.chunks.pop_front() {
                Some(Ok(bytes)) => self.current = bytes,
                Some(Err(kind)) => return Err(io::Error::new(kind, "scripted error")),
                None => return Ok(&[]),
            }
        }
        Ok(&self.current[self.offset..])
    }

    fn consume(&mut self, amount: usize) {
        self.offset += amount;
    }
}

#[test]
fn frame_reader_preserves_partial_bytes_across_would_block() {
    let mut reader = Scripted::new(vec![
        Ok(b"{\"type\":".to_vec()),
        Err(io::ErrorKind::WouldBlock),
        Ok(b"\"ping\"}\n".to_vec()),
    ]);
    let mut frames = FrameReader::new(1024);
    let error = frames.read_line(&mut reader).unwrap_err();
    assert_eq!(error.kind(), io::ErrorKind::WouldBlock);
    let line = frames.read_line(&mut reader).unwrap().unwrap();
    assert_eq!(line, "{\"type\":\"ping\"}\n");
    assert_eq!(frames.read_line(&mut reader).unwrap(), None);
}

#[test]
fn frame_reader_preserves_partial_bytes_across_timed_out_and_multiple_lines() {
    let mut reader = Scripted::new(vec![
        Ok(b"one".to_vec()),
        Err(io::ErrorKind::TimedOut),
        Ok(b"-two\nthree\nfour\n".to_vec()),
    ]);
    let mut frames = FrameReader::new(1024);
    assert_eq!(
        frames.read_line(&mut reader).unwrap_err().kind(),
        io::ErrorKind::TimedOut
    );
    assert_eq!(frames.read_line(&mut reader).unwrap().unwrap(), "one-two\n");
    assert_eq!(frames.read_line(&mut reader).unwrap().unwrap(), "three\n");
    assert_eq!(frames.read_line(&mut reader).unwrap().unwrap(), "four\n");
    assert_eq!(frames.read_line(&mut reader).unwrap(), None);
}

#[test]
fn frame_reader_enforces_preauth_limit_and_updates() {
    let exact = format!("{}\n", "x".repeat(MAX_PREAUTH_FRAME_BYTES));
    let mut reader = Scripted::new(vec![Ok(exact.into_bytes())]);
    let mut frames = FrameReader::new(MAX_PREAUTH_FRAME_BYTES);
    let line = frames.read_line(&mut reader).unwrap().unwrap();
    assert_eq!(line.len(), MAX_PREAUTH_FRAME_BYTES + 1);

    let too_big = format!("{}\n", "x".repeat(MAX_PREAUTH_FRAME_BYTES + 1));
    let mut reader = Scripted::new(vec![Ok(too_big.into_bytes())]);
    let mut frames = FrameReader::new(MAX_PREAUTH_FRAME_BYTES);
    let error = frames.read_line(&mut reader).unwrap_err();
    assert_eq!(error.kind(), io::ErrorKind::InvalidData);

    let mut reader = Scripted::new(vec![Ok(b"12345678\n123456789\n".to_vec())]);
    let mut frames = FrameReader::new(4);
    frames.set_max_frame_bytes(8);
    assert_eq!(
        frames.read_line(&mut reader).unwrap().unwrap(),
        "12345678\n"
    );
    assert_eq!(
        frames.read_line(&mut reader).unwrap_err().kind(),
        io::ErrorKind::InvalidData
    );
}

#[test]
fn frame_reader_rejects_eof_mid_frame_and_bad_utf8() {
    let mut reader = Scripted::new(vec![Ok(b"partial".to_vec())]);
    let mut frames = FrameReader::new(64);
    assert_eq!(
        frames.read_line(&mut reader).unwrap_err().kind(),
        io::ErrorKind::UnexpectedEof
    );
    let mut reader = Scripted::new(vec![Ok(vec![0xff, b'\n'])]);
    let mut frames = FrameReader::new(64);
    assert_eq!(
        frames.read_line(&mut reader).unwrap_err().kind(),
        io::ErrorKind::InvalidData
    );
    let mut empty = Scripted::new(vec![]);
    assert_eq!(frames.read_line(&mut empty).unwrap(), None);
}

#[test]
fn frame_reader_retries_interrupted_reads() {
    let mut reader = Scripted::new(vec![Err(io::ErrorKind::Interrupted), Ok(b"ok\n".to_vec())]);
    let mut frames = FrameReader::new(16);
    assert_eq!(frames.read_line(&mut reader).unwrap().unwrap(), "ok\n");
}
