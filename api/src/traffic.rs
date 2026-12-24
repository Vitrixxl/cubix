//! Whom a request comes from, how many they may send, and what the administration is told of it.

use crate::{
    AppState,
    accounts::now,
    activity::{Actor, Entry, Log},
    http::{Req, Res, json_answer, percent_decode, with},
    value::json,
};
use hyper::{
    HeaderMap, StatusCode,
    header::{self, HeaderValue},
};
use std::{
    collections::HashMap,
    net::{IpAddr, Ipv6Addr},
    sync::{Mutex, PoisonError},
    time::Instant,
};
use tokio::sync::watch;

const MAX_IPS: usize = 20_000;

/// An allowance: `cap` at once, refilled over some seconds.
#[derive(Clone)]
pub struct Bucket {
    pub tokens: f64,
    pub at: i64,
}

impl Bucket {
    pub fn new(cap: f64) -> Self {
        Self { tokens: cap, at: now() }
    }

    pub fn allow(&mut self, cap: f64, seconds: f64) -> bool {
        let current = now();
        self.tokens = (self.tokens + (current - self.at).max(0) as f64 / 1000. * cap / seconds).min(cap);
        self.at = current;
        let allowed = self.tokens >= 1.;
        if allowed {
            self.tokens -= 1.;
        }
        allowed
    }
}

/// A client's rate limits; `recorded` once one of its requests was answered (not a health probe).
struct Client {
    recorded: bool,
    last: i64,
    http: Bucket,
    files: Bucket,
    auth: Bucket,
    admin: Bucket,
    ws: Bucket,
}

pub struct Traffic {
    pub log: Log,
    updates: watch::Sender<()>,
    ips: Mutex<HashMap<IpAddr, Client>>,
    pub started: i64,
    pub limit: u32,
    pub trusted: Vec<IpAddr>,
}

/// How many times the API's limit a client may fetch of the site's files a minute.
const FILES: f64 = 10.;

/// Whom the limits count. An IPv6 client usually holds a whole /64, so the /64 is one client.
pub fn key(ip: IpAddr) -> IpAddr {
    match ip {
        IpAddr::V6(ip) => Ipv6Addr::from_bits(ip.to_bits() >> 64 << 64).into(),
        ip => ip,
    }
}

impl Traffic {
    pub fn new(log: Log) -> Self {
        let limit = std::env::var("CUBIX_RATE_LIMIT").ok().and_then(|v| v.parse().ok()).filter(|n| *n > 0);
        let trusted = std::env::var("CUBIX_TRUSTED_PROXIES").unwrap_or_default();
        Self {
            log,
            updates: watch::channel(()).0,
            ips: Mutex::default(),
            started: now(),
            limit: limit.unwrap_or(600),
            trusted: trusted.split(',').filter_map(|v| v.trim().parse().ok()).collect(),
        }
    }

    /// Clients currently tracked in memory with at least one recorded request.
    pub fn live_ips(&self) -> usize {
        self.ips().values().filter(|c| c.recorded).count()
    }

    fn ips(&self) -> std::sync::MutexGuard<'_, HashMap<IpAddr, Client>> {
        self.ips.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Changes whenever a request other than a health probe or an administration request is answered: the administration's
    /// live socket tells its views to refetch.
    pub fn subscribe(&self) -> watch::Receiver<()> {
        self.updates.subscribe()
    }

    pub fn ip(&self, peer: IpAddr, headers: &HeaderMap) -> IpAddr {
        // Walk from the trusted socket towards the first untrusted hop. Never trust arbitrary XFF. Several header lines are
        // one list (RFC 9110): reading the first alone would trust a client-sent line.
        let mut current = peer;
        for line in headers.get_all("x-forwarded-for").iter().rev() {
            // Read whatever its bytes: a client's `é` must not hide the address the proxy wrote after it.
            for hop in String::from_utf8_lossy(line.as_bytes()).rsplit(',') {
                if !self.trusted.contains(&current) {
                    return current;
                }
                match hop.trim().parse::<IpAddr>() {
                    Ok(ip) => current = ip.to_canonical(),
                    Err(_) => return peer,
                }
            }
        }
        current
    }

