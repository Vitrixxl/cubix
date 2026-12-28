//! Qbix's server: the API and its socket, the administration, and the site beside them. One SQLite file holds everything.

mod accounts;
mod activity;
mod admin;
mod admin_data;
mod api;
mod backup;
mod catalog;
mod coaching;
mod connect;
mod daily;
mod db;
mod duel;
mod error;
mod google;
mod http;
mod journey;
mod live;
mod pack;
mod practice;
mod release;
#[cfg(feature = "seed")]
mod seed;
mod social;
mod stats;
mod survey;
mod sync;
mod tournament;
mod traffic;
mod value;
mod wca;
mod wca_auth;
mod web;
mod ws;

use accounts::by_username;
use activity::Log;
use admin::Admin;
use catalog::Catalog;
use db::{Db, exec};
use error::{ApiError, fail};
use http::{Req, Res, Sent, empty, error_answer, method_not_allowed, percent_decode, plain, set, well_escaped, with};
use hyper::{
    HeaderMap, Method, Request, StatusCode,
    body::Incoming,
    header::{self, HeaderValue},
    server::conn::http1,
    service::service_fn,
};
use hyper_util::rt::{TokioIo, TokioTimer};
use rusqlite::Connection;
use std::{
    convert::Infallible,
    env, fs,
    io::{self, IoSlice},
    net::IpAddr,
    path::{Path, PathBuf},
    pin::Pin,
    process::ExitCode,
    task::{Context, Poll, ready},
    time::Duration,
};
use tokio::{
    io::{AsyncRead, AsyncWrite, ReadBuf},
    net::{TcpListener, TcpSocket, TcpStream, lookup_host},
    signal::unix::{SignalKind, signal},
    sync::watch,
    time::{Sleep, sleep, timeout},
};

const VERSION: &str = env!("CARGO_PKG_VERSION");

/// What the whole server shares, for as long as it runs.
pub struct AppState {
    db: Db,
    catalog: Catalog,
    hub: live::Hub,
    duel: duel::Arena,
    coaching: coaching::Rooms,
    matches: tournament::Live,
    admin: Admin,
    traffic: traffic::Traffic,
    attempts: api::Attempts,
    allowances: api::Allowances,
    sign_ins: connect::SignIns,
    wca: wca::Wca,
    wca_auth: wca_auth::WcaAuth,
    /// None when the site was not built.
    web: Option<web::Site>,
    /// The administration overview's counts, kept a few seconds.
    totals: admin_data::Totals,
}

impl AppState {
    fn new(db: Db, log: Log, admin: Admin) -> Self {
        Self {
            web: web::Site::open(web::directory(), db.clone()),
            db,
            catalog: Catalog::load(),
            hub: Default::default(),
            duel: duel::Arena::new(log.clone()),
            coaching: Default::default(),
            matches: Default::default(),
            admin,
            traffic: traffic::Traffic::new(log),
            attempts: Default::default(),
            allowances: Default::default(),
            sign_ins: Default::default(),
            wca: Default::default(),
            wca_auth: wca_auth::WcaAuth::new(),
            totals: Default::default(),
        }
    }
}

#[cfg(test)]
impl AppState {
    /// A server without a database of its own, for what works on the connection it is given.
    pub fn test() -> &'static Self {
        let db = Db::open(Path::new(":memory:")).unwrap();
        Box::leak(Box::new(Self::new(db, Log::closed(), Admin::with("").unwrap())))
    }

    /// A server over a database of this folder, changed by `with` before it is shared.
    pub fn test_with(dir: &db::tests::TempDir, with: impl FnOnce(&mut Self)) -> &'static Self {
        let db = Db::open(&dir.file("cubix.db")).unwrap();
        let mut state = Self::new(db.clone(), Log::new(db), Admin::with("").unwrap());
        with(&mut state);
        Box::leak(Box::new(state))
    }
}

