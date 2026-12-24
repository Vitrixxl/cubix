//! The Go API (go-api), over HTTPS: blocking calls, made away from the interface's thread.
use serde::de::DeserializeOwned;
use serde_json::Value;
use std::sync::OnceLock;
use std::time::Duration;

#[derive(Clone, Debug)]
pub enum ApiError {
    /// The server answered with an error: its status and message.
    Status(u16, String),
    /// The server could not be reached.
    Network(String),
}

impl ApiError {
    pub fn message(&self) -> String {
        match self {
            ApiError::Status(_, m) => crate::i18n::t(m),
            ApiError::Network(_) => crate::i18n::t("The server cannot be reached. Check your connection."),
        }
    }
    /// An error that trying again will not fix (a refused request), unlike the network's or the server's.
    pub fn refused(&self) -> bool { matches!(self, ApiError::Status(s, _) if *s < 500 && *s != 429 && *s != 401) }
    pub fn expired(&self) -> bool { matches!(self, ApiError::Status(401, _)) }
}

impl std::fmt::Display for ApiError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result { f.write_str(&self.message()) }
}

#[derive(Clone, Debug)]
pub struct Api {
    pub base: String,
    pub token: Option<String>,
    /// The app's socket, which carries what only reads and the sync while it is open.
    pub live: Option<crate::live::Sender>,
}

/// One agent for the whole app: a connection kept a minute serves the next request without a handshake (the server
/// keeps its own two).
fn agent() -> &'static ureq::Agent {
    static AGENT: OnceLock<ureq::Agent> = OnceLock::new();
    AGENT.get_or_init(|| ureq::Agent::config_builder().http_status_as_error(false).max_idle_age(Duration::from_secs(60)).build().into())
}

/// An answer's body, packed (pack.rs) or JSON.
pub struct Body {
    pub packed: bool,
    pub bytes: Vec<u8>,
}

/// The build of the Android app the server offers (download/qbix.json, written beside the APK), if it says.
pub fn latest_build(server: &str) -> Option<u64> {
    let mut response = agent().get(format!("{}/download/qbix.json", server.trim_end_matches('/'))).config().timeout_global(Some(Duration::from_secs(15))).build().call().ok()?;
    response.body_mut().read_json::<Value>().ok()?.get("build")?.as_u64()
}

/// Where the Android app is downloaded: a phone's own build, or the one for every processor (twice the weight) from a server without it.
pub fn apk(server: &str) -> String {
    let file = |name: &str| format!("{}/download/{name}", server.trim_end_matches('/'));
    let own = file("qbix-arm64.apk");
    let served = cfg!(target_arch = "aarch64") && agent().head(&own).config().timeout_global(Some(Duration::from_secs(15))).build().call().is_ok_and(|r| r.status().is_success());
    if served { own } else { file("qbix.apk") }
}

impl Api {
    pub fn new(server: &str, token: Option<String>) -> Self { Self { base: server.trim_end_matches('/').to_string() + "/api", token, live: None } }

    fn url(&self, path: &str) -> String { format!("{}/{}", self.base, path.trim_start_matches('/')) }

    fn finish(result: Result<ureq::http::Response<ureq::Body>, ureq::Error>) -> Result<Body, ApiError> {
        let mut response = result.map_err(|e| ApiError::Network(e.to_string()))?;
        let status = response.status().as_u16();
        let packed = response.headers().get("content-type").is_some_and(|t| t == crate::pack::TYPE);
        let bytes = response.body_mut().with_config().limit(64 << 20).read_to_vec().map_err(|e| if status >= 400 { ApiError::Status(status, String::new()) } else { ApiError::Network(e.to_string()) })?;
        Self::checked(status, Body { packed, bytes })
    }

    /// The body of an answer that is not an error's.
    fn checked(status: u16, body: Body) -> Result<Body, ApiError> {
        if status < 400 { return Ok(body) }
        // Refused in words that are not the server's: what stands before it answered, for it is being started again. Only a
        // body too long is its business.
        let value: Value = serde_json::from_slice(&body.bytes).map_err(|_| if matches!(status, 400 | 401 | 413 | 422) || status >= 500 { ApiError::Status(status, String::new()) } else { ApiError::Network(format!("status {status}")) })?;
        Err(ApiError::Status(status, value.get("error").and_then(Value::as_str).map_or_else(|| crate::i18n::t("Something went wrong. Please try again."), String::from)))
    }

