//! Wire format between Werkterm (client) and `werkterm-elevate` (server).
//!
//! Every frame is `type (1 byte) | payload length (u32, little endian) | payload`.
//! Payloads are at most [`MAX_PAYLOAD`] bytes; a longer length is rejected as soon as the
//! header is complete, before any payload is buffered. Unknown types, frames sent by the
//! wrong side and fixed-size payloads of the wrong size are protocol errors; the receiver
//! must then drop the connection.

use std::fmt;

/// Largest payload of one frame. Longer input or output is split into several frames.
pub const MAX_PAYLOAD: usize = 64 * 1024;
/// Type byte plus little-endian `u32` length.
pub const HEADER_LEN: usize = 5;
/// Length of the one-time token (256 bit).
pub const TOKEN_LEN: usize = 32;

/// Exit codes of the helper process when it ends before or instead of reporting a shell exit
/// over the pipe. Werkterm only sees them when the pipe never became usable.
pub mod exit_code {
    /// Command line missing or invalid.
    pub const USAGE: u8 = 2;
    /// The Werkterm process given on the command line does not exist (any more).
    pub const PARENT: u8 = 3;
    /// The pipe could not be created, e.g. because a pipe with that name already exists.
    pub const PIPE: u8 = 4;
    /// No client connected in time, or Werkterm ended while waiting.
    pub const NO_CLIENT: u8 = 5;
    /// The client had the wrong process id or sent a wrong token.
    pub const REJECTED: u8 = 6;
    /// The shell could not be started.
    pub const SPAWN: u8 = 7;
}

/// Which side sent a frame.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Peer {
    /// Werkterm.
    Client,
    /// `werkterm-elevate`.
    Helper,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Message {
    /// Client, first frame: the one-time token from the helper's command line.
    Hello { token: [u8; TOKEN_LEN] },
    /// Client: keyboard input for the shell.
    Input(Vec<u8>),
    /// Client: new terminal size.
    Resize { cols: u16, rows: u16 },
    /// Helper: the shell runs (process id of the shell).
    Ready { pid: u32 },
    /// Helper: terminal output.
    Output(Vec<u8>),
    /// Helper: the shell ended with this exit code; the helper closes the pipe afterwards.
    Exit { code: u32 },
    /// Helper: the shell could not be started (Win32 error code).
    Failed { error: u32 },
}

const HELLO: u8 = 0x01;
const INPUT: u8 = 0x02;
const RESIZE: u8 = 0x03;
const READY: u8 = 0x81;
const OUTPUT: u8 = 0x82;
const EXIT: u8 = 0x83;
const FAILED: u8 = 0x84;

impl Message {
    fn kind(&self) -> u8 {
        match self {
            Self::Hello { .. } => HELLO,
            Self::Input(_) => INPUT,
            Self::Resize { .. } => RESIZE,
            Self::Ready { .. } => READY,
            Self::Output(_) => OUTPUT,
            Self::Exit { .. } => EXIT,
            Self::Failed { .. } => FAILED,
        }
    }

    /// The side that may send this message.
    pub fn sender(&self) -> Peer {
        sender_of(self.kind()).unwrap_or(Peer::Client)
    }
}

fn sender_of(kind: u8) -> Option<Peer> {
    match kind {
        HELLO | INPUT | RESIZE => Some(Peer::Client),
        READY | OUTPUT | EXIT | FAILED => Some(Peer::Helper),
        _ => None,
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ProtocolError {
    /// Payload length above [`MAX_PAYLOAD`].
    TooLarge(usize),
    /// Type byte not defined.
    UnknownType(u8),
    /// Defined type, but sent by the other side.
    WrongSender(u8),
    /// Fixed-size payload with the wrong length.
    BadLength { kind: u8, len: usize },
}

impl fmt::Display for ProtocolError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::TooLarge(len) => write!(f, "frame of {len} bytes exceeds {MAX_PAYLOAD}"),
            Self::UnknownType(kind) => write!(f, "unknown frame type 0x{kind:02x}"),
            Self::WrongSender(kind) => write!(f, "frame type 0x{kind:02x} from the wrong side"),
            Self::BadLength { kind, len } => {
                write!(f, "frame type 0x{kind:02x} with invalid length {len}")
            }
        }
    }
}

