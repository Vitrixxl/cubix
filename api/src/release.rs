//! Mobile release information, the Android APK the server hands out and the over-the-air JavaScript updates expo-updates
//! fetches from it.
//!
//! The server and the APK are built from the same commit, but not in the same place: the Raspberry Pi has neither the
//! memory for Gradle nor an ARM64 Android NDK. `scripts/deploy.ts` therefore builds the APK on the developer's machine and
//! uploads it here with the admin password. The file lives next to the database, so it survives container rebuilds, and the
//! application only offers an APK download once a build with another runtime version (that is, other native code) has been
//! uploaded.
//!
//! Most deployments only change JavaScript. For those the script runs `expo export` and publishes the bundle here: each
//! asset is stored under its SHA-256 and a manifest per runtime version points at them. Phones ask
//! `GET /api/mobile/updates/manifest` on launch following the expo-updates protocol (version 1) and download a newer bundle
//! for their next start.

use crate::{
    AppState, VERSION,
    accounts::now,
    error::{ApiError, Result, fail},
    http::{Reply, Req, Res, accepts, answer, empty, error_answer, file, held, json_answer, plain, set, store, with},
    value::{Map, Value, json, parse},
};
use base64ct::{Base64, Encoding as _};
use hyper::{
    StatusCode,
    header::{self, HeaderName},
};
use std::path::{Path, PathBuf};

const APK_FILE: &str = "cubix-android-arm64.apk";
const META_FILE: &str = "cubix-android-arm64.json";
/// Where the application downloads it from; `info` announces it so clients need not hard-code it.
const APK_PATH: &str = "/api/mobile/apk";

pub const APK_MAX: usize = 256 << 20;
/// The bundle of an update weighs a few megabytes.
pub const ASSET_MAX: usize = 64 << 20;
const MANIFEST_MAX: usize = 2 << 20;

fn setting(name: &str) -> Option<String> {
    std::env::var(name).ok().map(|value| value.trim().to_owned()).filter(|value| !value.is_empty())
}

/// Commit time in minutes since the Unix epoch; see `CUBIX_BUILD_NUMBER` in the Dockerfile.
pub fn build_number() -> Option<u64> {
    setting("CUBIX_BUILD_NUMBER")?.parse().ok().filter(|n| *n > 0)
}

pub fn commit() -> Option<String> {
    setting("CUBIX_COMMIT")
}

/// `CUBIX_APK_DIR`, or an `apk` directory beside the SQLite database.
pub fn apk_dir() -> PathBuf {
    if let Some(dir) = std::env::var_os("CUBIX_APK_DIR").filter(|dir| !dir.is_empty()) {
        return dir.into();
    }
    let db = std::env::var_os("CUBIX_DB").map_or("cubix.db".into(), PathBuf::from);
    db.with_file_name("apk")
}

fn read_json(path: &Path) -> Option<Value> {
    parse(&std::fs::read(path).ok()?)
}

/// What was written next to the APK at upload time; null when nothing was uploaded yet.
fn metadata() -> Value {
    let meta = read_json(&apk_dir().join(META_FILE)).filter(|meta| meta["build"].as_u64().is_some());
    meta.filter(|_| apk_dir().join(APK_FILE).is_file()).unwrap_or_default()
}

/// Reads files: called off the network's tasks.
pub fn info() -> Value {
    let apk = metadata();
    json!({
        "version": VERSION,
        "build": build_number(),
        "commit": commit(),
        "apk": APK_PATH,
        "apkBuild": apk["build"],
        "apkCommit": apk["commit"],
        "apkRuntimeVersion": apk["runtimeVersion"],
        "apkSha256": apk["sha256"],
        "apkSize": apk["size"],
        "apkUploadedAt": apk["uploadedAt"],
        "updates": published_updates(),
    })
}

/// The over-the-air update stored for each runtime version, so the deploy script knows what to skip.
fn published_updates() -> Map {
    let entries = std::fs::read_dir(updates_dir()).into_iter().flatten().flatten();
    let updates = entries.filter_map(|entry| {
        let runtime = entry.file_name().to_str()?.strip_suffix(".json")?.to_owned();
        let update = read_update(&runtime)?;
        let shown = json!({"id": update["id"], "build": update["build"], "commit": update["commit"], "createdAt": update["createdAt"]});
        Some((runtime, shown))
    });
    Map::from_iter(updates)
}

