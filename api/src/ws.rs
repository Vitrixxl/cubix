//! WebSocket frames (RFC 6455), as this server uses them: a socket mostly idles, thousands of them open at once, so one
//! holds a small buffer and no thread; and what a stranger may send is bounded before it is buffered, by a limit that
//! grows once they sign in. That limit, changed on an open socket, is what the usual crates do not offer.

use crate::http::{Req, Res, empty, plain, text};
use base64ct::{Base64, Encoding as _};
use hyper::{
    StatusCode,
    body::Bytes,
    header::{self, HeaderName, HeaderValue},
    upgrade::{OnUpgrade, Upgraded},
};
use hyper_util::rt::TokioIo;
use std::time::Duration;
use tokio::{
    io::{AsyncRead, AsyncReadExt as _, AsyncWrite, AsyncWriteExt as _},
    time::Instant,
};

/// Answers a handshake; then the connection becomes a socket (`Ws::open`).
pub fn upgrade(req: &mut Req) -> Result<(Res, OnUpgrade), Res> {
    let names = |name: HeaderName, value: &str| {
        let mut tokens = req.head.headers.get_all(name).iter().filter_map(|v| v.to_str().ok()).flat_map(|v| v.split(','));
        tokens.any(|token| token.trim().eq_ignore_ascii_case(value))
    };
    let refuse = |status: StatusCode| {
        let mut res = plain(status, format!("{}\n", status.canonical_reason().unwrap_or("")));
        res.headers_mut().insert(header::SEC_WEBSOCKET_VERSION, HeaderValue::from_static("13"));
        res
    };
    let key = text(&req.head.headers, header::SEC_WEBSOCKET_KEY);
    if !names(header::CONNECTION, "upgrade") || !names(header::UPGRADE, "websocket") {
        return Err(refuse(StatusCode::BAD_REQUEST));
    }
    if req.method() != "GET" {
        return Err(refuse(StatusCode::METHOD_NOT_ALLOWED));
    }
    // Sixteen bytes in base64; some clients leave stray bits in the last character, which a strict decoder refuses.
    let nonce = key.strip_suffix("==").is_some_and(|key| key.len() == 22 && key.bytes().all(|c| c.is_ascii_alphanumeric() || b"+/".contains(&c)));
    if !names(header::SEC_WEBSOCKET_VERSION, "13") || !nonce {
        return Err(refuse(StatusCode::BAD_REQUEST));
    }
    let digest = aws_lc_rs::digest::digest(&aws_lc_rs::digest::SHA1_FOR_LEGACY_USE_ONLY, format!("{key}258EAFA5-E914-47DA-95CA-C5AB0DC85B11").as_bytes());
    let mut res = empty(StatusCode::SWITCHING_PROTOCOLS);
    crate::http::set(&mut res, header::SEC_WEBSOCKET_ACCEPT, &Base64::encode_string(digest.as_ref()));
    res.headers_mut().insert(header::CONNECTION, HeaderValue::from_static("Upgrade"));
    res.headers_mut().insert(header::UPGRADE, HeaderValue::from_static("websocket"));
    let upgrade = req.head.extensions.remove::<OnUpgrade>().ok_or_else(|| refuse(StatusCode::INTERNAL_SERVER_ERROR))?;
    Ok((res, upgrade))
}

/// Adds a whole message as a frame.
fn put(out: &mut Vec<u8>, kind: u8, payload: &[u8]) {
    out.reserve(payload.len() + 10);
    out.push(0x80 | kind);
    match payload.len() {
        n @ 0..=125 => out.push(n as u8),
        n @ 126..=65535 => {
            out.push(126);
            out.extend_from_slice(&(n as u16).to_be_bytes());
        }
        n => {
            out.push(127);
            out.extend_from_slice(&(n as u64).to_be_bytes());
        }
    }
    out.extend_from_slice(payload);
}

const TEXT: u8 = 1;
const BINARY: u8 = 2;
const CLOSE: u8 = 8;
const PING: u8 = 9;
const PONG: u8 = 10;

/// A message; sent to many, its bytes are shared.
#[derive(Clone, Debug, PartialEq)]
pub enum Message {
    Text(Bytes),
    Binary(Bytes),
    /// To answer with `pong`.
    Ping(Vec<u8>),
    Pong,
}