    /// Whether a client may send this request; `path` is the route as the router decodes it (`route`).
    pub fn allow(&self, ip: IpAddr, path: &str, websocket: bool) -> bool {
        let ip = key(ip);
        let mut ips = self.ips();
        if !ips.contains_key(&ip) && ips.len() >= MAX_IPS {
            // Inactive buckets go first, else the least recently active tenth. Refusing new clients would let a flood of
            // addresses lock everyone out; the flooding clients are the most recent, so they keep their spent buckets.
            let mut lasts: Vec<i64> = ips.values().map(|c| c.last).collect();
            lasts.sort_unstable();
            let cutoff = lasts[lasts.len() / 10].max(now() - 900_000);
            ips.retain(|_, c| c.last > cutoff);
        }
        let limit = f64::from(self.limit);
        let client = ips.entry(ip).or_insert_with(|| Client {
            recorded: false,
            last: 0,
            http: Bucket::new(limit),
            files: Bucket::new(limit * FILES),
            auth: Bucket::new(20.),
            admin: Bucket::new(5.),
            ws: Bucket::new(120.),
        });
        client.last = now();
        if websocket {
            return client.ws.allow(120., 60.);
        }
        // The site's files and pages count apart, with more room: an app's first load is a few hundred of them.
        if !path.starts_with("/api/") {
            return client.files.allow(limit * FILES, 60.);
        }
        let general = client.http.allow(limit, 60.);
        let special = match path {
            "/api/admin/login" => client.admin.allow(5., 900.),
            "/api/auth/google" | "/api/auth/dev" => client.auth.allow(20., 60.),
            _ => true,
        };
        general && special
    }

    fn record(&self, ip: IpAddr, path: &str) {
        if let Some(client) = self.ips().get_mut(&key(ip)) {
            client.recorded = true;
            client.last = now();
        }
        // The administration's own requests would otherwise make its views refetch themselves.
        if !path.starts_with("/api/admin/") {
            self.updates.send_replace(());
        }
    }
}

/// The path the limits judge, an API path decoded as the API routes it: `/api/auth/%6cogin` signs in.
fn route(path: &str) -> String {
    if path.starts_with("/api/") { format!("/api/{}", String::from_utf8_lossy(&route_path(path))) } else { path.into() }
}

/// The route an API path names: every leading `/api/` stripped, then percent-decoded.
pub fn route_path(path: &str) -> Vec<u8> {
    percent_decode(path.trim_start_matches("/api/"))
}

/// Answers a request with `next` unless its client sent too many; then the headers every answer carries, and the log.
pub async fn monitor(state: &'static AppState, req: Req, next: impl AsyncFnOnce(Req) -> Res) -> Res {
    let traffic = &state.traffic;
    let (ip, path) = (req.ip, req.path().to_owned());
    let mut entry = Entry {
        at: 0,
        ip,
        method: req.method().chars().take(16).collect(),
        path: path.chars().take(300).collect(),
        status: 0,
        ms: 0.,
        // A short, printable user agent only; never other headers.
        agent: Some(req.header(header::USER_AGENT).chars().filter(|c| !c.is_control()).take(160).collect::<String>()).filter(|v| !v.is_empty()),
        actor: None,
    };
    let start = Instant::now();
    let route = route(&path);
    let mut res = if traffic.allow(ip, &route, false) {
        next(req).await
    } else {
        let retry = match route.as_str() {
            "/api/admin/login" => "180",
            path if path.starts_with("/api/auth/") => "3",
            _ => "60",
        };
        let told = json!({"error": "Too many requests. Please retry shortly."}).to_bytes();
        with(json_answer(StatusCode::TOO_MANY_REQUESTS, told), [(header::RETRY_AFTER, retry)])
    };
    if res.status() != StatusCode::SWITCHING_PROTOCOLS {
        for (name, value) in [
            (header::X_CONTENT_TYPE_OPTIONS, "nosniff"),
            // Production is HTTPS only; browsers ignore HSTS on the plain HTTP of local servers.
            (header::STRICT_TRANSPORT_SECURITY, "max-age=31536000"),
            // Nothing frames the site: the phone app's web frames are srcdoc documents, which these do not govern.
            (header::X_FRAME_OPTIONS, "DENY"),
            (header::CONTENT_SECURITY_POLICY, "frame-ancestors 'none'"),
            (header::REFERRER_POLICY, "strict-origin-when-cross-origin"),
        ] {
            res.headers_mut().insert(name, HeaderValue::from_static(value));
        }
    }
    // Health probes still obey rate limits, but never feed admin telemetry.
    if path != "/api/health" {
        traffic.record(ip, &path);
        entry.at = now();
        entry.status = res.status().as_u16();
        entry.ms = start.elapsed().as_secs_f64() * 1000.;
        entry.actor = res.extensions_mut().remove::<Actor>();
        traffic.log.request(entry);
    }
    res
}