/// `GET /api/mobile/apk` sends the uploaded APK; the phone's browser offers to install it.
pub async fn apk() -> Result<Res> {
    let meta = tokio::task::spawn_blocking(metadata).await.map_err(ApiError::internal)?;
    if meta.is_null() {
        return fail(404, "No APK has been uploaded to this server yet");
    }
    let mut res = file(&apk_dir().join(APK_FILE), "application/vnd.android.package-archive").await.map_err(ApiError::internal)?;
    set(&mut res, header::CONTENT_DISPOSITION, "attachment; filename=\"cubix-android-arm64.apk\"");
    if let Some(sum) = meta["sha256"].as_str() {
        set(&mut res, header::ETAG, &format!("\"{sum}\""));
    }
    Ok(res)
}

/// `PUT /api/mobile/apk` with `Authorization: Bearer <admin password>`, `X-Cubix-Build` and `X-Cubix-Commit` stores a new
/// APK atomically. Uploading the same build again is harmless.
pub async fn upload(state: &'static AppState, mut req: Req) -> Res {
    let mut meta = match apk_headers(state, &req).await {
        Ok(meta) => meta,
        Err(error) => return error_answer(&error),
    };
    let dir = apk_dir();
    if let Err(error) = tokio::fs::create_dir_all(&dir).await {
        return error_answer(&ApiError::internal(error));
    }
    // Every APK is a ZIP archive; anything else is a wrong file, not a signed build.
    let is_apk = |head: &[u8], size, _: &str| if size < 1024 || !head.starts_with(b"PK\x03\x04") { fail(422, "The body is not an APK") } else { Ok(()) };
    let (size, sum) = match store(&mut req, APK_MAX, &dir.join(APK_FILE), is_apk).await {
        Ok(stored) => stored,
        Err(res) => return res,
    };
    for (key, value) in [("sha256", sum.into()), ("size", Value::from(size)), ("uploadedAt", now().into())] {
        meta.set(key, value);
    }
    let stored = tokio::task::spawn_blocking(move || {
        write(&dir.join(META_FILE), &meta)?;
        println!("Stored APK build {} ({}) — {size} bytes", meta["build"], short(meta["commit"].text()));
        Ok(info())
    });
    match stored.await.unwrap_or_else(|error| Err(ApiError::internal(error))) {
        Ok(info) => json_answer(StatusCode::OK, info.to_bytes()),
        Err(error) => error_answer(&error),
    }
}

fn short(commit: &str) -> &str {
    commit.get(..7).unwrap_or(commit)
}

/// Checks an APK upload before its body is read: the password, the build, commit and runtime.
async fn apk_headers(state: &'static AppState, req: &Req) -> Result<Value> {
    authorize(state, req).await?;
    let Some(build) = req.header("x-cubix-build").trim().parse::<u64>().ok().filter(|n| *n > 0) else {
        return fail(422, "X-Cubix-Build must be a positive build number");
    };
    let commit = req.header("x-cubix-commit").trim();
    if !is_commit(commit) {
        return fail(422, "X-Cubix-Commit must be a hexadecimal commit");
    }
    // APKs built before expo-updates carry no runtime version; the application then falls back to comparing build numbers.
    let runtime = Some(req.header("x-cubix-runtime").trim()).filter(|runtime| !runtime.is_empty());
    if runtime.is_some_and(|runtime| !is_runtime_version(runtime)) {
        return fail(422, "X-Cubix-Runtime is not a runtime version");
    }
    Ok(json!({"build": build, "commit": commit, "runtimeVersion": runtime}))
}

/// Writes beside `path`, then renames over it.
fn write(path: &Path, value: &Value) -> Result<()> {
    let mut temporary = path.as_os_str().to_owned();
    temporary.push(".tmp");
    let written = std::fs::write(&temporary, value.to_bytes()).and_then(|()| std::fs::rename(&temporary, path));
    written.map_err(ApiError::internal)
}

/// Checks `CUBIX_ADMIN_PASSWORD`, sent as `Authorization: Bearer <password>` by `scripts/deploy.ts`. This password is kept
/// for mobile uploads only: the web administration uses the token generated by `cubix-api admin-token` instead.
async fn authorize(state: &'static AppState, req: &Req) -> Result<()> {
    if !state.admin.upload_configured() {
        return fail(503, "Set CUBIX_ADMIN_PASSWORD in .env to accept mobile uploads");
    }
    let password = req.header(header::AUTHORIZATION).strip_prefix("Bearer ").unwrap_or("").trim();
    if password.is_empty() || password.len() > 256 {
        return fail(401, "Missing admin password");
    }
    if state.admin.verify_upload(password.to_owned()).await? { Ok(()) } else { fail(401, "Incorrect password") }
}