impl Message {
    /// Adds it to what `Ws::write` sends.
    pub fn put(&self, out: &mut Vec<u8>) {
        match self {
            Message::Text(text) => put(out, TEXT, text),
            Message::Binary(bytes) => put(out, BINARY, bytes),
            Message::Ping(_) | Message::Pong => {}
        }
    }
}

/// Why a socket has no more messages: the close frame to answer with, none when the connection is gone.
#[derive(Debug, PartialEq)]
pub struct Closed(pub Option<(u16, String)>);

/// A peer that does not read what it is sent within that time is gone.
const SEND: Duration = Duration::from_secs(15);

pub struct Ws<S = TokioIo<Upgraded>> {
    io: S,
    /// What was read, its first `taken` bytes taken already.
    buffer: Vec<u8>,
    taken: usize,
    /// A message under way, its kind and its bytes: it may come in several frames.
    message: Option<(u8, Vec<u8>)>,
    /// The largest message taken.
    pub limit: usize,
    /// When something last came: a part of a long message says the peer is there as well as a pong.
    pub heard: Instant,
}

impl Ws {
    pub async fn open(upgrade: OnUpgrade, limit: usize) -> Option<Self> {
        Some(Self::new(TokioIo::new(upgrade.await.ok()?), limit))
    }
}

impl<S: AsyncRead + AsyncWrite + Unpin> Ws<S> {
    fn new(io: S, limit: usize) -> Self {
        Self { io, buffer: Vec::new(), taken: 0, message: None, limit, heard: Instant::now() }
    }

    /// The next message. Dropped before it is ready, it loses nothing: what was read stays in the buffer.
    pub async fn next(&mut self) -> Result<Message, Closed> {
        loop {
            let wanted = match self.frame()? {
                Ok(Some(message)) => {
                    // A large message leaves no large buffer behind.
                    if self.taken == self.buffer.len() && self.buffer.capacity() > 4096 {
                        (self.buffer, self.taken) = (Vec::new(), 0);
                    }
                    return Ok(message);
                }
                Ok(None) => continue,
                Err(wanted) => wanted,
            };
            // Once a read, not once a frame: thousands of tiny ones in a large buffer would each move all that follows.
            self.buffer.drain(..std::mem::take(&mut self.taken));
            self.buffer.reserve(wanted.clamp(1024, 64 * 1024));
            if self.io.read_buf(&mut self.buffer).await.unwrap_or(0) == 0 {
                return Err(Closed(None));
            }
            self.heard = Instant::now();
        }
    }

    /// Takes a whole frame from the buffer: the message it ends, if it does; the inner error is how many bytes are missing.
    fn frame(&mut self) -> Result<Result<Option<Message>, usize>, Closed> {
        let b = &self.buffer[self.taken..];
        if b.len() < 2 {
            return Ok(Err(2));
        }
        let (last, kind, masked, short) = (b[0] & 0x80 != 0, b[0] & 0x0F, b[1] & 0x80 != 0, usize::from(b[1] & 0x7F));
        let mut wrong = Vec::new();
        for (bit, name) in [(0x40, "RSV1 set"), (0x20, "RSV2 set"), (0x10, "RSV3 set")] {
            if b[0] & bit != 0 {
                wrong.push(name.into());
            }
        }
        match kind {
            CLOSE | PING | PONG => {
                if short > 125 {
                    wrong.push("len > 125 for control".into());
                }
                if !last {
                    wrong.push("FIN not set on control".into());
                }
            }
            TEXT | BINARY if self.message.is_some() => wrong.push("data before FIN".into()),
            TEXT | BINARY => {}
            0 if self.message.is_none() => wrong.push("continuation after FIN".into()),
            0 => {}
            _ => wrong.push(format!("bad opcode {kind}")),
        }
        if !masked {
            wrong.push("bad MASK".into());
        }
        let refuse = |why| Err(Closed(Some((1002, why))));
        if !wrong.is_empty() {
            return refuse(wrong.join(", "));
        }
        let head = match short {
            126 => 8,
            127 => 14,
            _ => 6,
        };
        if b.len() < head {
            return Ok(Err(head - b.len()));
        }
        let length = match short {
            126 => u64::from(u16::from_be_bytes([b[2], b[3]])),
            127 => u64::from_be_bytes([b[2], b[3], b[4], b[5], b[6], b[7], b[8], b[9]]),
            _ => short as u64,
        };
        let before = self.message.as_ref().map_or(0, |(_, bytes)| bytes.len());
        // Refused on its header alone: nothing past the limit is ever read.
        if kind < CLOSE && length.saturating_add(before as u64) > self.limit as u64 {
            return Err(Closed(Some((1009, String::new()))));
        }
        let end = head + length as usize;
        if b.len() < end {
            return Ok(Err(end - b.len()));
        }
        let mask = [b[head - 4], b[head - 3], b[head - 2], b[head - 1]];
        let mut payload = b[head..end].to_vec();
        self.taken += end;
        for (i, c) in payload.iter_mut().enumerate() {
            *c ^= mask[i & 3];
        }
        match kind {
            PING => return Ok(Ok(Some(Message::Ping(payload)))),
            PONG => return Ok(Ok(Some(Message::Pong))),
            CLOSE => {
                let code = payload.get(..2).map(|c| u16::from_be_bytes([c[0], c[1]]));
                return match code {
                    Some(code) if !matches!(code, 1000..=1003 | 1007..=1013 | 3000..=4999) => refuse(format!("bad close code {code}")),
                    Some(_) if std::str::from_utf8(&payload[2..]).is_err() => refuse("invalid utf8 payload in close frame".into()),
                    // 1005 stands for a close without a code, answered the same way.
                    code => Err(Closed(Some((code.unwrap_or(1005), String::new())))),
                };
            }
            0 => {
                if let Some((_, bytes)) = &mut self.message {
                    bytes.append(&mut payload);
                }
            }
            _ => self.message = Some((kind, payload)),
        }
        Ok(Ok(if last {
            self.message.take().map(|(kind, bytes)| if kind == TEXT { Message::Text(bytes.into()) } else { Message::Binary(bytes.into()) })
        } else {
            None
        }))
    }