    /// A request made on the socket, if it can be (`live::Sender::call`).
    fn on_socket(&self, method: &str, path: &str, body: &Value, seconds: u64) -> Option<Result<Body, ApiError>> {
        let a = self.live.as_ref()?.call(self.base.trim_end_matches("/api"), &self.token, method, path, body, Duration::from_secs(seconds.min(20)))?;
        Some(Self::checked(a.status, Body { packed: a.packed, bytes: a.body }))
    }

    pub fn get<T: DeserializeOwned>(&self, path: &str) -> Result<T, ApiError> { self.get_within(path, 15) }

    pub fn get_within<T: DeserializeOwned>(&self, path: &str, seconds: u64) -> Result<T, ApiError> { self.read(path, seconds)?.json() }

    /// GET `path`, its body as it came.
    pub fn read(&self, path: &str, seconds: u64) -> Result<Body, ApiError> {
        if let Some(answer) = self.on_socket("GET", path, &Value::Null, seconds) { return answer }
        let mut request = agent().get(self.url(path)).config().timeout_global(Some(Duration::from_secs(seconds))).build();
        if let Some(t) = &self.token { request = request.header("authorization", format!("Bearer {t}")) }
        Self::finish(request.call())
    }

    /// The sync's upload, its answer as it came. The server knows an operation sent twice, so the socket may carry it.
    pub fn sync(&self, path: &str, body: &Value) -> Result<Body, ApiError> { self.on_socket("POST", path, body, 20).unwrap_or_else(|| self.write("POST", path, body)) }

    /// POST, PUT, PATCH or DELETE `path` with a JSON body.
    pub fn send<T: DeserializeOwned>(&self, method: &str, path: &str, body: &Value) -> Result<T, ApiError> { self.write(method, path, body)?.json() }

    fn write(&self, method: &str, path: &str, body: &Value) -> Result<Body, ApiError> {
        let (agent, url) = (agent(), self.url(path));
        let auth = self.token.as_ref().map(|t| format!("Bearer {t}"));
        macro_rules! go {
            ($r:expr) => {{
                let mut r = $r.config().timeout_global(Some(Duration::from_secs(20))).build();
                if let Some(a) = &auth { r = r.header("authorization", a) }
                Self::finish(r.send_json(body))
            }};
        }
        match method {
            "POST" => go!(agent.post(url)),
            "PUT" => go!(agent.put(url)),
            "PATCH" => go!(agent.patch(url)),
            "DELETE" => go!(agent.delete(url).force_send_body()),
            _ => Err(ApiError::Status(405, "Unknown method".into())),
        }
    }

    pub fn post<T: DeserializeOwned>(&self, path: &str, body: &Value) -> Result<T, ApiError> { self.send("POST", path, body) }
}

impl Body {
    pub fn json<T: DeserializeOwned>(&self) -> Result<T, ApiError> {
        // Not JSON at all, it is not the server's: a hotel's sign-in page, say.
        let value: Value = serde_json::from_slice(&self.bytes).map_err(|e| ApiError::Network(e.to_string()))?;
        serde_json::from_value(value).map_err(|e| ApiError::Status(200, format!("Unexpected answer: {e}")))
    }
}

/// An encoded component of a path or query.
pub fn encode(s: &str) -> String {
    let mut out = String::new();
    for b in s.bytes() {
        if b.is_ascii_alphanumeric() || b"-_.~".contains(&b) { out.push(b as char) } else { out.push_str(&format!("%{b:02X}")) }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A proxy's own page says nothing of the request: it is made again later, not given up.
    #[test]
    fn a_refusal_is_the_servers_or_is_none() {
        let refused = |status: u16, bytes: &[u8]| Api::checked(status, Body { packed: false, bytes: bytes.to_vec() }).err().unwrap().refused();
        assert!(!refused(404, b"404 page not found\n") && !refused(403, b"<html>") && !refused(502, b""));
        assert!(refused(404, br#"{"error":"Unknown solve"}"#) && refused(422, br#"{"error":"Invalid request"}"#) && refused(413, b"too large"));
        assert!(Api::checked(401, Body { packed: false, bytes: vec![] }).err().unwrap().expired());
    }
}
