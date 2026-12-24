//! The app's socket (api/src/live.rs): one connection carrying the sync's news, the duel, the messages and the matches,
//! each message tagged with its channel, and the API's own requests (`Sender::call`), which spares a poor line a
//! connection for each. A thread holds it, reconnecting after a pause when it drops; the app sends through `Sender` and
//! reads `Event`s.
use serde_json::{Value, json};
use std::collections::HashMap;
use std::io::{Read, Write};
use std::net::TcpStream;
use std::sync::atomic::{AtomicI64, Ordering};
use std::sync::{Arc, Mutex, mpsc};
use std::time::{Duration, Instant, SystemTime};
use tungstenite::stream::MaybeTlsStream;
use tungstenite::{Message, WebSocket};

#[derive(Clone, Debug)]
pub enum Event {
    /// Connected and authenticated (`ready`): the account, if any.
    Ready(Value),
    /// A message of a channel.
    Message(Value),
    Closed,
}

/// Sends messages up the socket; a message sent while it is down is dropped.
#[derive(Clone, Debug)]
pub struct Sender {
    tx: mpsc::Sender<Up>,
    link: Arc<Link>,
}

#[derive(Debug)]
enum Up {
    Text(String),
    /// A call; a long one goes up gzipped.
    Call(String),
}

/// What the socket's thread shares with those who send through it.
#[derive(Debug)]
struct Link {
    server: String,
    token: Option<String>,
    /// The practice cursor this device holds: the server streams what comes after it.
    cursor: AtomicI64,
    calls: Mutex<Calls>,
}

/// The API requests made on the socket, when the server takes them there (`calls` in its `ready`).
#[derive(Debug, Default)]
struct Calls {
    open: bool,
    /// One of them went unanswered: the line is dead whatever the system says of it, the socket opens again.
    lost: bool,
    last: u64,
    waiting: HashMap<u64, mpsc::Sender<Answer>>,
    /// The answers read, by their path, with the server's mark of each: what has not changed does not come again.
    kept: HashMap<String, (String, Vec<u8>)>,
}

/// A call's answer: its status, whether it is packed (pack.rs) rather than JSON, its body.
#[derive(Debug)]
pub struct Answer {
    pub status: u16,
    pub packed: bool,
    pub body: Vec<u8>,
    etag: Option<String>,
}

/// The most answers kept.
const KEPT: usize = 64;

impl Sender {
    pub fn send(&self, channel: &str, mut value: Value) {
        value["channel"] = json!(channel);
        let _ = self.tx.send(Up::Text(value.to_string()));
    }

    /// This device now holds the changes up to `cursor`.
    pub fn holds(&self, cursor: i64) { self.link.cursor.store(cursor, Ordering::Relaxed) }

    /// Makes an API request on the socket: one message each way, where HTTP opens a connection. None when it could not,
    /// to be made over HTTP: the socket is down, another account's, or its server does not take them. Only what may be
    /// made twice goes through here (what reads, and the sync).
    pub fn call(&self, server: &str, token: &Option<String>, method: &str, path: &str, body: &Value, wait: Duration) -> Option<Answer> {
        let link = &self.link;
        if link.server != server || &link.token != token { return None }
        let (tx, rx) = mpsc::channel();
        let id = {
            let mut calls = link.calls.lock().ok()?;
            if !calls.open { return None }
            calls.last += 1;
            let id = calls.last;
            let mut call = json!({ "channel": "api", "id": id, "method": method, "path": path });
            if !body.is_null() { call["body"] = body.clone() }
            if let Some((etag, _)) = calls.kept.get(path) { call["etag"] = json!(etag) }
            calls.waiting.insert(id, tx);
            self.tx.send(Up::Call(call.to_string())).ok()?;
            id
        };
        let answer = rx.recv_timeout(wait);
        let mut calls = link.calls.lock().ok()?;
        calls.waiting.remove(&id);
        let mut answer = match answer {
            Ok(a) => a,
            Err(e) => {
                calls.lost |= e == mpsc::RecvTimeoutError::Timeout;
                return None;
            }
        };
        if answer.status == 304 {
            answer.body = calls.kept.get(path)?.1.clone();
            answer.status = 200;
        } else if let Some(etag) = answer.etag.take() {
            if calls.kept.len() >= KEPT { calls.kept.clear() }
            calls.kept.insert(path.to_string(), (etag, answer.body.clone()));
        }
        // Too many at once, or not one it takes here.
        (!matches!(answer.status, 405 | 503)).then_some(answer)
    }
}