    /// Writes frames; false once the peer is gone or does not read.
    pub async fn write(&mut self, frames: &[u8]) -> bool {
        matches!(tokio::time::timeout(SEND, self.io.write_all(frames)).await, Ok(Ok(())))
    }

    async fn send(&mut self, kind: u8, payload: &[u8]) -> bool {
        let mut frame = Vec::new();
        put(&mut frame, kind, payload);
        self.write(&frame).await
    }

    pub async fn text(&mut self, text: &[u8]) -> bool {
        self.send(TEXT, text).await
    }

    pub async fn ping(&mut self) -> bool {
        self.send(PING, b"").await
    }

    pub async fn pong(&mut self, payload: &[u8]) -> bool {
        self.send(PONG, payload).await
    }

    /// The last frame: why the socket closes. Then the connection ends gently (`Line` in main.rs): cut with messages of the
    /// peer's still unread, it would be reset, and that reason lost.
    pub async fn close(&mut self, code: u16, reason: &str) {
        let payload = if code == 1005 { Vec::new() } else { [&code.to_be_bytes(), reason.as_bytes()].concat() };
        self.send(CLOSE, &payload).await;
        let _ = self.io.shutdown().await;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use tokio::io::{DuplexStream, duplex};

    fn frame(first: u8, payload: &[u8]) -> Vec<u8> {
        let mut out = vec![first];
        match payload.len() {
            n @ 0..=125 => out.push(0x80 | n as u8),
            n => {
                out.push(0x80 | 126);
                out.extend_from_slice(&(n as u16).to_be_bytes());
            }
        }
        out.extend_from_slice(&[1, 2, 3, 4]);
        out.extend(payload.iter().zip([1, 2, 3, 4].iter().cycle()).map(|(c, m)| c ^ m));
        out
    }

    async fn socket(bytes: &[u8], limit: usize) -> (Ws<DuplexStream>, DuplexStream) {
        let (server, mut client) = duplex(1 << 20);
        client.write_all(bytes).await.unwrap();
        (Ws::new(server, limit), client)
    }

    #[tokio::test]
    async fn messages_come_whole() {
        let long = vec![b'x'; 5000];
        let bytes = [frame(0x01, b"one "), frame(0x89, b"hey"), frame(0x00, b"two "), frame(0x80, b"three"), frame(0x82, &long), frame(0x8A, b"")].concat();
        let (mut ws, _client) = socket(&bytes, 5000).await;
        assert_eq!(ws.next().await, Ok(Message::Ping(b"hey".to_vec())));
        assert_eq!(ws.next().await, Ok(Message::Text(b"one two three"[..].into())));
        assert_eq!(ws.next().await, Ok(Message::Binary(long.into())));
        assert_eq!(ws.next().await, Ok(Message::Pong));
        // A frame in pieces: a `next` given up in between loses nothing.
        let (mut ws, mut client) = socket(b"", 100).await;
        for c in frame(0x81, b"bit by bit") {
            assert!(tokio::time::timeout(Duration::from_millis(1), ws.next()).await.is_err());
            client.write_all(&[c]).await.unwrap();
        }
        assert_eq!(ws.next().await, Ok(Message::Text(b"bit by bit"[..].into())));
        drop(client);
        assert_eq!(ws.next().await, Err(Closed(None)));
    }

    /// A message and thousands of empty frames read at once cost what they weigh, not that many times the buffer.
    #[tokio::test]
    async fn tiny_frames_are_taken_from_a_large_buffer() {
        let count = 100_000;
        let bytes = [frame(0x82, &[b'x'; 60_000]), frame(0x01, b"a"), frame(0x00, b"").repeat(count), frame(0x80, b"b")].concat();
        let (mut ws, _client) = socket(&bytes, 60_000).await;
        // As a large frame leaves it: read in one go.
        ws.buffer.reserve(bytes.len());
        assert_eq!(ws.next().await, Ok(Message::Binary(vec![b'x'; 60_000].into())));
        assert_eq!(ws.buffer.len(), bytes.len(), "nothing moved while whole frames are left");
        assert_eq!(ws.next().await, Ok(Message::Text(b"ab".to_vec().into())));
        assert_eq!(ws.buffer.capacity(), 0, "no large buffer left behind");
    }

    #[tokio::test]
    async fn what_breaks_the_rules_closes_the_socket() {
        for (bytes, code) in [
            (vec![0x81, 0x02, b'h', b'i'], 1002), // not masked
            (frame(0xC1, b"hi"), 1002),
            (frame(0x83, b"hi"), 1002),
            (frame(0x80, b"hi"), 1002),
            (frame(0x09, b""), 1002),
            ([frame(0x01, b"a"), frame(0x81, b"b")].concat(), 1002),
            (frame(0x81, &[b'x'; 101]), 1009),
            ([frame(0x01, &[b'x'; 60]), frame(0x80, &[b'x'; 60])].concat(), 1009),
            // Only the header of a frame that claims 2^63 bytes.
            ([&[0x82, 0xFF][..], &(1u64 << 63).to_be_bytes(), &[0; 4]].concat(), 1009),
            (frame(0x88, b""), 1005),
            (frame(0x88, &[&1000u16.to_be_bytes()[..], b"bye"].concat()), 1000),
            (frame(0x88, &1006u16.to_be_bytes()), 1002),
        ] {
            let (mut ws, _client) = socket(&bytes, 100).await;
            let closed = loop {
                if let Err(Closed(Some((closed, _)))) = ws.next().await {
                    break closed;
                }
            };
            assert_eq!(closed, code, "{bytes:?}");
        }
    }

    #[tokio::test]
    async fn a_part_of_a_message_says_the_peer_is_there() {
        let (mut ws, mut client) = socket(b"", 100).await;
        let start = ws.heard;
        tokio::time::sleep(Duration::from_millis(5)).await;
        client.write_all(&frame(0x81, b"a part")[..4]).await.unwrap();
        assert!(tokio::time::timeout(Duration::from_millis(5), ws.next()).await.is_err() && ws.heard > start);
    }

    #[tokio::test]
    async fn frames_are_written_for_every_length() {
        let (mut ws, mut client) = socket(b"", 100).await;
        for (length, head) in [(3, vec![0x81, 3]), (200, vec![0x81, 126, 0, 200]), (70_000, vec![0x81, 127, 0, 0, 0, 0, 0, 1, 0x11, 0x70])] {
            assert!(ws.text(&vec![b'a'; length]).await);
            let mut got = vec![0; head.len() + length];
            client.read_exact(&mut got).await.unwrap();
            assert_eq!((&got[..head.len()], got[head.len()..].iter().all(|&c| c == b'a')), (&head[..], true));
        }
        ws.close(4001, "Session expired").await;
        let mut got = vec![0; 19];
        client.read_exact(&mut got).await.unwrap();
        assert_eq!(got, [&[0x88, 17, 0x0F, 0xA1][..], b"Session expired"].concat());
    }
}
