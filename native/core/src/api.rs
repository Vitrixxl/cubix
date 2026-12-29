//! The API (api/), over HTTPS: blocking calls, made away from the interface's thread.
use serde::de::DeserializeOwned;
use serde_json::Value;
use crate::net::{self, Request, Response};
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

/// An answer's body, packed (pack.rs) or JSON.
pub struct Body {
    pub packed: bool,
    pub bytes: Vec<u8>,
}

/// What the site says of a build it offers, in a file of its download/.
fn said(server: &str, file: &str) -> Option<Value> {
    let response = net::fetch(&Request { method: "GET", url: &format!("{}/download/{file}", server.trim_end_matches('/')), token: None, body: None, seconds: 15 }).ok()?;
    serde_json::from_slice(&response.body.ok()?).ok()
}

/// The build of the Android app the server offers to install (download/qbix.json, written beside the APK), if it says.
pub fn latest_build(server: &str) -> Option<u64> { said(server, "qbix.json")?.get("build")?.as_u64() }

/// What the site calls the program it has for this system (native/desktop); None where it has none.
pub const SYSTEM: Option<&str> = if !cfg!(target_arch = "x86_64") { None } else if cfg!(target_os = "linux") { Some("linux-x86_64") } else if cfg!(windows) { Some("windows-x86_64") } else { None };

/// The build of that program (download/<system>.json).
pub fn program_build(server: &str) -> Option<u64> { said(server, &format!("{}.json", SYSTEM?))?.get("build")?.as_u64() }

/// The build it offers to run in place of the one installed (download/app.json), by a host of this `version`: often newer
/// than the APK, which is only made again when the host itself changes.
pub fn run_build(server: &str, version: u32) -> Option<u64> { said(server, "app.json").and_then(|offer| runs(&offer, version)) }

/// The build of an offer, if a host of `version` runs it.
fn runs(offer: &Value, version: u32) -> Option<u64> { (offer["version"].as_u64() == Some(version.into())).then(|| offer["build"].as_u64()).flatten() }

/// Where the Android app is downloaded: a phone's own build, or the one for every processor (twice the weight) from a server without it.
pub fn apk(server: &str) -> String {
    let file = |name: &str| format!("{}/download/{name}", server.trim_end_matches('/'));
    let own = file("qbix-arm64.apk");
    let served = cfg!(target_arch = "aarch64") && net::head(&own);
    if served { own } else { file("qbix.apk") }
}

impl Api {
    pub fn new(server: &str, token: Option<String>) -> Self { Self { base: server.trim_end_matches('/').to_string() + "/api", token, live: None } }

    fn url(&self, path: &str) -> String { format!("{}/{}", self.base, path.trim_start_matches('/')) }

    fn request(&self, method: &str, path: &str, body: Option<&[u8]>, seconds: u64) -> Result<Body, ApiError> {
        let Response { status, kind, body } = net::fetch(&Request { method, url: &self.url(path), token: self.token.as_deref(), body, seconds }).map_err(ApiError::Network)?;
        let bytes = body.map_err(|e| if status >= 400 { ApiError::Status(status, String::new()) } else { ApiError::Network(e) })?;
        Self::checked(status, Body { packed: kind == crate::pack::TYPE, bytes })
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
        self.request("GET", path, None, seconds)
    }

    /// The sync's upload, its answer as it came. The server knows an operation sent twice, so the socket may carry it.
    pub fn sync(&self, path: &str, body: &Value) -> Result<Body, ApiError> { self.on_socket("POST", path, body, 20).unwrap_or_else(|| self.write("POST", path, body)) }

    /// POST, PUT, PATCH or DELETE `path` with a JSON body.
    pub fn send<T: DeserializeOwned>(&self, method: &str, path: &str, body: &Value) -> Result<T, ApiError> { self.write(method, path, body)?.json() }

    fn write(&self, method: &str, path: &str, body: &Value) -> Result<Body, ApiError> {
        if !matches!(method, "POST" | "PUT" | "PATCH" | "DELETE") { return Err(ApiError::Status(405, "Unknown method".into())) }
        self.request(method, path, Some(body.to_string().as_bytes()), 20)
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

    #[test]
    fn a_build_made_for_another_host_is_not_run() {
        let offer = serde_json::json!({"build": 9, "version": 2, "sha256": "", "signature": ""});
        assert_eq!((runs(&offer, 2), runs(&offer, 1), runs(&serde_json::json!({"build": 9}), 1)), (Some(9), None, None));
    }
}
