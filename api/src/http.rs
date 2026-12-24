//! Requests and answers: bodies read under a limit, JSON written once, files served as a web server does.

use crate::{
    catalog::Page,
    error::{ApiError, Result},
    pack,
    value::{Value, hex, json},
};
use flate2::{Compression, write::GzEncoder};
use hyper::{
    HeaderMap, StatusCode,
    body::{Body as _, Bytes, Frame, Incoming, SizeHint},
    header::{self, HeaderName, HeaderValue},
    http::request::Parts,
};
use std::{
    collections::{HashMap, VecDeque},
    fs::File,
    future::Future as _,
    io::{self, Write as _},
    net::IpAddr,
    os::unix::fs::{FileExt as _, PermissionsExt as _},
    path::Path,
    pin::Pin,
    sync::{Arc, LazyLock},
    task::{Context, Poll, ready},
    time::{Duration, SystemTime, UNIX_EPOCH},
};
use tokio::{io::AsyncWriteExt as _, task::JoinHandle};

pub type Res = hyper::Response<Body>;

/// A request, over HTTP or made on a socket.
pub struct Req {
    pub head: Parts,
    pub body: Sent,
    /// The client's address, behind the trusted proxies.
    pub ip: IpAddr,
}

pub enum Sent {
    Network(Incoming),
    Held(Bytes),
}

impl Req {
    pub fn method(&self) -> &str {
        self.head.method.as_str()
    }

    /// The path as it came, percent-encoded.
    pub fn path(&self) -> &str {
        self.head.uri.path()
    }

    pub fn query(&self) -> &str {
        self.head.uri.query().unwrap_or("")
    }

    pub fn header(&self, name: impl header::AsHeaderName) -> &str {
        text(&self.head.headers, name)
    }

    /// The body's announced length; none when it comes in chunks.
    pub fn length(&self) -> Option<u64> {
        match &self.body {
            Sent::Network(body) => body.size_hint().exact(),
            Sent::Held(body) => Some(body.len() as u64),
        }
    }

    /// The body, at most `limit` bytes of it; else the refusal to answer.
    pub async fn read(&mut self, limit: usize) -> std::result::Result<Bytes, Res> {
        if self.length().is_some_and(|n| n > limit as u64) {
            return Err(too_long());
        }
        let body = match &mut self.body {
            Sent::Held(body) => return Ok(std::mem::take(body)),
            Sent::Network(body) => body,
        };
        let mut out = Vec::with_capacity(body.size_hint().exact().unwrap_or(0) as usize);
        // A body trickled in would hold its memory (and a large-body slot) for ever.
        let whole = tokio::time::timeout(Duration::from_secs(60), async {
            while let Some(data) = next_data(body).await? {
                if out.len() + data.len() > limit {
                    return Err(too_long());
                }
                out.extend_from_slice(&data);
            }
            Ok(())
        });
        whole.await.unwrap_or_else(|_| Err(unread("i/o timeout")))?;
        Ok(out.into())
    }
}

/// A header's text: visible ASCII only, else nothing.
pub fn text(headers: &HeaderMap, name: impl header::AsHeaderName) -> &str {
    headers.get(name).and_then(|v| v.to_str().ok()).unwrap_or("")
}

/// Whether the request's Accept-Encoding names `encoding`.
pub fn accepts(headers: &HeaderMap, encoding: &str) -> bool {
    let accepted = text(headers, header::ACCEPT_ENCODING);
    accepted.split(',').any(|a| a.split(';').next().unwrap_or("").trim() == encoding)
}

async fn next_data(body: &mut Incoming) -> std::result::Result<Option<Bytes>, Res> {
    loop {
        match std::future::poll_fn(|cx| Pin::new(&mut *body).poll_frame(cx)).await {
            None => return Ok(None),
            Some(Err(error)) => return Err(unread(&error.to_string())),
            Some(Ok(frame)) => {
                if let Ok(data) = frame.into_data() {
                    return Ok(Some(data));
                }
            }
        }
    }
}

fn too_long() -> Res {
    unread_as(StatusCode::PAYLOAD_TOO_LARGE, "length limit exceeded")
}

fn unread(why: &str) -> Res {
    unread_as(StatusCode::BAD_REQUEST, why)
}

fn unread_as(status: StatusCode, why: &str) -> Res {
    plain(status, format!("Failed to buffer the request body: {why}"))
}