impl std::error::Error for ProtocolError {}

/// Appends one frame. Fails only for data payloads above [`MAX_PAYLOAD`].
pub fn encode_into(message: &Message, out: &mut Vec<u8>) -> Result<(), ProtocolError> {
    let mut fixed = [0_u8; TOKEN_LEN];
    let payload: &[u8] = match message {
        Message::Hello { token } => token,
        Message::Input(data) | Message::Output(data) => data,
        Message::Resize { cols, rows } => {
            fixed[..2].copy_from_slice(&cols.to_le_bytes());
            fixed[2..4].copy_from_slice(&rows.to_le_bytes());
            &fixed[..4]
        }
        Message::Ready { pid } => {
            fixed[..4].copy_from_slice(&pid.to_le_bytes());
            &fixed[..4]
        }
        Message::Exit { code } => {
            fixed[..4].copy_from_slice(&code.to_le_bytes());
            &fixed[..4]
        }
        Message::Failed { error } => {
            fixed[..4].copy_from_slice(&error.to_le_bytes());
            &fixed[..4]
        }
    };
    if payload.len() > MAX_PAYLOAD {
        return Err(ProtocolError::TooLarge(payload.len()));
    }
    out.reserve(HEADER_LEN + payload.len());
    out.push(message.kind());
    out.extend_from_slice(&(payload.len() as u32).to_le_bytes());
    out.extend_from_slice(payload);
    Ok(())
}

/// One frame as bytes.
pub fn encode(message: &Message) -> Result<Vec<u8>, ProtocolError> {
    let mut out = Vec::new();
    encode_into(message, &mut out)?;
    Ok(out)
}

/// Input of any length as consecutive frames (none for empty input).
pub fn encode_input(data: &[u8]) -> Vec<u8> {
    encode_chunks(data, Message::Input)
}

/// Output of any length as consecutive frames (none for empty output).
pub fn encode_output(data: &[u8]) -> Vec<u8> {
    encode_chunks(data, Message::Output)
}

fn encode_chunks(data: &[u8], make: fn(Vec<u8>) -> Message) -> Vec<u8> {
    let mut out = Vec::with_capacity(data.len() + data.len().div_ceil(MAX_PAYLOAD) * HEADER_LEN);
    for chunk in data.chunks(MAX_PAYLOAD) {
        encode_into(&make(chunk.to_vec()), &mut out).expect("chunk fits into one frame");
    }
    out
}

/// Incremental decoder for a byte stream; accepts only frames of one sender.
#[derive(Debug)]
pub struct Decoder {
    from: Peer,
    buffer: Vec<u8>,
    failed: Option<ProtocolError>,
}

impl Decoder {
    /// Decoder for frames sent by `from`.
    pub fn new(from: Peer) -> Self {
        Self {
            from,
            buffer: Vec::new(),
            failed: None,
        }
    }

    /// Adds received bytes. Call [`Decoder::next_message`] until it returns `Ok(None)`.
    pub fn push(&mut self, data: &[u8]) {
        if self.failed.is_none() {
            self.buffer.extend_from_slice(data);
        }
    }

    /// Bytes received but not yet returned as a message.
    pub fn buffered(&self) -> usize {
        self.buffer.len()
    }

    /// Next complete frame, `Ok(None)` for an incomplete one. After an error the decoder stays
    /// failed: the stream position is lost, so the connection must be dropped.
    pub fn next_message(&mut self) -> Result<Option<Message>, ProtocolError> {
        if let Some(error) = &self.failed {
            return Err(error.clone());
        }
        let result = self.parse();
        if let Err(error) = &result {
            self.failed = Some(error.clone());
            self.buffer = Vec::new();
        }
        result
    }