fn is_commit(value: &str) -> bool {
    (1..=64).contains(&value.len()) && value.bytes().all(|c| c.is_ascii_hexdigit())
}

/// Letters, digits and these other characters only.
fn is_plain(value: &str, others: &str) -> bool {
    value.chars().all(|c| c.is_ascii_alphanumeric() || others.contains(c))
}

/// Runtime versions name files on disk, so only a conservative character set is accepted.
fn is_runtime_version(value: &str) -> bool {
    (1..=64).contains(&value.len()) && is_plain(value, ".-_")
}

fn is_sha256(value: &str) -> bool {
    value.len() == 64 && is_commit(value)
}

fn updates_dir() -> PathBuf {
    apk_dir().join("updates")
}

fn assets_dir() -> PathBuf {
    updates_dir().join("assets")
}

fn read_update(runtime: &str) -> Option<Value> {
    read_json(&updates_dir().join(format!("{runtime}.json"))).filter(|update| update["id"].as_str().is_some() && update["launchAsset"].as_object().is_some())
}

/// `PUT /api/mobile/updates/assets/{sha256}` stores one exported file under its hash. The content is verified against the
/// path, so a corrupt upload is refused rather than served.
pub async fn upload_asset(state: &'static AppState, mut req: Req, hash: &str) -> Res {
    if let Err(error) = authorize(state, &req).await {
        return error_answer(&error);
    }
    if !is_sha256(hash) {
        return error_answer(&ApiError::new(422, "The asset path must be a hexadecimal SHA-256"));
    }
    let dir = assets_dir();
    if let Err(error) = tokio::fs::create_dir_all(&dir).await {
        return error_answer(&ApiError::internal(error));
    }
    let is_asset = |_: &[u8], size, sum: &str| match size {
        0 => fail(422, "The asset is empty"),
        _ if sum != hash => fail(422, "The asset does not match its SHA-256"),
        _ => Ok(()),
    };
    match store(&mut req, ASSET_MAX, &dir.join(hash), is_asset).await {
        Ok((size, _)) => json_answer(StatusCode::OK, json!({"size": size}).to_bytes()),
        Err(res) => res,
    }
}

/// Validates one manifest asset from the publish request and keeps the fields expo-updates reads.
fn asset_entry(value: &Value, launch: bool) -> Result<Value> {
    let hash = value["hash"].text();
    let key = value["key"].text();
    let kind = value["contentType"].text();
    if !is_sha256(hash) || !(1..=128).contains(&key.len()) || !is_plain(key, "-_.") || !(1..=128).contains(&kind.len()) || !kind.is_ascii() {
        return fail(422, "Each asset needs a SHA-256 hash, a key and a content type");
    }
    let given = value["fileExtension"].as_str();
    let extension = given.filter(|e| e.len() <= 16 && e.strip_prefix('.').is_some_and(|e| is_plain(e, "")));
    if extension.is_none() && (!launch || given.is_some()) {
        return fail(422, "Asset file extensions look like \".png\"");
    }
    if !assets_dir().join(hash).is_file() {
        return Err(ApiError::new(422, format!("Asset {hash} was not uploaded")));
    }
    Ok(json!({"hash": hash, "key": key, "contentType": kind, "fileExtension": extension}))
}

/// `PUT /api/mobile/updates` publishes a manifest for one runtime version once its assets are stored. The body carries
/// `runtimeVersion`, `build`, `commit`, `launchAsset`, `assets` and the public Expo config (`expoClient`) the application
/// reads through `Constants.expoConfig`.
///
/// mobile/scripts/export-update.ts sends the finished `manifest` text and its `signature`, made on the developer's machine
/// with a key this server never sees: both are stored and served byte for byte, so neither a compromised server nor a leaked
/// admin password can hand phones a bundle that key did not sign.
pub async fn publish(state: &'static AppState, mut req: Req) -> Res {
    // The password before the body: a stranger never has 2 MB read.
    if let Err(error) = authorize(state, &req).await {
        return error_answer(&error);
    }
    let kind = req.header(header::CONTENT_TYPE).split(';').next().unwrap_or("").trim().to_lowercase();
    if !kind.strip_prefix("application/").is_some_and(|kind| kind == "json" || kind.ends_with("+json")) {
        return plain(StatusCode::UNSUPPORTED_MEDIA_TYPE, "Expected request with `Content-Type: application/json`");
    }
    let body = match req.read(MANIFEST_MAX).await {
        Ok(body) => body,
        Err(res) => return res,
    };
    let Some(body) = parse(&body) else {
        return plain(StatusCode::BAD_REQUEST, "Failed to parse the request body as JSON");
    };
    let stored = tokio::task::spawn_blocking(move || store_update(&body)).await;
    let stored = stored.unwrap_or_else(|error| Err(ApiError::internal(error)));
    answer(accepts(&req.head.headers, "gzip"), stored.map(Reply::from)).await
}

