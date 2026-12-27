//! The network as the app needs it: a request answered whole, and a line that stays open. Made by ureq and tungstenite;
//! run as WebAssembly, the app has its host make them (`host`), which has the sockets and the cryptography.

/// A request; its body is JSON.
pub struct Request<'a> {
    pub method: &'a str,
    pub url: &'a str,
    pub token: Option<&'a str>,
    pub body: Option<&'a [u8]>,
    pub seconds: u64,
}

/// What a server answered: its status, what its body is, its body or why it could not be read whole.
pub struct Response {
    pub status: u16,
    pub kind: String,
    pub body: Result<Vec<u8>, String>,
}

/// What goes up a line.
pub enum Said {
    Text(String),
    Binary(Vec<u8>),
}

/// What is heard on a line.
pub enum Heard {
    Text(String),
    Binary(Vec<u8>),
    /// A sign of life.
    Life,
    /// Nothing, for as long as `hear` waits.
    Nothing,
    Closed,
}

#[cfg(not(target_family = "wasm"))]
pub use here::{Line, answer, download, fetch, head};
#[cfg(target_family = "wasm")]
pub use asked::{Line, fetch, head};

#[cfg(not(target_family = "wasm"))]
mod here {
    use super::*;
    use crate::wire::{In, Out};
    use std::collections::HashMap;
    use std::net::TcpStream;
    use std::sync::{Arc, Mutex, OnceLock};
    use std::time::Duration;
    use tungstenite::stream::MaybeTlsStream;
    use tungstenite::{Message, WebSocket};

    /// One agent for the whole app: a connection kept a minute serves the next request without a handshake (the server
    /// keeps its own two).
    fn agent() -> &'static ureq::Agent {
        static AGENT: OnceLock<ureq::Agent> = OnceLock::new();
        AGENT.get_or_init(|| ureq::Agent::config_builder().http_status_as_error(false).max_idle_age(Duration::from_secs(60)).build().into())
    }

    /// Makes a request; an error when no server answered.
    pub fn fetch(r: &Request) -> Result<Response, String> {
        let (agent, within) = (agent(), Some(Duration::from_secs(r.seconds)));
        let auth = r.token.map(|t| format!("Bearer {t}"));
        macro_rules! with {
            ($r:expr) => {{
                let r = $r.config().timeout_global(within).build();
                if let Some(a) = &auth { r.header("authorization", a) } else { r }
            }};
        }
        let body = r.body.unwrap_or_default();
        let answered = match r.method {
            "GET" => with!(agent.get(r.url)).call(),
            "POST" => with!(agent.post(r.url)).content_type("application/json").send(body),
            "PUT" => with!(agent.put(r.url)).content_type("application/json").send(body),
            "PATCH" => with!(agent.patch(r.url)).content_type("application/json").send(body),
            "DELETE" => with!(agent.delete(r.url)).force_send_body().content_type("application/json").send(body),
            other => return Err(format!("unknown method {other}")),
        };
        let mut response = answered.map_err(|e| e.to_string())?;
        let kind = response.headers().get("content-type").and_then(|t| t.to_str().ok()).unwrap_or_default().to_string();
        let body = response.body_mut().with_config().limit(64 << 20).read_to_vec().map_err(|e| e.to_string());
        Ok(Response { status: response.status().as_u16(), kind, body })
    }

    /// What is at `url`, `told` how much of it is here each time more is, and how much there is in all.
    pub fn download(url: &str, most: u64, told: impl Fn(u64, u64)) -> Result<Vec<u8>, String> {
        let mut response = agent().get(url).config().timeout_connect(Some(Duration::from_secs(15))).timeout_recv_response(Some(Duration::from_secs(15))).build().call().map_err(|e| e.to_string())?;
        if !response.status().is_success() { return Err(format!("status {}", response.status().as_u16())) }
        let all = response.body().content_length().unwrap_or(0);
        let (mut from, mut out, mut piece) = (response.body_mut().with_config().limit(most).reader(), vec![], vec![0; 64 << 10]);
        loop {
            match std::io::Read::read(&mut from, &mut piece).map_err(|e| e.to_string())? {
                0 => return if all == 0 || out.len() as u64 == all { Ok(out) } else { Err("cut short".into()) },
                n => out.extend_from_slice(&piece[..n]),
            }
            told(out.len() as u64, all);
        }
    }

    /// Whether a server has something at `url`.
    pub fn head(url: &str) -> bool { agent().head(url).config().timeout_global(Some(Duration::from_secs(15))).build().call().is_ok_and(|r| r.status().is_success()) }

    /// A line held open with a server (a WebSocket).
    pub struct Line(WebSocket<MaybeTlsStream<TcpStream>>);

    impl Line {
        pub fn open(url: &str) -> Option<Line> { tungstenite::connect(url).ok().map(|(ws, _)| Line(ws)) }

        /// How long `hear` waits.
        pub fn patience(&mut self, d: Duration) {
            let stream = match self.0.get_mut() {
                MaybeTlsStream::Plain(s) => s,
                MaybeTlsStream::Rustls(s) => s.get_mut(),
                _ => return,
            };
            let _ = stream.set_read_timeout(Some(d));
        }

        /// Whether it went.
        pub fn say(&mut self, said: Said) -> bool { self.0.send(match said { Said::Text(t) => Message::text(t), Said::Binary(b) => Message::binary(b) }).is_ok() }

        pub fn hear(&mut self) -> Heard {
            match self.0.read() {
                Ok(Message::Text(t)) => Heard::Text(t.as_str().to_string()),
                Ok(Message::Binary(b)) => Heard::Binary(b.to_vec()),
                Ok(Message::Close(_)) => Heard::Closed,
                Ok(_) => Heard::Life,
                Err(tungstenite::Error::Io(e)) if matches!(e.kind(), std::io::ErrorKind::WouldBlock | std::io::ErrorKind::TimedOut) => Heard::Nothing,
                Err(_) => Heard::Closed,
            }
        }
    }

    /// The lines of the app that is run, by the number each was given.
    static LINES: Mutex<(u32, Option<HashMap<u32, Arc<Mutex<Line>>>>)> = Mutex::new((0, None));

    fn line(n: u32) -> Option<Arc<Mutex<Line>>> { LINES.lock().ok()?.1.as_ref()?.get(&n).cloned() }

    /// The same, for an app that asks for them.
    pub fn answer(name: &str, args: &[u8]) -> Option<Vec<u8>> {
        let (mut r, mut out) = (In(args), Out::new());
        match name {
            "fetch" => {
                let request = Request { method: r.text()?, url: r.text()?, token: r.maybe(In::text)?, body: r.maybe(In::bytes)?, seconds: r.u64()? };
                match fetch(&request) {
                    Ok(a) => {
                        out.yes(true).u32(a.status.into()).text(&a.kind).yes(a.body.is_ok());
                        match &a.body { Ok(b) => out.bytes(b), Err(e) => out.text(e) };
                    }
                    Err(e) => { out.yes(false).text(&e); }
                }
            }
            "head" => { out.yes(head(r.text()?)); }
            "line.open" => {
                let opened = Line::open(r.text()?)?;
                let mut lines = LINES.lock().ok()?;
                lines.0 += 1;
                let n = lines.0;
                lines.1.get_or_insert_default().insert(n, Arc::new(Mutex::new(opened)));
                out.u32(n);
            }
            "line.patience" => {
                let line = line(r.u32()?)?;
                line.lock().ok()?.patience(Duration::from_millis(r.u64()?));
            }
            "line.say" => {
                let line = line(r.u32()?)?;
                let said = if r.yes()? { Said::Text(r.text()?.into()) } else { Said::Binary(r.bytes()?.into()) };
                out.yes(line.lock().ok()?.say(said));
            }
            "line.hear" => {
                let line = line(r.u32()?)?;
                match line.lock().ok()?.hear() {
                    Heard::Text(t) => out.u8(0).text(&t),
                    Heard::Binary(b) => out.u8(1).bytes(&b),
                    Heard::Life => out.u8(2),
                    Heard::Nothing => out.u8(3),
                    Heard::Closed => out.u8(4),
                };
            }
            "line.shut" => { LINES.lock().ok()?.1.as_mut()?.remove(&r.u32()?); }
            _ => return None,
        }
        Some(out.done())
    }
}