    fn parse(&mut self) -> Result<Option<Message>, ProtocolError> {
        let Some(&kind) = self.buffer.first() else {
            return Ok(None);
        };
        match sender_of(kind) {
            None => return Err(ProtocolError::UnknownType(kind)),
            Some(sender) if sender != self.from => return Err(ProtocolError::WrongSender(kind)),
            Some(_) => {}
        }
        if self.buffer.len() < HEADER_LEN {
            return Ok(None);
        }
        let len = u32::from_le_bytes(self.buffer[1..HEADER_LEN].try_into().expect("4 bytes"));
        let len = usize::try_from(len).unwrap_or(usize::MAX);
        if len > MAX_PAYLOAD {
            return Err(ProtocolError::TooLarge(len));
        }
        let fixed = match kind {
            HELLO => Some(TOKEN_LEN),
            RESIZE | READY | EXIT | FAILED => Some(4),
            _ => None,
        };
        if fixed.is_some_and(|expected| expected != len) {
            return Err(ProtocolError::BadLength { kind, len });
        }
        if self.buffer.len() < HEADER_LEN + len {
            return Ok(None);
        }
        let payload: Vec<u8> = self
            .buffer
            .drain(..HEADER_LEN + len)
            .skip(HEADER_LEN)
            .collect();
        let word = || u32::from_le_bytes(payload[..4].try_into().expect("4 bytes"));
        Ok(Some(match kind {
            HELLO => Message::Hello {
                token: payload[..].try_into().expect("token length checked"),
            },
            INPUT => Message::Input(payload),
            RESIZE => Message::Resize {
                cols: u16::from_le_bytes([payload[0], payload[1]]),
                rows: u16::from_le_bytes([payload[2], payload[3]]),
            },
            READY => Message::Ready { pid: word() },
            OUTPUT => Message::Output(payload),
            EXIT => Message::Exit { code: word() },
            FAILED => Message::Failed { error: word() },
            _ => unreachable!("type checked above"),
        }))
    }
}

/// Compares two tokens in time that depends only on the length, not on the contents.
pub fn tokens_equal(a: &[u8], b: &[u8]) -> bool {
    if a.len() != b.len() {
        return false;
    }
    let difference = a
        .iter()
        .zip(b)
        .fold(0_u8, |acc, (x, y)| acc | std::hint::black_box(x ^ y));
    std::hint::black_box(difference) == 0
}

#[cfg(test)]
mod tests {
    use super::*;

    fn all_messages() -> Vec<Message> {
        vec![
            Message::Hello { token: [0xa5; 32] },
            Message::Input(b"dir\r".to_vec()),
            Message::Input(Vec::new()),
            Message::Resize {
                cols: 132,
                rows: 0xfffe,
            },
            Message::Ready { pid: 0x1234_5678 },
            Message::Output(vec![0x1b, b'[', b'm', 0, 0xff]),
            Message::Exit { code: u32::MAX },
            Message::Failed { error: 2 },
        ]
    }

    fn decode_all(from: Peer, bytes: &[u8]) -> Result<Vec<Message>, ProtocolError> {
        let mut decoder = Decoder::new(from);
        decoder.push(bytes);
        let mut messages = Vec::new();
        while let Some(message) = decoder.next_message()? {
            messages.push(message);
        }
        assert_eq!(decoder.buffered(), 0);
        Ok(messages)
    }

    #[test]
    fn round_trips_every_message_type() {
        for message in all_messages() {
            let bytes = encode(&message).unwrap();
            assert_eq!(
                decode_all(message.sender(), &bytes).unwrap(),
                std::slice::from_ref(&message)
            );
        }
    }

    #[test]
    fn uses_the_documented_layout() {
        assert_eq!(
            encode(&Message::Resize { cols: 80, rows: 24 }).unwrap(),
            [0x03, 4, 0, 0, 0, 80, 0, 24, 0]
        );
        assert_eq!(
            encode(&Message::Exit { code: 1 }).unwrap(),
            [0x83, 4, 0, 0, 0, 1, 0, 0, 0]
        );
        assert_eq!(
            encode(&Message::Output(b"ab".to_vec())).unwrap(),
            [0x82, 2, 0, 0, 0, b'a', b'b']
        );
    }