/// An answer as it comes: a line of JSON that says what it is, then its body.
fn answer(message: &[u8]) -> Option<(u64, Answer)> {
    let end = message.iter().position(|b| *b == b'\n')?;
    let head: Value = serde_json::from_slice(&message[..end]).ok()?;
    let mut body = message[end + 1..].to_vec();
    if head["as"] == "gzip" {
        let mut plain = vec![];
        flate2::read::GzDecoder::new(&body[..]).read_to_end(&mut plain).ok()?;
        body = plain;
    }
    let etag = head["etag"].as_str().map(String::from);
    Some((head["id"].as_u64()?, Answer { status: head["status"].as_u64()? as u16, packed: head["as"] == "pack", body, etag }))
}

impl Up {
    fn message(self) -> Message {
        match self {
            Up::Call(text) if text.len() > 300 => {
                let mut z = flate2::write::GzEncoder::new(vec![], flate2::Compression::default());
                match z.write_all(text.as_bytes()).and_then(|_| z.finish()) {
                    Ok(small) => Message::binary(small),
                    Err(_) => Message::text(text),
                }
            }
            Up::Call(text) | Up::Text(text) => Message::text(text),
        }
    }
}

fn timeout(ws: &mut WebSocket<MaybeTlsStream<TcpStream>>, d: Option<Duration>) {
    let stream = match ws.get_mut() {
        MaybeTlsStream::Plain(s) => s,
        MaybeTlsStream::Rustls(s) => s.get_mut(),
        _ => return,
    };
    let _ = stream.set_read_timeout(d);
}

/// A server that takes calls pings every 30 seconds: past this, nothing heard, the line is dead.
const SILENCE: Duration = Duration::from_secs(75);
/// The thread turns every 40 milliseconds: such a gap is a device that slept, whose socket the server let go.
const ASLEEP: Duration = Duration::from_secs(45);