fn store_update(body: &Value) -> Result<Value> {
    let Some(runtime) = body["runtimeVersion"].as_str().filter(|runtime| is_runtime_version(runtime)) else {
        return fail(422, "runtimeVersion is required");
    };
    let Some(build) = body["build"].as_u64().filter(|n| *n > 0) else {
        return fail(422, "build must be a positive build number");
    };
    let commit = body["commit"].text();
    if !is_commit(commit) {
        return fail(422, "commit must be a hexadecimal commit");
    }
    let launch = asset_entry(&body["launchAsset"], true)?;
    let Some(assets) = body["assets"].as_array() else { return fail(422, "assets must be an array") };
    let assets = assets.iter().map(|asset| asset_entry(asset, false)).collect::<Result<Vec<_>>>()?;
    if assets.len() > 10_000 {
        return fail(422, "Too many assets");
    }
    let expo = &body["expoClient"];
    if !expo.is_null() && expo.as_object().is_none() {
        return fail(422, "expoClient must be an object");
    }
    // The signed text is served as it is, so the update takes the id and date written in it. An update is signed or refused:
    // phones built before the certificate would run an unsigned one.
    let manifest = body["manifest"].text();
    let parsed = parse(manifest.as_bytes()).unwrap_or_default();
    let (Some(id), Some(created)) = (parsed["id"].as_str(), parsed["createdAt"].as_str().filter(|_| parsed["runtimeVersion"] == runtime)) else {
        return fail(422, "manifest must be the text of this runtime version's manifest");
    };
    let signature = body["signature"].text();
    if !Base64::decode_vec(&signature.replace(['\r', '\n'], "")).is_ok_and(|bytes| (1..=1024).contains(&bytes.len())) {
        return fail(422, "signature must be the manifest's signature in base64");
    }
    let update = json!({
        "id": id,
        "createdAt": created,
        "runtimeVersion": runtime,
        "build": build,
        "commit": commit,
        "launchAsset": launch,
        "assets": assets,
        "expoClient": expo,
        "manifest": manifest,
        "signature": signature,
    });
    std::fs::create_dir_all(updates_dir()).map_err(ApiError::internal)?;
    write(&updates_dir().join(format!("{runtime}.json")), &update)?;
    println!("Published update build {build} ({}) for runtime {runtime}", short(commit));
    Ok(info())
}

/// `GET /api/mobile/updates/manifest`: the expo-updates protocol. The phone names its runtime version and platform in
/// headers; the answer is the stored manifest, sent verbatim with its signature in `expo-signature`, or an empty 204 that
/// means "nothing newer". An update stored unsigned, from before signing, is never sent: phones built before the certificate
/// would run it.
pub async fn manifest(req: &Req) -> Res {
    let (runtime, platform) = (req.header("expo-runtime-version").trim().to_owned(), req.header("expo-platform").trim());
    let mut update = Value::Null;
    if is_runtime_version(&runtime) && matches!(platform, "" | "android") {
        update = tokio::task::spawn_blocking(move || read_update(&runtime)).await.ok().flatten().unwrap_or_default();
    }
    let signature = update["signature"].text().to_owned();
    let mut res = if update["manifest"].is_null() || signature.is_empty() {
        empty(StatusCode::NO_CONTENT)
    } else {
        let mut res = held(StatusCode::OK, "application/json", update["manifest"].text().to_owned());
        set(&mut res, HeaderName::from_static("expo-signature"), &format!("sig=\"{signature}\", keyid=\"main\", alg=\"rsa-v1_5-sha256\""));
        res
    };
    res = with(res, [(HeaderName::from_static("expo-protocol-version"), "1"), (HeaderName::from_static("expo-sfv-version"), "0")]);
    res
}

/// `GET /api/mobile/updates/assets/{sha256}` sends one stored file. The manifest carries the content type, so the file
/// itself is served as opaque bytes.
pub async fn asset(hash: &str) -> Result<Res> {
    if !is_sha256(hash) {
        return fail(404, "No such asset");
    }
    let Ok(mut res) = file(&assets_dir().join(hash), "application/octet-stream").await else { return fail(404, "No such asset") };
    set(&mut res, header::ETAG, &format!("\"{hash}\""));
    Ok(res)
}