/// Streams the request's body, at most `limit` bytes, into a temporary file beside `path` and hashes it on the way: a
/// package of hundreds of megabytes never sits in memory. `check` judges its first bytes, size and SHA-256 before it is
/// renamed over `path`. On any failure, a client gone mid-upload included, the temporary file is removed.
pub async fn store(
    req: &mut Req,
    limit: usize,
    path: &Path,
    check: impl FnOnce(&[u8], u64, &str) -> Result<()>,
) -> std::result::Result<(u64, String), Res> {
    /// How many first bytes `check` sees: enough for any magic number.
    const HEAD: usize = 64;
    struct Temporary(std::path::PathBuf);
    impl Drop for Temporary {
        fn drop(&mut self) {
            let _ = std::fs::remove_file(&self.0); // already renamed when the upload succeeds
        }
    }
    let failed = |error: io::Error| error_answer(&ApiError::internal(error));
    if req.length().is_some_and(|n| n > limit as u64) {
        return Err(too_long());
    }
    let name = path.file_name().unwrap_or_default().to_string_lossy();
    let temporary = Temporary(path.with_file_name(format!("{name}.{}.tmp", crate::accounts::uuid())));
    let mut file = tokio::fs::File::create_new(&temporary.0).await.map_err(failed)?;
    let (mut head, mut size, mut hash) = (Vec::new(), 0, aws_lc_rs::digest::Context::new(&aws_lc_rs::digest::SHA256));
    loop {
        let data = match &mut req.body {
            Sent::Held(body) => Some(std::mem::take(body)).filter(|b| !b.is_empty()),
            // No limit on the whole, which may take minutes on a phone; but a client gone without a word would leave its file.
            Sent::Network(body) => tokio::time::timeout(crate::IDLE, next_data(body)).await.unwrap_or_else(|_| Err(unread("i/o timeout")))?,
        };
        let Some(data) = data else { break };
        size += data.len() as u64;
        if size > limit as u64 {
            return Err(too_long());
        }
        head.extend(data.iter().take(HEAD - head.len()));
        hash.update(&data);
        file.write_all(&data).await.map_err(failed)?;
    }
    file.flush().await.map_err(failed)?;
    file.set_permissions(std::fs::Permissions::from_mode(0o644)).await.map_err(failed)?;
    drop(file);
    let sum = hex(hash.finish().as_ref());
    check(&head, size, &sum).map_err(|error| error_answer(&error))?;
    std::fs::rename(&temporary.0, path).map_err(failed)?;
    Ok((size, sum))
}

/// What a route answers.
pub enum Reply {
    Json(Value),
    /// JSON already written.
    Text(Vec<u8>),
    /// A part of the catalogue, kept written and gzipped.
    Kept(Page),
    /// A packed page (pack.rs).
    Packed(Vec<u8>),
}

impl<T: Into<Value>> From<T> for Reply {
    fn from(value: T) -> Self {
        Reply::Json(value.into())
    }
}

/// An answer under it goes as it is, gzip's own bytes outweighing what they save.
pub const GZIP_MIN: usize = 256;

/// Level 5: within a hundredth of the default's size, for a quarter less time.
pub fn gzip(body: &[u8]) -> Vec<u8> {
    let mut out = GzEncoder::new(Vec::with_capacity(body.len() / 4), Compression::new(5));
    // Writing to memory does not fail.
    let _ = out.write_all(body);
    out.finish().unwrap_or_default()
}

/// A body gzipped; a large one off the network's tasks, which it would hold for tens of milliseconds.
pub async fn pack_up(body: Vec<u8>) -> Vec<u8> {
    if body.len() < 64 * 1024 {
        return gzip(&body);
    }
    tokio::task::spawn_blocking(move || gzip(&body)).await.unwrap_or_default()
}

/// A route's answer, gzipped past `GZIP_MIN` when the client takes gzip (`zip`).
pub async fn answer(zip: bool, result: Result<Reply>) -> Res {
    let body = match result {
        Err(error) => return error_answer(&error),
        Ok(Reply::Packed(body)) => return held(StatusCode::OK, pack::TYPE, body),
        Ok(Reply::Kept(page)) => {
            let zipped = (zip && page.text.len() > GZIP_MIN).then_some(page.zipped);
            return json_in(zipped.is_some(), zipped.unwrap_or(page.text));
        }
        Ok(Reply::Json(value)) => value.to_bytes(),
        Ok(Reply::Text(body)) => body,
    };
    let zip = zip && body.len() > GZIP_MIN;
    json_in(zip, if zip { pack_up(body).await } else { body })
}