fn setting(name: &str, fallback: &str) -> String {
    env::var(name).unwrap_or_else(|_| fallback.into())
}

fn database() -> PathBuf {
    if let Some(path) = env::var_os("CUBIX_DB") {
        return path.into();
    }
    let data = env::var_os("XDG_DATA_HOME").map(PathBuf::from);
    data.unwrap_or_else(|| Path::new(&setting("HOME", ".")).join(".local/share")).join("cubix/cubix.db")
}

/// The variable a line of a `.env` sets, if it does.
/// ponytail: no `${VAR}` in it, add them if a .env ever needs one.
fn variable(line: &str) -> Option<(&str, String)> {
    let line = line.trim();
    if line.starts_with('#') {
        return None;
    }
    let (name, value) = line.strip_prefix("export ").unwrap_or(line).split_once('=')?;
    let value = value.trim();
    let quoted = |quote: char| value.strip_prefix(quote)?.strip_suffix(quote);
    let value = match (quoted('"'), quoted('\'')) {
        // No variable holds a NUL: it keeps the escaped backslashes apart meanwhile.
        (Some(text), _) => text.replace(r"\\", "\0").replace(r"\n", "\n").replace(r#"\""#, "\"").replace('\0', r"\"),
        (_, Some(text)) => text.into(),
        _ => value.split(" #").next().unwrap_or("").trim_end().into(),
    };
    Some((name.trim(), value))
}

/// Reads the `.env` of the working directory, or of its first parent that has one; what is already set stays.
fn load_env() {
    let Ok(dir) = env::current_dir() else { return };
    let Some(text) = dir.ancestors().find_map(|dir| fs::read(dir.join(".env")).ok()) else { return };
    for (name, value) in String::from_utf8_lossy(&text).lines().filter_map(variable) {
        if !name.is_empty() && env::var_os(name).is_none() {
            // SAFETY: called first in `main`, before there is another thread to read the environment.
            unsafe { env::set_var(name, value) };
        }
    }
}

fn main() -> ExitCode {
    // Docker gives the .env through Compose; run directly, the server reads it itself.
    load_env();
    match run(&env::args().collect::<Vec<_>>()) {
        Ok(()) => ExitCode::SUCCESS,
        Err(message) => {
            eprintln!("Error: {message:?}");
            ExitCode::FAILURE
        }
    }
}

fn run(args: &[String]) -> Result<(), String> {
    if args.iter().any(|arg| arg == "--version") {
        println!("cubix-api {VERSION} (build {})", release::build_number().map_or("unknown".into(), |build| build.to_string()));
        return Ok(());
    }
    let (mut host, mut port) = (setting("CUBIX_HOST", "127.0.0.1"), setting("PORT", "47129"));
    for (i, arg) in args.iter().enumerate() {
        let value = args.get(i + 1);
        match arg.as_str() {
            "--host" => host = value.filter(|value| !value.starts_with("--")).map_or("0.0.0.0", String::as_str).into(),
            "--port" => port = value.ok_or("--port requires a value")?.clone(),
            _ => {}
        }
    }
    let path = database();
    if command(args, &path)? {
        return Ok(());
    }
    let runtime = tokio::runtime::Builder::new_multi_thread().enable_all().build().map_err(|error| error.to_string())?;
    let served = runtime.block_on(serve(&host, &port, path));
    // What still runs in the background goes with the process.
    runtime.shutdown_background();
    served
}

/// Does what the arguments ask for instead of serving: false when they ask for nothing. Each shares the database with a
/// server that may be running.
fn command(args: &[String], path: &Path) -> Result<bool, String> {
    let has = |flag: &str| args.iter().any(|arg| arg == flag);
    let first = args.get(1).map_or("", String::as_str);
    let import = args.iter().position(|arg| arg == "--import-history");
    // The only way to the administration's token, run inside the container.
    let token = first == "admin-token" || has("--admin-token");
    // `cubix-api seed`, in development images only (compose.dev.yaml).
    let seed = cfg!(feature = "seed") && first == "seed";
    if !has("--init-db") && !token && first != "backup" && !seed && import.is_none() {
        return Ok(false);
    }
    let said = |error: ApiError| error.message.into_owned();
    let db = db::open(path).map_err(|error| format!("Database: {}", error.message))?;
    if has("--init-db") {
        return Ok(true);
    }
    if token && has("--revoke") {
        println!("{}", if admin::disable(&db).map_err(said)? {
            "Administration disabled: the admin token and every admin session are revoked."
        } else {
            "Administration was already disabled."
        });
    } else if token {
        let token = admin::rotate(&db).map_err(said)?;
        println!("{token}\nPaste this token on /admin; it is shown only once. Running admin-token again replaces it and signs every admin session out.");
    } else if first == "backup" {
        backup::command(path, args.get(2).map(String::as_str)).map_err(|error| format!("Backup: {error}"))?;
    } else if seed {
        #[cfg(feature = "seed")]
        seed::command(&db).map_err(said)?;
    } else if let Some(i) = import {
        import_history(&db, args.get(i + 1).ok_or("--import-history requires a username")?).map_err(said)?;
    }
    Ok(true)
}

/// Gives the times and sessions kept from before there were accounts to one.
fn import_history(db: &Connection, username: &str) -> error::Result<()> {
    let name = username.trim().to_lowercase();
    let Some(user) = by_username(db, &name)? else { return fail(404, "Account does not exist. Create it in Qbix first.") };
    let tx = db.unchecked_transaction()?;
    let sessions = exec(db, "UPDATE sessions SET user_id=? WHERE user_id IS NULL", [&user["id"]])?;
    let solves = exec(db, "UPDATE solves SET user_id=? WHERE user_id IS NULL", [&user["id"]])?;
    tx.commit()?;
    println!("Imported {solves} legacy times and {sessions} sessions into @{name}.");
    Ok(())
}

/// Lets this process open as many files as the system allows it: each connection takes one, and the usual limit of a
/// session is 1,024.
fn raise_open_files() {
    // SAFETY: both calls only read and write this structure, plain numbers.
    unsafe {
        let mut limit: libc::rlimit = std::mem::zeroed();
        if libc::getrlimit(libc::RLIMIT_NOFILE, &mut limit) == 0 {
            limit.rlim_cur = limit.rlim_max;
            libc::setrlimit(libc::RLIMIT_NOFILE, &limit);
        }
    }
}

async fn serve(host: &str, port: &str, path: PathBuf) -> Result<(), String> {
    raise_open_files();
    let db = Db::open(&path).map_err(|error| format!("Database: {}", error.message))?;
    let log = Log::new(db.clone());
    let state: &'static AppState = Box::leak(Box::new(AppState::new(db, log, Admin::new()?)));
    tokio::spawn(duel::run(&state.duel));
    tokio::spawn(tournament::run(state));
    tokio::spawn(backup::run(path.clone()));
    match &state.web {
        Some(site) => println!("Cubix web: {}", site.dir().display()),
        None => println!("Cubix web: not built, serving the API only"),
    }
    // More listeners let local load generators use separate pools of TCP ports; they share everything else.
    let extra = setting("CUBIX_EXTRA_PORTS", "");
    let (closing, open) = watch::channel(());
    for port in [port].into_iter().chain(extra.split(',').filter(|port| !port.is_empty())) {
        let address = format!("{host}:{port}");
        let listener = bind(&address).await.map_err(|error| format!("listen {address}: {error}"))?;
        println!("Cubix API: http://{} (db: {})", listener.local_addr().map_or(address, |address| address.to_string()), path.display());
        tokio::spawn(listen(state, listener, open.clone()));
    }
    drop(open);
    let signals = signal(SignalKind::interrupt()).and_then(|interrupt| Ok((interrupt, signal(SignalKind::terminate())?)));
    let (mut interrupt, mut terminate) = signals.map_err(|error| error.to_string())?;
    tokio::select! {
        _ = interrupt.recv() => {}
        _ = terminate.recv() => {}
        () = orphaned() => eprintln!("Parent process gone; stopping."),
    }
    // What was asked for is answered, but for what takes too long; then it reaches the log before the process exits.
    closing.send_replace(());
    let _ = timeout(Duration::from_secs(3), closing.closed()).await;
    state.duel.stop();
    state.traffic.log.flush().await;
    Ok(())
}

/// Ends once the process that started this server has, when `CUBIX_EXIT_WITH_PARENT` is set: a test runner killed midway must
/// not leave a server per test behind.
async fn orphaned() {
    if env::var_os("CUBIX_EXIT_WITH_PARENT").is_none() {
        return std::future::pending().await;
    }
    let parent = std::os::unix::process::parent_id();
    while std::os::unix::process::parent_id() == parent {
        sleep(Duration::from_millis(500)).await;
    }
}

/// Listens at an address. As many connections as the system allows may wait to be accepted: every app comes back at once
/// after a restart, and one turned away tries again a second later.
async fn bind(address: &str) -> io::Result<TcpListener> {
    let mut failed = io::Error::other("no such address");
    for address in lookup_host(address).await? {
        let socket = if address.is_ipv4() { TcpSocket::new_v4()? } else { TcpSocket::new_v6()? };
        socket.set_reuseaddr(true)?;
        match socket.bind(address).and_then(|()| socket.listen(4096)) {
            Ok(listener) => return Ok(listener),
            Err(error) => failed = error,
        }
    }
    Err(failed)
}

/// Takes connections until the server closes.
async fn listen(state: &'static AppState, listener: TcpListener, mut open: watch::Receiver<()>) {
    loop {
        let accepted = tokio::select! {
            accepted = listener.accept() => accepted,
            _ = open.changed() => return,
        };
        match accepted {
            Ok((stream, peer)) => {
                tokio::spawn(connection(state, stream, peer.ip().to_canonical(), open.clone()));
            }
            // Out of file descriptors, most likely: some close meanwhile.
            Err(error) => {
                eprintln!("Accept: {error}");
                sleep(Duration::from_millis(100)).await;
            }
        }
    }
}

/// How long a connection may wait for its next request, take to send a request's headers, and stop in the middle of a file.
const IDLE: Duration = Duration::from_secs(120);

/// A connection that ends gently. Closed with bytes still unread (an upload refused halfway), it would be reset, and its
/// client would lose the answer: what still comes is thrown away for a moment first.
struct Line {
    stream: TcpStream,
    /// Set while the client takes nothing of what is written to it.
    stalled: Option<Pin<Box<Sleep>>>,
    ending: Option<Pin<Box<Sleep>>>,
}

/// How long a client may take nothing of its answer: one that never reads would keep it in memory for ever.
const STALLED: Duration = Duration::from_secs(300);

impl Line {
    fn written(&mut self, cx: &mut Context<'_>, written: Poll<io::Result<usize>>) -> Poll<io::Result<usize>> {
        if written.is_ready() {
            self.stalled = None;
            return written;
        }
        ready!(self.stalled.get_or_insert_with(|| Box::pin(sleep(STALLED))).as_mut().poll(cx));
        Poll::Ready(Err(io::ErrorKind::TimedOut.into()))
    }
}

impl AsyncRead for Line {
    fn poll_read(mut self: Pin<&mut Self>, cx: &mut Context<'_>, buf: &mut ReadBuf<'_>) -> Poll<io::Result<()>> {
        Pin::new(&mut self.stream).poll_read(cx, buf)
    }
}

impl AsyncWrite for Line {
    fn poll_write(mut self: Pin<&mut Self>, cx: &mut Context<'_>, buf: &[u8]) -> Poll<io::Result<usize>> {
        let written = Pin::new(&mut self.stream).poll_write(cx, buf);
        self.written(cx, written)
    }

    fn poll_write_vectored(mut self: Pin<&mut Self>, cx: &mut Context<'_>, bufs: &[IoSlice<'_>]) -> Poll<io::Result<usize>> {
        let written = Pin::new(&mut self.stream).poll_write_vectored(cx, bufs);
        self.written(cx, written)
    }

    fn is_write_vectored(&self) -> bool {
        self.stream.is_write_vectored()
    }

    fn poll_flush(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<io::Result<()>> {
        Pin::new(&mut self.stream).poll_flush(cx)
    }

    fn poll_shutdown(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<io::Result<()>> {
        let line = &mut *self;
        if line.ending.is_none() {
            ready!(Pin::new(&mut line.stream).poll_shutdown(cx))?;
        }
        let ending = line.ending.get_or_insert_with(|| Box::pin(sleep(Duration::from_millis(500))));
        let mut unread = [0; 4096];
        while ending.as_mut().poll(cx).is_pending() {
            let mut buf = ReadBuf::new(&mut unread);
            ready!(Pin::new(&mut line.stream).poll_read(cx, &mut buf))?;
            if buf.filled().is_empty() {
                break;
            }
        }
        Poll::Ready(Ok(()))
    }
}

async fn connection(state: &'static AppState, stream: TcpStream, peer: IpAddr, mut open: watch::Receiver<()>) {
    let _ = stream.set_nodelay(true);
    let mut server = http1::Builder::new();
    // A client that closes its side after its request still gets its answer.
    server.timer(TokioTimer::new()).header_read_timeout(IDLE).title_case_headers(true).max_buf_size(64 * 1024).half_close(true);
    let serving = server.serve_connection(TokioIo::new(Line { stream, stalled: None, ending: None }), service_fn(|req| handle(state, peer, req))).with_upgrades();
    let mut serving = std::pin::pin!(serving);
    // An error here is a client gone, or one that speaks no HTTP: nobody to tell.
    tokio::select! {
        _ = serving.as_mut() => return,
        _ = open.changed() => serving.as_mut().graceful_shutdown(),
    }
    let _ = serving.await;
}

async fn handle(state: &'static AppState, peer: IpAddr, req: Request<Incoming>) -> Result<Res, Infallible> {
    if !well_escaped(req.uri().path()) {
        return Ok(plain(StatusCode::BAD_REQUEST, "400 Bad Request"));
    }
    let (head, body) = req.into_parts();
    let ip = state.traffic.ip(peer, &head.headers);
    let req = Req { head, body: Sent::Network(body), ip };
    // Its own task: a client that leaves does not cut a write in the middle, and a panic ends its own request.
    let answer = tokio::spawn(traffic::monitor(state, req, move |req| route(state, req)));
    Ok(answer.await.unwrap_or_else(|error| error_answer(&ApiError::internal(error))))
}

/// A request made on a socket (live.rs): the API's own routes, under the same limits and in the same log.
async fn call(state: &'static AppState, req: Req) -> Res {
    traffic::monitor(state, req, move |req| api::dispatch(state, req)).await
}

/// What answers a request, not started yet.
type Answer = Pin<Box<dyn Future<Output = Res> + Send>>;

fn answered(answer: impl Future<Output = Res> + Send + 'static) -> Answer {
    Box::pin(answer)
}

/// The same, of a route that may fail.
fn tried(answer: impl Future<Output = error::Result<Res>> + Send + 'static) -> Answer {
    Box::pin(async { answer.await.unwrap_or_else(|error| error_answer(&error)) })
}

/// Sends a request to what answers it: the API, the administration, or the site for every other address.
async fn route(state: &'static AppState, req: Req) -> Res {
    let method = req.head.method.clone();
    let path = String::from_utf8_lossy(&percent_decode(req.path())).into_owned();
    // An escaped slash belongs to its segment.
    let segments: Vec<String> = req.path().split('/').skip(1).map(|part| String::from_utf8_lossy(&percent_decode(part)).into_owned()).collect();
    let mut segments: Vec<&str> = segments.iter().map(String::as_str).collect();
    // An address with an empty segment or dots names no route of its own: its beginning says who answers.
    let mut parts = path.split('/').skip(1).peekable();
    let odd = std::iter::from_fn(|| parts.next().map(|part| (part, parts.peek().is_some()))).any(|(part, more)| part == "." || part == ".." || more && part.is_empty());
    if odd {
        segments = match () {
            () if path.starts_with("/api/admin/") => vec!["api", "admin", "-"],
            () if path.starts_with("/api/") => vec!["api", "-"],
            () => Vec::new(),
        };
    }
    // Whether pages of other origins may ask, and the methods it takes, "" for any.
    let (open, methods, answer) = match segments[..] {
        ["api", "admin", "live"] => (false, "GET,HEAD", answered(admin::upgrade(state, req))),
        ["api", "admin", first, ..] if !first.is_empty() => (false, "", answered(admin::dispatch(state, req))),
        ["api", "live"] => (true, "GET,HEAD", answered(live::upgrade(state, req))),
        // Pictures and videos of coaching conversations travel raw, above the limit of the JSON routes.
        ["api", "coaching", "conversations", id, "media"] if !id.is_empty() => {
            let id = id.to_owned();
            (true, "POST", answered(coaching::upload(state, req, id)))
        }
        ["api", "coaching", "media", id] if !id.is_empty() => {
            let id = id.to_owned();
            (true, "GET,HEAD", tried(async move { coaching::media(state, &req, &id).await }))
        }
        ["api", "coaching", "avatar"] => (true, "PUT,DELETE", answered(coaching::set_avatar(state, req))),
        ["api", "avatars", name] if !name.is_empty() => {
            let name = name.to_owned();
            (true, "GET,HEAD", tried(async move { coaching::avatar(&name).await }))
        }
        ["api", "mobile", "apk"] if method == Method::PUT => (true, "PUT", answered(release::upload(state, req))),
        ["api", "mobile", "apk"] => (true, "GET,HEAD,PUT", tried(release::apk())),
        ["api", "mobile", "updates", "assets", hash] if !hash.is_empty() => {
            let hash = hash.to_owned();
            if method == Method::PUT {
                (true, "PUT", answered(async move { release::upload_asset(state, req, &hash).await }))
            } else {
                (true, "GET,HEAD,PUT", tried(async move { release::asset(&hash).await }))
            }
        }
        ["api", "mobile", "updates"] => (true, "PUT", answered(release::publish(state, req))),
        ["api", "mobile", "updates", "manifest"] => (true, "GET,HEAD", answered(async move { release::manifest(&req).await })),
        // The WCA sends the browser back here, to be sent on into the app.
        ["api", "auth", "wca", "callback"] => (true, "GET,HEAD", answered(wca_auth::callback(state, req))),
        // The native app's sign-in page, a page of its own outside the site.
        ["connect"] => (false, "GET,HEAD", answered(async { connect::page() })),
        ["connect", "figtree.woff2"] => (false, "GET,HEAD", answered(async { connect::font() })),
        ["api", first, ..] if !first.is_empty() || segments.len() > 2 => (true, "", answered(api::dispatch(state, req))),
        _ => {
            return match &state.web {
                Some(site) => site.answer(req.head).await,
                None => with(empty(StatusCode::NOT_FOUND), [(header::CACHE_CONTROL, "no-store")]),
            };
        }
    };
    if open && method == Method::OPTIONS {
        let mut res = empty(StatusCode::OK);
        let headers = [header::ACCESS_CONTROL_ALLOW_ORIGIN, header::ACCESS_CONTROL_ALLOW_METHODS, header::ACCESS_CONTROL_ALLOW_HEADERS];
        headers.into_iter().for_each(|name| set(&mut res, name, "*"));
        vary(res.headers_mut());
        return res;
    }
    let taken = methods.is_empty() || methods.split(',').any(|taken| taken == method.as_str());
    let mut res = if taken { answer.await } else { method_not_allowed(methods) };
    if res.status() == StatusCode::SWITCHING_PROTOCOLS {
        return res;
    }
    // Another picture has another name, and a page's face is the same for good: one already fetched is never asked for again.
    let lasts = res.status() == StatusCode::OK && matches!(segments[..], ["api", "avatars", _] | ["connect", "figtree.woff2"]);
    set(&mut res, header::CACHE_CONTROL, if lasts { "public, max-age=31536000, immutable" } else { "no-store" });
    if open {
        set(&mut res, header::ACCESS_CONTROL_ALLOW_ORIGIN, "*");
        set(&mut res, header::ACCESS_CONTROL_EXPOSE_HEADERS, "*");
        vary(res.headers_mut());
    }
    res
}

/// Adds what the answer to another origin's page depends on, before what the route itself says.
fn vary(headers: &mut HeaderMap) {
    let own = headers.insert(header::VARY, HeaderValue::from_static("origin, access-control-request-method, access-control-request-headers"));
    if let Some(own) = own {
        headers.append(header::VARY, own);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_dotenv_is_read_as_written() {
        let line = |text| variable(text).map(|(name, value)| format!("{name}={value}")).unwrap_or_default();
        assert_eq!(line("export PORT = 47130 # the test port"), "PORT=47130");
        assert_eq!(line(r#"KEY="a # b\n\"c\" \\n""#), "KEY=a # b\n\"c\" \\n");
        assert_eq!(line("KEY='a\\n'"), "KEY=a\\n");
        assert_eq!(line("URL=http://x/#a=b"), "URL=http://x/#a=b");
        assert_eq!([line("# KEY=1"), line("KEY"), line("")], ["", "", ""]);
    }

    /// Who answers, by the address alone.
    #[tokio::test]
    async fn requests_reach_their_route() {
        let dir = db::tests::TempDir::new();
        let state = AppState::test_with(&dir, |state| state.web = None);
        let ask = async |method: &str, path: &str| {
            let res = route(state, http::tests::request(method, path, &[], "")).await;
            let header = |name| http::text(res.headers(), name).to_owned();
            (res.status().as_u16(), header(header::ALLOW), header(header::ACCESS_CONTROL_ALLOW_ORIGIN))
        };
        let answer = |status, allow: &str, origin: &str| (status, allow.to_owned(), origin.to_owned());
        assert_eq!(ask("GET", "/api/health").await, answer(200, "", "*"));
        assert_eq!(ask("OPTIONS", "/api/health").await, answer(200, "", "*"));
        assert_eq!(ask("GET", "/connect").await, answer(200, "", ""));
        assert_eq!(ask("POST", "/connect").await, answer(405, "GET,HEAD", ""));
        assert_eq!(ask("DELETE", "/api/mobile/apk").await, answer(405, "GET,HEAD,PUT", "*"));
        assert_eq!(ask("GET", "/api/mobile/apk").await, answer(404, "", "*"));
        assert_eq!(ask("GET", "/api/coaching/avatar").await, answer(405, "PUT,DELETE", "*"));
        // The administration answers its own addresses, the API the others, even written oddly.
        assert_eq!(ask("GET", "/api/admin/users").await, answer(503, "", ""));
        assert_eq!(ask("GET", "/api/admin/").await, answer(401, "", "*"));
        assert_eq!(ask("GET", "/api/admin//users").await.2, "");
        assert_eq!(ask("GET", "/api//health").await, answer(401, "", "*"));
        for path in ["/", "/api", "/api/", "/timer", "/apix/health"] {
            assert_eq!(ask("GET", path).await, answer(404, "", ""), "{path}");
        }
    }
}