    #[test]
    fn decodes_frames_split_at_every_byte() {
        let messages: Vec<_> = all_messages()
            .into_iter()
            .filter(|message| message.sender() == Peer::Helper)
            .collect();
        let mut stream = Vec::new();
        for message in &messages {
            encode_into(message, &mut stream).unwrap();
        }
        for split in 0..=stream.len() {
            let mut decoder = Decoder::new(Peer::Helper);
            let mut received = Vec::new();
            for part in [&stream[..split], &stream[split..]] {
                decoder.push(part);
                while let Some(message) = decoder.next_message().unwrap() {
                    received.push(message);
                }
            }
            assert_eq!(received, messages, "split at {split}");
        }
        // Byte by byte: nothing is returned before a frame is complete.
        let mut decoder = Decoder::new(Peer::Helper);
        let frame = encode(&Message::Output(vec![7; 10])).unwrap();
        for (index, byte) in frame.iter().enumerate() {
            decoder.push(&[*byte]);
            let message = decoder.next_message().unwrap();
            assert_eq!(message.is_some(), index == frame.len() - 1);
        }
    }

    #[test]
    fn splits_long_data_into_maximal_frames() {
        let data: Vec<u8> = (0..MAX_PAYLOAD * 2 + 3).map(|i| i as u8).collect();
        let stream = encode_output(&data);
        let messages = decode_all(Peer::Helper, &stream).unwrap();
        let sizes: Vec<_> = messages
            .iter()
            .map(|message| match message {
                Message::Output(chunk) => chunk.len(),
                other => panic!("unexpected {other:?}"),
            })
            .collect();
        assert_eq!(sizes, [MAX_PAYLOAD, MAX_PAYLOAD, 3]);
        let joined: Vec<u8> = messages
            .into_iter()
            .flat_map(|message| match message {
                Message::Output(chunk) => chunk,
                _ => unreachable!(),
            })
            .collect();
        assert_eq!(joined, data);
        assert!(encode_input(b"").is_empty());
        assert_eq!(
            decode_all(Peer::Client, &encode_input(b"x")).unwrap(),
            [Message::Input(b"x".to_vec())]
        );
    }

    #[test]
    fn rejects_frames_above_the_maximum_before_buffering_them() {
        assert_eq!(
            encode(&Message::Input(vec![0; MAX_PAYLOAD + 1])),
            Err(ProtocolError::TooLarge(MAX_PAYLOAD + 1))
        );
        assert!(encode(&Message::Input(vec![0; MAX_PAYLOAD])).is_ok());
        for len in [MAX_PAYLOAD as u32 + 1, u32::MAX] {
            let mut decoder = Decoder::new(Peer::Helper);
            let mut header = vec![OUTPUT];
            header.extend_from_slice(&len.to_le_bytes());
            decoder.push(&header);
            assert_eq!(
                decoder.next_message(),
                Err(ProtocolError::TooLarge(len as usize))
            );
            // The decoder stays failed and drops further data.
            decoder.push(&[0; 16]);
            assert_eq!(decoder.buffered(), 0);
            assert!(decoder.next_message().is_err());
        }
    }

    #[test]
    fn rejects_unknown_types_wrong_senders_and_bad_lengths() {
        assert_eq!(
            decode_all(Peer::Helper, &[0x7f]),
            Err(ProtocolError::UnknownType(0x7f))
        );
        // A helper frame arriving at the helper, and vice versa, is rejected from its type byte.
        assert_eq!(
            decode_all(Peer::Client, &[OUTPUT]),
            Err(ProtocolError::WrongSender(OUTPUT))
        );
        assert_eq!(
            decode_all(Peer::Helper, &[INPUT]),
            Err(ProtocolError::WrongSender(INPUT))
        );
        for (kind, len, from) in [
            (HELLO, 31, Peer::Client),
            (HELLO, 33, Peer::Client),
            (RESIZE, 3, Peer::Client),
            (READY, 5, Peer::Helper),
            (EXIT, 0, Peer::Helper),
            (FAILED, 8, Peer::Helper),
        ] {
            let mut frame = vec![kind];
            frame.extend_from_slice(&(len as u32).to_le_bytes());
            frame.resize(HEADER_LEN + len, 0);
            assert_eq!(
                decode_all(from, &frame),
                Err(ProtocolError::BadLength { kind, len })
            );
        }
    }

    #[test]
    fn compares_tokens() {
        let token = [3_u8; TOKEN_LEN];
        let mut other = token;
        assert!(tokens_equal(&token, &other));
        other[TOKEN_LEN - 1] ^= 1;
        assert!(!tokens_equal(&token, &other));
        assert!(!tokens_equal(&token, &token[..TOKEN_LEN - 1]));
        assert!(tokens_equal(&[], &[]));
    }
}