#[cfg(target_family = "wasm")]
mod asked {
    use super::*;
    use crate::host::ask;
    use crate::wire::{In, Out};
    use std::time::Duration;

    pub fn fetch(r: &Request) -> Result<Response, String> {
        let args = Out::new().text(r.method).text(r.url).maybe(r.token, |o, t| { o.text(t); }).maybe(r.body, |o, b| { o.bytes(b); }).u64(r.seconds).done();
        let answer = ask("fetch", &args).ok_or("no network")?;
        let mut r = In(&answer);
        let mut read = || {
            if !r.yes()? { return Some(Err(r.text()?.to_string())) }
            let (status, kind) = (r.u32()? as u16, r.text()?.to_string());
            let body = if r.yes()? { Ok(r.bytes()?.to_vec()) } else { Err(r.text()?.to_string()) };
            Some(Ok(Response { status, kind, body }))
        };
        read().unwrap_or_else(|| Err("an answer cut short".into()))
    }

    pub fn head(url: &str) -> bool { ask("head", &Out::new().text(url).done()).is_some_and(|a| a == [1]) }

    pub struct Line(u32);

    impl Line {
        pub fn open(url: &str) -> Option<Line> { In(&ask("line.open", &Out::new().text(url).done())?).u32().map(Line) }

        pub fn patience(&mut self, d: Duration) { ask("line.patience", &Out::new().u32(self.0).u64(d.as_millis() as u64).done()); }

        pub fn say(&mut self, said: Said) -> bool {
            let mut args = Out::new();
            match said { Said::Text(t) => args.u32(self.0).yes(true).text(&t), Said::Binary(b) => args.u32(self.0).yes(false).bytes(&b) };
            ask("line.say", &args.done()).is_some_and(|a| a == [1])
        }

        pub fn hear(&mut self) -> Heard {
            let Some(answer) = ask("line.hear", &Out::new().u32(self.0).done()) else { return Heard::Closed };
            let mut r = In(&answer);
            match r.u8() {
                Some(0) => r.text().map_or(Heard::Life, |t| Heard::Text(t.into())),
                Some(1) => r.bytes().map_or(Heard::Life, |b| Heard::Binary(b.into())),
                Some(2) => Heard::Life,
                Some(3) => Heard::Nothing,
                _ => Heard::Closed,
            }
        }
    }

    impl Drop for Line {
        fn drop(&mut self) { ask("line.shut", &Out::new().u32(self.0).done()); }
    }
}