/// JSON, `zipped` or not, which depends on what the client accepts.
fn json_in(zipped: bool, body: impl Into<Bytes>) -> Res {
    let mut res = with(held(StatusCode::OK, JSON, body), [(header::VARY, "accept-encoding")]);
    if zipped {
        res.headers_mut().insert(header::CONTENT_ENCODING, HeaderValue::from_static("gzip"));
    }
    res
}

const JSON: &str = "application/json";

pub fn error_answer(error: &ApiError) -> Res {
    let status = StatusCode::from_u16(error.status).unwrap_or(StatusCode::INTERNAL_SERVER_ERROR);
    json_answer(status, json!({"error": error.message.as_ref()}).to_bytes())
}

pub fn json_answer(status: StatusCode, body: Vec<u8>) -> Res {
    held(status, JSON, body)
}

pub fn plain(status: StatusCode, body: impl Into<Bytes>) -> Res {
    held(status, "text/plain; charset=utf-8", body)
}

pub fn held(status: StatusCode, kind: &'static str, body: impl Into<Bytes>) -> Res {
    let mut res = Res::new(Body::Held(body.into()));
    *res.status_mut() = status;
    res.headers_mut().insert(header::CONTENT_TYPE, HeaderValue::from_static(kind));
    res
}

pub fn empty(status: StatusCode) -> Res {
    let mut res = Res::new(Body::Held(Bytes::new()));
    *res.status_mut() = status;
    res
}