/// Opens the socket of `server` (https://…) in a thread, signed in with `token`, for a device that holds the changes up
/// to `cursor`. Events come down `events` until the receiver is dropped.
pub fn connect(server: &str, token: Option<String>, cursor: i64, events: impl Fn(Event) -> bool + Send + 'static) -> Sender {
    let url = server.trim_end_matches('/').replacen("https://", "wss://", 1).replacen("http://", "ws://", 1) + "/api/live";
    let (tx, rx) = mpsc::channel::<Up>();
    let link = Arc::new(Link { server: server.trim_end_matches('/').to_string(), token, cursor: AtomicI64::new(cursor), calls: Mutex::default() });
    let sender = Sender { tx, link: link.clone() };
    std::thread::spawn(move || {
        let mut pause = Duration::from_secs(1);
        loop {
            match tungstenite::connect(&url) {
                Ok((mut ws, _)) => {
                    let auth = json!({ "channel": "live", "type": "auth", "token": link.token, "after": link.cursor.load(Ordering::Relaxed), "calls": 1 });
                    if ws.send(Message::text(auth.to_string())).is_err() {
                        std::thread::sleep(pause);
                        continue;
                    }
                    timeout(&mut ws, Some(Duration::from_millis(40)));
                    // Messages sent while it was down are stale.
                    while rx.try_recv().is_ok() {}
                    let (mut takes_calls, mut heard, mut turn) = (false, Instant::now(), SystemTime::now());
                    let open = 'open: loop {
                        loop {
                            match rx.try_recv() {
                                Ok(up) => {
                                    if ws.send(up.message()).is_err() { break }
                                }
                                Err(mpsc::TryRecvError::Empty) => break,
                                Err(mpsc::TryRecvError::Disconnected) => break 'open false,
                            }
                        }
                        let read = ws.read();
                        if read.is_ok() { heard = Instant::now() }
                        match read {
                            Ok(Message::Text(t)) => {
                                let Ok(v) = serde_json::from_str::<Value>(t.as_str()) else { continue };
                                let ready = v["channel"] == "live" && v["type"] == "ready";
                                // Not as soon as it opens: a session that ended is closed at once, each time.
                                if ready { pause = Duration::from_secs(1) }
                                if ready && v["calls"] == 1 {
                                    takes_calls = true;
                                    if let Ok(mut c) = link.calls.lock() { (c.open, c.lost) = (true, false) }
                                }
                                if !events(if ready { Event::Ready(v) } else { Event::Message(v) }) { break 'open false }
                            }
                            Ok(Message::Binary(b)) => {
                                if let Some((id, a)) = answer(&b) && let Ok(mut c) = link.calls.lock() && let Some(to) = c.waiting.remove(&id) { let _ = to.send(a); }
                            }
                            Ok(Message::Close(_)) => break true,
                            Ok(_) => {}
                            Err(tungstenite::Error::Io(e)) if matches!(e.kind(), std::io::ErrorKind::WouldBlock | std::io::ErrorKind::TimedOut) => {}
                            Err(_) => break true,
                        }
                        let slept = turn.elapsed().is_ok_and(|t| t > ASLEEP);
                        turn = SystemTime::now();
                        if takes_calls && (slept || heard.elapsed() > SILENCE || link.calls.lock().is_ok_and(|c| c.lost)) { break true }
                    };
                    // Those waiting for an answer make their request over HTTP.
                    if let Ok(mut c) = link.calls.lock() {
                        c.open = false;
                        c.waiting.clear();
                    }
                    if !open || !events(Event::Closed) { return }
                }
                Err(_) => {
                    if !events(Event::Closed) { return }
                }
            }
            std::thread::sleep(pause);
            pause = (pause * 2).min(Duration::from_secs(30));
        }
    });
    sender
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A server that takes calls, for one test: `turn` answers each message of the app's.
    fn serve(turn: impl Fn(&mut WebSocket<TcpStream>, Value) -> bool + Send + 'static) -> String {
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let at = format!("http://{}", listener.local_addr().unwrap());
        std::thread::spawn(move || {
            while let Ok((stream, _)) = listener.accept() {
                let mut ws = tungstenite::accept(stream).unwrap();
                while let Ok(m) = ws.read() {
                    let text = match m {
                        Message::Text(t) => t.as_bytes().to_vec(),
                        Message::Binary(b) => {
                            let mut plain = vec![];
                            flate2::read::GzDecoder::new(&b[..]).read_to_end(&mut plain).unwrap();
                            plain
                        }
                        _ => continue,
                    };
                    if !turn(&mut ws, serde_json::from_slice(&text).unwrap()) { break }
                }
            }
        });
        at
    }

    #[test]
    fn a_request_goes_on_the_socket_and_over_http_when_it_cannot() {
        let server = serve(|ws, m| {
            if m["type"] == "auth" {
                assert_eq!((&m["after"], &m["calls"]), (&json!(7), &json!(1)));
                return ws.send(Message::text(json!({ "channel": "live", "type": "ready", "calls": 1, "cursor": 7 }).to_string())).is_ok();
            }
            let id = m["id"].as_u64().unwrap();
            let reply = |head: Value, body: &[u8]| Message::binary([head.to_string().as_bytes(), b"\n", body].concat());
            match m["path"].as_str().unwrap() {
                "same" if m["etag"] == "abc" => ws.send(reply(json!({ "id": id, "status": 304 }), b"")).is_ok(),
                "same" => ws.send(reply(json!({ "id": id, "status": 200, "etag": "abc" }), b"[1,\n2]")).is_ok(),
                "echo" => ws.send(reply(json!({ "id": id, "status": 200 }), m["body"].to_string().as_bytes())).is_ok(),
                "busy" => ws.send(reply(json!({ "id": id, "status": 503 }), b"")).is_ok(),
                // The line drops before the answer.
                _ => false,
            }
        });
        let (tx, rx) = mpsc::channel();
        let sender = connect(&server, Some("t".into()), 7, move |e| tx.send(e).is_ok());
        let ready = || loop {
            if let Event::Ready(v) = rx.recv_timeout(Duration::from_secs(10)).unwrap() { return v }
        };
        assert_eq!(ready()["cursor"], 7);
        let me = Some("t".to_string());
        let call = |path: &str, body: &Value| sender.call(&server, &me, "GET", path, body, Duration::from_secs(5));
        for _ in 0..2 { assert_eq!(call("same", &Value::Null).map(|a| (a.status, a.body)), Some((200, b"[1,\n2]".to_vec()))) }
        // A long one goes up gzipped.
        let long = json!("R U R' U' ".repeat(100));
        assert_eq!(call("echo", &long).unwrap().body, long.to_string().into_bytes());
        // Refused there, another account's, the line cut: it is for HTTP.
        assert!(call("busy", &Value::Null).is_none());
        assert!(sender.call(&server, &None, "GET", "same", &Value::Null, Duration::from_secs(5)).is_none());
        let start = Instant::now();
        assert!(call("cut", &Value::Null).is_none() && start.elapsed() < Duration::from_secs(4));
        // It opens again by itself.
        ready();
        assert!(call("same", &Value::Null).is_some());
    }

    /// A session that ended is closed as it opens, every time: it is tried again less and less often.
    #[test]
    fn a_socket_closed_at_once_is_not_opened_every_second() {
        let (tx, rx) = mpsc::channel();
        let server = serve(move |ws, _| {
            let _ = tx.send(());
            let _ = ws.close(None);
            false
        });
        let _sender = connect(&server, Some("old".into()), 0, |_| true);
        let until = Instant::now() + Duration::from_secs(5);
        let mut times = 0;
        while rx.recv_timeout(until.saturating_duration_since(Instant::now())).is_ok() { times += 1 }
        assert!((1..=3).contains(&times), "{times} times");
    }
}