#[cfg(test)]
mod tests {
    use super::*;

    fn traffic(limit: u32, trusted: &[&str]) -> Traffic {
        let trusted = trusted.iter().map(|ip| ip.parse().unwrap()).collect();
        Traffic { log: Log::closed(), updates: watch::channel(()).0, ips: Mutex::default(), started: 0, limit, trusted }
    }

    fn ip(text: &str) -> IpAddr {
        text.parse().unwrap()
    }

    #[test]
    fn an_ipv6_client_is_its_64() {
        let traffic = traffic(3, &[]);
        for (i, address) in ["2001:db8:1:2::1", "2001:db8:1:2::2", "2001:db8:1:2:ffff::9", "2001:db8:1:2::3"].iter().enumerate() {
            assert_eq!(traffic.allow(ip(address), "/api/moves", false), i < 3, "{address}");
        }
        assert!(traffic.allow(ip("2001:db8:1:3::1"), "/api/moves", false));
    }

    #[test]
    fn a_full_table_forgets_its_oldest() {
        let traffic = traffic(600, &[]);
        assert!(traffic.allow(ip("10.0.0.0"), "/", false));
        {
            let mut ips = traffic.ips();
            let at = now();
            let Some(first) = ips.remove(&ip("10.0.0.0")) else { panic!() };
            for i in 0..MAX_IPS as u32 {
                let client = Client { last: at - i64::from(i), http: first.http.clone(), files: first.files.clone(), auth: first.auth.clone(), admin: first.admin.clone(), ws: first.ws.clone(), recorded: false };
                ips.insert(std::net::Ipv4Addr::from(0x0A00_0000 + i).into(), client);
            }
        }
        assert!(traffic.allow(ip("192.0.2.1"), "/api/moves", false));
        assert!(traffic.ips().contains_key(&ip("10.0.0.0")));
        assert!(traffic.ips().len() <= MAX_IPS * 9 / 10 + 1);
    }

    #[test]
    fn limits_judge_the_decoded_path() {
        for (path, want) in [("/api/auth/%6cogin", "/api/auth/login"), ("/api//api/auth/register", "/api/auth/register"), ("/app", "/app")] {
            assert_eq!(route(path), want);
        }
    }

    #[test]
    fn forwarded_lines_are_one_list() {
        let traffic = traffic(600, &["127.0.0.1", "10.0.0.1"]);
        let from = |peer: &str, lines: &[&str]| {
            let mut headers = HeaderMap::new();
            for line in lines {
                headers.append("x-forwarded-for", HeaderValue::from_bytes(line.as_bytes()).unwrap());
            }
            traffic.ip(ip(peer), &headers)
        };
        assert_eq!(from("127.0.0.1", &["198.51.100.1", "203.0.113.7"]), ip("203.0.113.7"));
        assert_eq!(from("127.0.0.1", &["198.51.100.1, 203.0.113.7, 10.0.0.1"]), ip("203.0.113.7"));
        assert_eq!(from("127.0.0.1", &["::ffff:192.0.2.7"]), ip("192.0.2.7"));
        assert_eq!(from("127.0.0.1", &["spoofed"]), ip("127.0.0.1"));
        assert_eq!(from("127.0.0.1", &["é, 203.0.113.7"]), ip("203.0.113.7"));
        assert_eq!(from("127.0.0.1", &[]), ip("127.0.0.1"));
        assert_eq!(from("192.0.2.9", &["203.0.113.7"]), ip("192.0.2.9"));
    }

    #[test]
    fn files_count_apart() {
        let (traffic, ip) = (traffic(2, &[]), ip("192.0.2.7"));
        for i in 0..20 {
            assert!(traffic.allow(ip, "/build/main.js", false), "file {i}");
        }
        assert!(!traffic.allow(ip, "/build/main.js", false));
        assert_eq!([(); 3].map(|()| traffic.allow(ip, "/api/me", false)), [true, true, false]);
    }
}