pub fn with<const N: usize>(mut res: Res, headers: [(HeaderName, &'static str); N]) -> Res {
    for (name, value) in headers {
        res.headers_mut().insert(name, HeaderValue::from_static(value));
    }
    res
}

pub fn method_not_allowed(allow: &str) -> Res {
    let mut res = empty(StatusCode::METHOD_NOT_ALLOWED);
    set(&mut res, header::ALLOW, allow);
    res
}

/// Sets a header made at run time; one no header may hold is left out.
pub fn set(res: &mut Res, name: HeaderName, value: &str) {
    if let Ok(value) = HeaderValue::from_str(value) {
        res.headers_mut().insert(name, value);
    }
}

/// A redirection, with the link a browser that does not follow it shows.
pub fn redirect(status: StatusCode, to: &str) -> Res {
    let link = format!("<a href=\"{}\">{}</a>.\n\n", escape(to), status.canonical_reason().unwrap_or(""));
    let mut res = held(status, "text/html; charset=utf-8", link);
    let ascii = to.bytes().map(|c| if c.is_ascii() { (c as char).to_string() } else { format!("%{c:02x}") });
    set(&mut res, header::LOCATION, &ascii.collect::<String>());
    res
}

/// Text as HTML shows it.
pub fn escape(text: &str) -> String {
    text.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;").replace('"', "&#34;").replace('\'', "&#39;")
}

/// A query string: `+` is a space, invalid escapes stay as written, the last of repeated keys wins.
pub fn query(raw: &str) -> HashMap<String, String> {
    let decode = |s: &str| String::from_utf8_lossy(&percent_decode(&s.replace('+', " "))).into_owned();
    let pairs = raw.split('&').filter(|pair| !pair.is_empty());
    pairs.map(|pair| pair.split_once('=').unwrap_or((pair, ""))).map(|(k, v)| (decode(k), decode(v))).collect()
}

/// Whether every `%` of a path starts an escape.
pub fn well_escaped(path: &str) -> bool {
    let hex = |c: Option<char>| c.is_some_and(|c| c.is_ascii_hexdigit());
    path.split('%').skip(1).all(|rest| hex(rest.chars().next()) && hex(rest.chars().nth(1)))
}

/// Percent escapes decoded; invalid ones stay as written.
pub fn percent_decode(text: &str) -> Vec<u8> {
    let (bytes, mut out, mut i) = (text.as_bytes(), Vec::with_capacity(text.len()), 0);
    let digit = |i: usize| bytes.get(i).and_then(|&c| (c as char).to_digit(16));
    while i < bytes.len() {
        match (bytes[i], digit(i + 1), digit(i + 2)) {
            (b'%', Some(high), Some(low)) => {
                out.push((high << 4 | low) as u8);
                i += 3;
            }
            (c, ..) => {
                out.push(c);
                i += 1;
            }
        }
    }
    out
}

/// A text in a query string or a form.
pub fn percent_encode(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for &c in text.as_bytes() {
        match c {
            b'a'..=b'z' | b'A'..=b'Z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => out.push(c as char),
            b' ' => out.push('+'),
            _ => out.push_str(&format!("%{c:02X}")),
        }
    }
    out
}

/// What another server answered.
pub struct Fetched {
    pub status: u16,
    pub headers: HeaderMap,
    pub body: Vec<u8>,
}

static OUTSIDE: LazyLock<ureq::Agent> = LazyLock::new(|| ureq::Agent::config_builder().http_status_as_error(false).user_agent("Qbix").build().into());

/// Asks another server, `form` sent as one if there is one; none when it cannot be reached in time. Called off the
/// network's tasks: it waits.
pub fn fetch(url: &str, timeout: Duration, bearer: Option<&str>, form: Option<&[(&str, &str)]>) -> Option<Fetched> {
    let timeout = Some(timeout);
    let answer = match form {
        Some(form) => OUTSIDE.post(url).config().timeout_global(timeout).build().send_form(form.iter().copied()),
        None => {
            let mut request = OUTSIDE.get(url).config().timeout_global(timeout).build();
            if let Some(token) = bearer {
                request = request.header(header::AUTHORIZATION, format!("Bearer {token}"));
            }
            request.call()
        }
    };
    let (head, mut body) = answer.ok()?.into_parts();
    let body = body.with_config().limit(32 << 20).read_to_vec().ok()?;
    Some(Fetched { status: head.status.as_u16(), headers: head.headers, body })
}

/// An answer's body: bytes in memory, or parts of a file read as they go out.
pub enum Body {
    Held(Bytes),
    File { file: Arc<File>, parts: VecDeque<Part>, left: u64, reading: Option<JoinHandle<io::Result<Bytes>>> },
}

pub enum Part {
    Text(Bytes),
    /// Where it starts in the file, and its length.
    Range(u64, u64),
}

impl Part {
    fn len(&self) -> u64 {
        match self {
            Part::Text(text) => text.len() as u64,
            Part::Range(_, length) => *length,
        }
    }
}

/// How much of a file is read at once.
const CHUNK: u64 = 64 * 1024;

impl hyper::body::Body for Body {
    type Data = Bytes;
    type Error = io::Error;

    fn poll_frame(self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<Option<io::Result<Frame<Bytes>>>> {
        let (file, parts, left, reading) = match self.get_mut() {
            Body::Held(bytes) if bytes.is_empty() => return Poll::Ready(None),
            Body::Held(bytes) => return Poll::Ready(Some(Ok(Frame::data(std::mem::take(bytes))))),
            Body::File { file, parts, left, reading } => (file, parts, left, reading),
        };
        if reading.is_none() {
            match parts.pop_front() {
                None => return Poll::Ready(None),
                Some(Part::Text(text)) => {
                    *left -= text.len() as u64;
                    return Poll::Ready(Some(Ok(Frame::data(text))));
                }
                Some(Part::Range(from, length)) => {
                    let size = length.min(CHUNK);
                    if length > size {
                        parts.push_front(Part::Range(from + size, length - size));
                    }
                    let file = file.clone();
                    *reading = Some(tokio::task::spawn_blocking(move || {
                        let mut chunk = vec![0; size as usize];
                        file.read_exact_at(&mut chunk, from)?;
                        Ok(chunk.into())
                    }));
                }
            }
        }
        let Some(task) = reading else { return Poll::Ready(None) };
        let chunk = ready!(Pin::new(task).poll(cx)).unwrap_or_else(|error| Err(io::Error::other(error)))?;
        *reading = None;
        *left -= chunk.len() as u64;
        Poll::Ready(Some(Ok(Frame::data(chunk))))
    }

    fn is_end_stream(&self) -> bool {
        self.size_hint().exact() == Some(0)
    }

    fn size_hint(&self) -> SizeHint {
        SizeHint::with_exact(match self {
            Body::Held(bytes) => bytes.len() as u64,
            Body::File { left, .. } => *left,
        })
    }
}

impl Body {
    /// What is in memory; nothing of a file.
    pub fn held(self) -> Bytes {
        match self {
            Body::Held(bytes) => bytes,
            Body::File { .. } => Bytes::new(),
        }
    }
}

/// A whole file, sent as it is read: a package of hundreds of megabytes never sits in memory.
pub async fn file(path: &Path, kind: &'static str) -> io::Result<Res> {
    let file = tokio::fs::File::open(path).await?;
    let left = file.metadata().await?.len();
    let file = Arc::new(file.into_std().await);
    let mut res = held(StatusCode::OK, kind, "");
    *res.body_mut() = Body::File { file, parts: [Part::Range(0, left)].into(), left, reading: None };
    Ok(res)
}

pub enum Content {
    Held(Bytes),
    File(File),
}

/// Answers a request for `content` as a web server does: not again to a client that holds it, in part to one that asks
/// for a range. `headers` are the whole answer's, its ETag included; `modified` its date. Called off the network's tasks:
/// it reads the start of the file.
pub fn serve(request: &HeaderMap, headers: HeaderMap, modified: SystemTime, content: Content) -> io::Result<Res> {
    let size = match &content {
        Content::Held(bytes) => bytes.len() as u64,
        Content::File(file) => file.metadata()?.len(),
    };
    let mut res = empty(StatusCode::OK);
    *res.headers_mut() = headers;
    let seconds = modified.duration_since(UNIX_EPOCH).unwrap_or_default().as_secs();
    if seconds > 0 {
        set(&mut res, header::LAST_MODIFIED, &httpdate::fmt_http_date(modified));
    }
    let etag = text(res.headers(), header::ETAG).to_owned();
    let since = |name| {
        let date = httpdate::parse_http_date(text(request, name)).ok().filter(|_| seconds > 0)?;
        Some(date.duration_since(UNIX_EPOCH).unwrap_or_default().as_secs())
    };
    // The conditions of RFC 9110, section 13.2.2, in its order.
    let wanted = match text(request, header::IF_MATCH) {
        "" => since(header::IF_UNMODIFIED_SINCE).is_none_or(|date| seconds <= date),
        tags => matches_etag(tags, &etag, true),
    };
    if !wanted {
        *res.status_mut() = StatusCode::PRECONDITION_FAILED;
        return Ok(res);
    }
    let held_already = match text(request, header::IF_NONE_MATCH) {
        "" => since(header::IF_MODIFIED_SINCE).is_some_and(|date| seconds <= date),
        tags => matches_etag(tags, &etag, false),
    };
    if held_already {
        *res.status_mut() = StatusCode::NOT_MODIFIED;
        res.headers_mut().remove(header::CONTENT_TYPE);
        res.headers_mut().remove(header::CONTENT_ENCODING);
        if !etag.is_empty() {
            res.headers_mut().remove(header::LAST_MODIFIED);
        }
        return Ok(res);
    }
    let same = match text(request, header::IF_RANGE) {
        "" => true,
        tag if tag.starts_with(['"', 'W']) => matches_etag(tag, &etag, true),
        _ => since(header::IF_RANGE) == Some(seconds),
    };
    let asked = if same { text(request, header::RANGE) } else { "" };
    let mut ranges = match ranges(asked, size) {
        Ok(ranges) => ranges,
        Err(true) if size == 0 => Vec::new(),
        Err(outside) => {
            let (why, whole) = if outside { ("invalid range: failed to overlap\n", format!("bytes */{size}")) } else { ("invalid range\n", String::new()) };
            let mut refused = plain(StatusCode::RANGE_NOT_SATISFIABLE, why);
            if outside {
                set(&mut refused, header::CONTENT_RANGE, &whole);
            }
            if let Some(vary) = res.headers_mut().remove(header::VARY) {
                refused.headers_mut().insert(header::VARY, vary);
            }
            return Ok(refused);
        }
    };
    // Ranges that overlap to more than the whole: the whole.
    if ranges.iter().map(|r| r.1).sum::<u64>() > size {
        ranges.clear();
    }
    res.headers_mut().insert(header::ACCEPT_RANGES, HeaderValue::from_static("bytes"));
    let place = |(from, length): (u64, u64)| format!("bytes {from}-{}/{size}", (from + length).wrapping_sub(1) as i64);
    let parts = match ranges[..] {
        [] => vec![Part::Range(0, size)],
        [range] => {
            *res.status_mut() = StatusCode::PARTIAL_CONTENT;
            set(&mut res, header::CONTENT_RANGE, &place(range));
            vec![Part::Range(range.0, range.1)]
        }
        _ => {
            *res.status_mut() = StatusCode::PARTIAL_CONTENT;
            let boundary = &crate::accounts::random_token()[..60];
            let kind = text(res.headers(), header::CONTENT_TYPE).to_owned();
            let mut parts = Vec::new();
            for (i, &range) in ranges.iter().enumerate() {
                let start = if i > 0 { "\r\n" } else { "" };
                let head = format!("{start}--{boundary}\r\nContent-Range: {}\r\nContent-Type: {kind}\r\n\r\n", place(range));
                parts.extend([Part::Text(head.into()), Part::Range(range.0, range.1)]);
            }
            parts.push(Part::Text(format!("\r\n--{boundary}--\r\n").into()));
            set(&mut res, header::CONTENT_TYPE, &format!("multipart/byteranges; boundary={boundary}"));
            parts
        }
    };
    let left = parts.iter().map(Part::len).sum();
    *res.body_mut() = match content {
        // What fits one read is read now, and what is in memory is cut there.
        Content::File(file) if left > CHUNK => Body::File { file: Arc::new(file), parts: parts.into(), left, reading: None },
        content => {
            let mut out = Vec::with_capacity(left as usize);
            for part in parts {
                match (part, &content) {
                    (Part::Text(text), _) => out.extend_from_slice(&text),
                    (Part::Range(from, length), Content::Held(bytes)) => out.extend_from_slice(&bytes[from as usize..(from + length) as usize]),
                    (Part::Range(from, length), Content::File(file)) => {
                        let start = out.len();
                        out.resize(start + length as usize, 0);
                        file.read_exact_at(&mut out[start..], from)?;
                    }
                }
            }
            Body::Held(out.into())
        }
    };
    Ok(res)
}

/// Whether a list of entity tags (or `*`) names `etag`; a weak tag never does when `strong`.
fn matches_etag(list: &str, etag: &str, strong: bool) -> bool {
    let bare = |tag: &str| tag.trim_start_matches("W/").to_owned();
    list.split(',').map(str::trim).any(|tag| match tag {
        "*" => true,
        _ if strong => tag == etag && !tag.starts_with("W/") && !etag.is_empty(),
        _ => !etag.is_empty() && bare(tag) == bare(etag),
    })
}

/// The ranges a `Range` header asks for, each its start and length; the error says whether they were well formed but all
/// past the end.
fn ranges(header: &str, size: u64) -> std::result::Result<Vec<(u64, u64)>, bool> {
    if header.is_empty() {
        return Ok(Vec::new());
    }
    let (mut out, mut outside) = (Vec::new(), false);
    for range in header.strip_prefix("bytes=").ok_or(false)?.split(',').map(str::trim).filter(|r| !r.is_empty()) {
        let (start, end) = range.split_once('-').ok_or(false)?;
        let number = |text: &str| text.trim().parse::<u64>().map_err(|_| false);
        if start.trim().is_empty() {
            let length = number(end)?.min(size);
            out.push((size - length, length));
            continue;
        }
        let start = number(start)?;
        if start >= size {
            outside = true;
            continue;
        }
        let end = if end.trim().is_empty() { size - 1 } else { number(end)?.min(size - 1) };
        if end < start {
            return Err(false);
        }
        out.push((start, end - start + 1));
    }
    if outside && out.is_empty() { Err(true) } else { Ok(out) }
}

/// The type of a file's extension; a site's files and what a browser downloads.
pub fn file_type(path: &Path) -> &'static str {
    let extension = path.extension().unwrap_or_default().to_string_lossy().to_lowercase();
    match extension.as_str() {
        "apk" => "application/vnd.android.package-archive",
        "apng" => "image/apng",
        "avif" => "image/avif",
        "bmp" => "image/bmp",
        "css" => "text/css; charset=utf-8",
        "csv" => "text/csv; charset=utf-8",
        "flac" => "audio/flac",
        "gif" => "image/gif",
        "gz" => "application/gzip",
        "htm" | "html" | "shtml" | "ehtml" => "text/html; charset=utf-8",
        "ico" => "image/vnd.microsoft.icon",
        "ics" => "text/calendar; charset=utf-8",
        "jpg" | "jpeg" | "jfif" | "pjp" | "pjpeg" => "image/jpeg",
        "js" | "mjs" => "text/javascript; charset=utf-8",
        "json" => "application/json",
        "m4a" => "audio/mp4",
        "mp3" => "audio/mpeg",
        "mp4" => "video/mp4",
        "oga" | "ogg" | "opus" => "audio/ogg",
        "ogv" => "video/ogg",
        "pdf" => "application/pdf",
        "png" => "image/png",
        "rtf" => "application/rtf",
        "svg" => "image/svg+xml",
        "tif" | "tiff" => "image/tiff",
        "txt" | "text" => "text/plain; charset=utf-8",
        "vtt" => "text/vtt; charset=utf-8",
        "wasm" => "application/wasm",
        "wav" => "audio/wav",
        "weba" => "audio/webm",
        "webm" => "video/webm",
        "webp" => "image/webp",
        "xht" | "xhtml" => "application/xhtml+xml",
        "xml" | "xsl" | "xbl" => "text/xml; charset=utf-8",
        "zip" => "application/zip",
        _ => "application/octet-stream",
    }
}

#[cfg(test)]
pub mod tests {
    use super::*;
    use std::{
        io::{BufRead as _, BufReader, Read as _},
        net::{TcpListener, TcpStream},
        sync::{
            Mutex,
            atomic::{AtomicBool, Ordering},
        },
    };

    /// A request as the network would bring it.
    pub fn request(method: &str, uri: &str, headers: &[(&str, &str)], body: &str) -> Req {
        let mut request = hyper::Request::builder().method(method).uri(uri);
        for (name, value) in headers {
            request = request.header(*name, *value);
        }
        let (head, ()) = request.body(()).unwrap().into_parts();
        Req { head, body: Sent::Held(body.to_owned().into()), ip: [127, 0, 0, 1].into() }
    }

    /// Another site, answered by a function of the path and of what came with the request: its query, its form and its
    /// `authorization`; none is a 404.
    pub struct Fake {
        pub origin: String,
        asked: Arc<Mutex<Vec<String>>>,
        gone: Arc<AtomicBool>,
        thread: Option<std::thread::JoinHandle<()>>,
    }

    impl Fake {
        /// The addresses asked so far, in order.
        pub fn asked(&self) -> Vec<String> {
            self.asked.lock().unwrap().clone()
        }

        pub fn stop(&mut self) {
            self.gone.store(true, Ordering::Relaxed);
            let _ = TcpStream::connect(self.origin.trim_start_matches("http://"));
            if let Some(thread) = self.thread.take() {
                thread.join().unwrap();
            }
        }
    }

    pub fn fake(answer: impl Fn(&str, &HashMap<String, String>) -> Option<String> + Send + 'static) -> Fake {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let origin = format!("http://{}", listener.local_addr().unwrap());
        let (asked, gone) = (Arc::new(Mutex::new(Vec::new())), Arc::new(AtomicBool::new(false)));
        let (log, over) = (asked.clone(), gone.clone());
        let thread = std::thread::spawn(move || {
            for stream in listener.incoming() {
                if over.load(Ordering::Relaxed) {
                    return;
                }
                let mut reader = BufReader::new(stream.unwrap());
                let (mut first, mut length, mut token) = (String::new(), 0, String::new());
                reader.read_line(&mut first).unwrap();
                loop {
                    let mut line = String::new();
                    reader.read_line(&mut line).unwrap();
                    let Some((name, value)) = line.trim().split_once(": ") else { break };
                    match name.to_lowercase().as_str() {
                        "content-length" => length = value.parse().unwrap(),
                        "authorization" => token = value.into(),
                        _ => {}
                    }
                }
                let mut form = vec![0; length];
                reader.read_exact(&mut form).unwrap();
                let address = first.split(' ').nth(1).unwrap();
                log.lock().unwrap().push(address.to_owned());
                let (path, asked) = address.split_once('?').unwrap_or((address, ""));
                let mut with = query(&format!("{asked}&{}", String::from_utf8(form).unwrap()));
                with.insert("authorization".into(), token);
                let (status, body) = answer(path, &with).map_or(("404 Not Found", String::new()), |body| ("200 OK", body));
                write!(reader.get_mut(), "HTTP/1.1 {status}\r\nTotal: 51\r\nConnection: close\r\nContent-Length: {}\r\n\r\n{body}", body.len()).unwrap();
            }
        });
        Fake { origin, asked, gone, thread: Some(thread) }
    }

    pub fn bytes(res: &mut Res) -> Bytes {
        match res.body_mut() {
            Body::Held(bytes) => std::mem::take(bytes),
            Body::File { .. } => panic!("a file"),
        }
    }

    fn file(headers: &[(&str, &str)]) -> (u16, String, Res) {
        let request = request("GET", "/", headers, "");
        let mut own = HeaderMap::new();
        own.insert(header::ETAG, HeaderValue::from_static("\"v1\""));
        own.insert(header::CONTENT_TYPE, HeaderValue::from_static("text/plain"));
        let modified = UNIX_EPOCH + Duration::from_millis(1_790_000_000_400);
        let mut res = serve(&request.head.headers, own, modified, Content::Held("0123456789".into())).unwrap();
        (res.status().as_u16(), String::from_utf8(bytes(&mut res).to_vec()).unwrap(), res)
    }

    #[test]
    fn ranges_and_conditions() {
        let date = "Mon, 21 Sep 2026 14:13:20 GMT";
        for (headers, status, body) in [
            (&[][..], 200, "0123456789"),
            (&[("range", "bytes=2-4")], 206, "234"),
            (&[("range", "bytes=7-")], 206, "789"),
            (&[("range", "bytes=-3")], 206, "789"),
            (&[("range", "bytes=8-99")], 206, "89"),
            (&[("range", "bytes=0-9,0-9")], 200, "0123456789"),
            (&[("range", "bytes=20-")], 416, "invalid range: failed to overlap\n"),
            (&[("range", "bytes=4-2")], 416, "invalid range\n"),
            (&[("range", "lines=1-2")], 416, "invalid range\n"),
            (&[("range", "bytes=1-1"), ("if-range", "\"v0\"")], 200, "0123456789"),
            (&[("range", "bytes=1-1"), ("if-range", "\"v1\"")], 206, "1"),
            (&[("range", "bytes=1-1"), ("if-range", date)], 206, "1"),
            (&[("if-none-match", "\"v0\", W/\"v1\"")], 304, ""),
            (&[("if-none-match", "\"v0\""), ("if-modified-since", date)], 200, "0123456789"),
            (&[("if-modified-since", date)], 304, ""),
            (&[("if-modified-since", "Mon, 21 Sep 2026 14:13:19 GMT")], 200, "0123456789"),
            (&[("if-match", "\"v0\"")], 412, ""),
            (&[("if-match", "")], 200, "0123456789"),
            (&[("if-none-match", ""), ("if-modified-since", date)], 304, ""),
            (&[("if-unmodified-since", "Mon, 21 Sep 2026 14:13:19 GMT")], 412, ""),
        ] {
            let (got, text, _) = file(headers);
            assert_eq!((got, text.as_str()), (status, body), "{headers:?}");
        }
        assert_eq!(file(&[("range", "bytes=2-4")]).2.headers()["content-range"], "bytes 2-4/10");
        assert_eq!(file(&[("range", "bytes=20-")]).2.headers()["content-range"], "bytes */10");
        let (status, body, res) = file(&[("range", "bytes=0-1,-1")]);
        let boundary = res.headers()["content-type"].to_str().unwrap().split_once("boundary=").unwrap().1;
        let part = |place, text| format!("--{boundary}\r\nContent-Range: bytes {place}/10\r\nContent-Type: text/plain\r\n\r\n{text}\r\n");
        assert_eq!((status, body), (206, format!("{}{}--{boundary}--\r\n", part("0-1", "01"), part("9-9", "9"))));
    }

    /// API answers past 256 bytes go gzipped to a client that takes gzip; the others go as they are.
    #[tokio::test]
    async fn answers_are_gzipped() {
        let big = json!({"text": "x".repeat(2000)});
        let headers = |accept| request("GET", "/api/stats", &[("accept-encoding", accept)], "").head.headers;
        for (accept, value, zipped) in [("br, gzip;q=0.5", big.clone(), true), ("", big, false), ("gzip", json!({"ok": true}), false)] {
            let mut res = answer(accepts(&headers(accept), "gzip"), Ok(value.clone().into())).await;
            assert_eq!(text(res.headers(), header::CONTENT_ENCODING) == "gzip", zipped, "{accept}");
            let mut body = bytes(&mut res).to_vec();
            if zipped {
                let mut text = Vec::new();
                io::Read::read_to_end(&mut flate2::read::GzDecoder::new(&body[..]), &mut text).unwrap();
                body = text;
            }
            assert_eq!(body, value.to_bytes());
        }
    }

    #[test]
    fn queries_are_read_as_forms() {
        let q = query("a=1&a=2&b=x+y%20z&c&=v&bad=%zz%4&e=%C3%A9%ff");
        for (key, value) in [("a", "2"), ("b", "x y z"), ("c", ""), ("", "v"), ("bad", "%zz%4"), ("e", "é\u{fffd}")] {
            assert_eq!(q[key], value, "{key}");
        }
        assert_eq!(percent_encode("https://a.b/c d?é"), "https%3A%2F%2Fa.b%2Fc+d%3F%C3%A9");
    }
}
