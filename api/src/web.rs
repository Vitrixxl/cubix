//! The web application built by `desktop/web.ts`.
//! Only files that exist are served, the administration's pages (`/admin`, `/admin/…`) and the app's: each of its
//! addresses, under the prefix of its language but English's (`/fr/timer`), is its page written ahead of time
//! (`desktop/prerender.tsx`) when it has one, else the single-page app's `index.html`. The site's root is the landing page
//! (`landing.html`): the app lives under its own paths, `/timer` first.

use crate::{
    api::shared_solve,
    db::Db,
    error::ApiError,
    http::{Content, Res, accepts, empty, error_answer, escape, file_type, held, method_not_allowed, percent_decode, query, redirect, serve, set, text},
    value::Value,
};
use hyper::{
    HeaderMap, StatusCode,
    header::{self, HeaderValue},
    http::request::Parts,
};
use std::{
    fs::File,
    io::Read as _,
    path::{Path, PathBuf},
    time::UNIX_EPOCH,
};

/// The first segment of every address of the app (`src/client/lib/route.ts`).
const PAGES: [&str; 16] = [
    "login", "onboarding", "timer", "algorithms", "training", "duel", "learn", "coaching", "community", "tournaments", "match", "daily",
    "wca", "profile", "solve", "s",
];

/// The languages whose pages live under their prefix; English's are at the root.
const LANGUAGES: [&str; 4] = ["fr", "es", "it", "de"];

/// `CUBIX_WEB_DIR`, else `dist/web` next to the working directory.
pub fn directory() -> PathBuf {
    std::env::var_os("CUBIX_WEB_DIR").map_or("dist/web".into(), PathBuf::from)
}

pub struct Site {
    dir: PathBuf,
    landing: &'static str,
    admin: &'static str,
    db: Db,
}

impl Site {
    /// The site, when it has been built.
    pub fn open(dir: PathBuf, db: Db) -> Option<Self> {
        let built = |name| dir.join(name).is_file();
        built("index.html").then(|| Self {
            // A build from before the landing page keeps the app at the root.
            landing: if built("landing.html") { "landing.html" } else { "index.html" },
            // The administration's page: the app's without its chunks loaded ahead (`desktop/web.ts`).
            admin: if built("admin.html") { "admin.html" } else { "index.html" },
            db,
            dir: dir.clone(),
        })
    }

    pub fn dir(&self) -> &Path {
        &self.dir
    }

    /// Answers any address outside the API.
    pub async fn answer(&'static self, head: Parts) -> Res {
        let path = head.uri.path().to_owned();
        // A shared solve's page is titled after it.
        let solve = match app_path(&path) {
            Some((_, page)) if head.method == "GET" || head.method == "HEAD" => self.shared(&page).await,
            _ => None,
        };
        let res = tokio::task::spawn_blocking(move || self.file(&head, solve)).await;
        let mut res = res.unwrap_or_else(|error| error_answer(&ApiError::internal(error)));
        // Bundles and the phone app's files carry a content hash, vendor modules their version in the path.
        if res.status().is_success() || res.status() == StatusCode::NOT_MODIFIED {
            let fixed = ["/build/", "/vendor/", "/phone/_expo/static/", "/phone/assets/"].iter().any(|prefix| path.starts_with(prefix));
            let cache = if fixed { "public, max-age=31536000, immutable" } else { "no-cache" };
            res.headers_mut().insert(header::CACHE_CONTROL, HeaderValue::from_static(cache));
        }
        res
    }

    /// The solve an address of the app shares (`s/<id>`, `solve/<token>` for the links made before), with its id.
    async fn shared(&self, page: &str) -> Option<(String, Value)> {
        let id = page.strip_prefix("s/").or_else(|| page.strip_prefix("solve/")).filter(|id| !id.contains('/'))?.to_owned();
        let key = id.clone();
        self.db.read(move |db| shared_solve(db, &key)).await.ok().map(|solve| (id, solve))
    }

    fn file(&self, head: &Parts, solve: Option<(String, Value)>) -> Res {
        let path = head.uri.path();
        let name = match path {
            "/" => Some(self.landing),
            "/admin" => Some(self.admin),
            // The legal notice, the privacy policy and the terms of use, pages of their own.
            "/legal" => Some("legal.html"),
            "/privacy" => Some("privacy.html"),
            "/terms" => Some("terms.html"),
            // The research survey (desktop/renderer/survey).
            "/enquete" => Some("enquete.html"),
            _ => path.strip_prefix("/admin/").filter(|page| !page.is_empty()).map(|_| self.admin),
        };
        if let Some(name) = name {
            return serve_file(head, &self.dir.join(name));
        }
        // An app's address with a trailing slash (`/timer/`) is moved for good to the one without.
        if let Some(trimmed) = path.strip_suffix('/').filter(|trimmed| app_path(trimmed).is_some()) {
            let query = head.uri.query().filter(|query| !query.is_empty()).map(|query| format!("?{query}"));
            let to = format!("{trimmed}{}", query.unwrap_or_default());
            if head.method == "GET" || head.method == "HEAD" {
                return redirect(StatusCode::MOVED_PERMANENTLY, &to);
            }
            let mut res = empty(StatusCode::MOVED_PERMANENTLY);
            set(&mut res, header::LOCATION, &to);
            return res;
        }
        match app_path(path) {
            Some((language, page)) => self.page(head, language, &page, solve),
            None => self.directory(head),
        }
    }

    /// The app's address `path`: its page in its language (`pages/<language>/<path>[@<puzzle>[~<step>]].html`, stored
    /// compressed with Brotli and gzip), trying without the step, then without the puzzle; else the app's `index.html`, kept
    /// out of the index when only English has the page.
    fn page(&self, head: &Parts, language: &str, path: &str, solve: Option<(String, Value)>) -> Res {
        if head.method != "GET" && head.method != "HEAD" {
            return empty(StatusCode::METHOD_NOT_ALLOWED);
        }
        let query = query(head.uri.query().unwrap_or(""));
        let plain = |key: &str| query.get(key).filter(|v| !v.is_empty() && v.bytes().all(|c| c.is_ascii_alphanumeric()));
        let mut names = vec![path.to_owned()];
        if let Some(puzzle) = plain("puzzle") {
            names.insert(0, format!("{path}@{puzzle}"));
            if let Some(step) = plain("step") {
                names.insert(0, format!("{path}@{puzzle}~{step}"));
            }
        }
        // Brotli, else gzip, else gzip unpacked here: a link preview or a crawler without either reads the page too.
        let accepted = accepted(&head.headers);
        let extension = if accepted == "br" { "br" } else { "gz" };
        let file = |language: &str, name: &str| self.dir.join("pages").join(language).join(format!("{name}.html.{extension}"));
        for name in &names {
            let Ok(mut page) = File::open(file(language, name)) else { continue };
            let Ok(info) = page.metadata() else { break };
            let Ok(modified) = info.modified() else { break };
            let mut headers = HeaderMap::new();
            headers.insert(header::CONTENT_TYPE, HeaderValue::from_static("text/html; charset=utf-8"));
            headers.insert(header::VARY, HeaderValue::from_static("accept-encoding"));
            // Pages are revalidated (no-cache): an unchanged one answers 304, by its Last-Modified or this ETag.
            let nanoseconds = modified.duration_since(UNIX_EPOCH).unwrap_or_default().as_nanos();
            if let Ok(etag) = HeaderValue::from_str(&format!("\"{:x}-{nanoseconds:x}-{accepted}\"", info.len())) {
                headers.insert(header::ETAG, etag);
            }
            let content = if accepted.is_empty() {
                let mut text = Vec::new();
                if flate2::read::GzDecoder::new(&mut page).read_to_end(&mut text).is_err() {
                    break;
                }
                Content::Held(text.into())
            } else {
                headers.insert(header::CONTENT_ENCODING, HeaderValue::from_static(accepted));
                Content::File(page)
            };
            return serve(&head.headers, headers, modified, content).unwrap_or_else(|_| empty(StatusCode::NOT_FOUND));
        }
        let mut res = match solve.and_then(|(id, solve)| self.solve(head, &id, &solve)) {
            Some(res) => res,
            None => serve_file(head, &self.dir.join("index.html")),
        };
        // A language's address with no page but an English one (a case, written in English alone): the app for a person,
        // never indexed in the English page's place.
        if language != "en" && names.iter().any(|name| file("en", name).is_file()) {
            res.headers_mut().insert("x-robots-tag", HeaderValue::from_static("noindex"));
        }
        res
    }

    /// The app's page titled after a shared solve, "12.34 · 3×3 on Qbix", for the previews of its link.
    fn solve(&self, head: &Parts, id: &str, solve: &Value) -> Option<Res> {
        let index = std::fs::read_to_string(self.dir.join("index.html")).ok()?;
        let title = escape(&format!("{} on Qbix", solve_title(solve)));
        let by = escape(&format!("By {}", solve["username"].text()));
        // The previews want absolute addresses: the site's, served over https behind its proxy.
        let host = head.uri.host().unwrap_or_else(|| text(&head.headers, header::HOST));
        let (site, id) = (escape(&format!("https://{host}")), escape(id));
        let page = index.replacen(
            "<title>Qbix</title>",
            &format!(
                "<title>{title}</title><meta property=\"og:type\" content=\"website\" /><meta property=\"og:site_name\" content=\"Qbix\" />\
                <meta property=\"og:title\" content=\"{title}\" /><meta property=\"og:description\" content=\"{by}\" />\
                <meta property=\"og:url\" content=\"{site}/s/{id}\" /><meta property=\"og:image\" content=\"{site}/og.png\" />\
                <meta name=\"twitter:card\" content=\"summary_large_image\" />"
            ),
            1,
        );
        Some(held(StatusCode::OK, "text/html; charset=utf-8", page))
    }

    /// Any other address is a file of the build: `index.html` for a directory.
    fn directory(&self, head: &Parts) -> Res {
        if head.method != "GET" && head.method != "HEAD" {
            return method_not_allowed("GET,HEAD");
        }
        let path = head.uri.path();
        let Ok(decoded) = String::from_utf8(percent_decode(path.strip_prefix('/').unwrap_or(path))) else {
            return empty(StatusCode::NOT_FOUND);
        };
        let mut full = self.dir.clone();
        for part in decoded.split('/').filter(|part| !part.is_empty() && *part != ".") {
            if part == ".." || part.contains(['\\', '\0']) {
                return empty(StatusCode::NOT_FOUND);
            }
            full.push(part);
        }
        if full.is_dir() {
            if !path.ends_with('/') {
                let query = head.uri.query().filter(|query| !query.is_empty()).map(|query| format!("?{query}"));
                let mut res = empty(StatusCode::TEMPORARY_REDIRECT);
                set(&mut res, header::LOCATION, &format!("{path}/{}", query.unwrap_or_default()));
                return res;
            }
            full.push("index.html");
        }
        serve_file(head, &full)
    }
}

/// An address of the app: its language and its path under it, decoded (`algorithms/OLL 21`); none for any other address
/// or one naming anything outside the app's pages.
fn app_path(path: &str) -> Option<(&'static str, String)> {
    let rest = path.strip_prefix('/')?;
    let (first, after) = rest.split_once('/').unwrap_or(("", rest));
    let (language, rest) = match LANGUAGES.iter().find(|language| **language == first) {
        Some(language) => (*language, after),
        None => ("en", rest),
    };
    if !PAGES.contains(&rest.split('/').next()?) {
        return None;
    }
    let page = String::from_utf8(percent_decode(rest)).ok()?;
    let outside = |part: &str| matches!(part, "" | "." | "..") || part.contains(['\\', '\0']);
    (!page.split('/').any(outside)).then_some((language, page))
}

/// A shared solve in a few words: its time and its puzzle.
fn solve_title(solve: &Value) -> String {
    let (penalty, mut ms) = (solve["penalty"].text(), solve["time_ms"].as_i64().unwrap_or(0));
    let puzzle = crate::practice::puzzle_label(solve["puzzle_id"].text());
    // Fewest Moves reads its move count, Multi-Blind its cubes before its time.
    if let Some(moves) = solve["moves"].as_i64().filter(|_| penalty != "dnf") {
        return format!("{moves} moves · {puzzle} Fewest Moves");
    }
    if let Some(attempted) = solve["cubes_attempted"].as_i64() {
        return format!("{}/{attempted} · {puzzle} Multi-Blind", solve["cubes_solved"].as_i64().unwrap_or(0));
    }
    if penalty == "dnf" {
        return format!("DNF · {puzzle}");
    }
    if penalty == "+2" {
        ms += 2000;
    }
    let (minutes, hundredths) = (ms / 60_000, ms % 60_000 / 10);
    let (seconds, hundredths) = (hundredths / 100, hundredths % 100);
    let time = if minutes > 0 { format!("{minutes}:{seconds:02}.{hundredths:02}") } else { format!("{seconds}.{hundredths:02}") };
    format!("{time}{} · {puzzle}", if penalty == "+2" { "+" } else { "" })
}

/// br, else gzip, when the request's Accept-Encoding names it.
fn accepted(headers: &HeaderMap) -> &'static str {
    ["br", "gzip"].into_iter().find(|encoding| accepts(headers, encoding)).unwrap_or("")
}

/// A file, or its variant compressed ahead (`.br`, `.gz`) for a client that takes it.
fn serve_file(head: &Parts, path: &Path) -> Res {
    if head.method != "GET" && head.method != "HEAD" {
        return method_not_allowed("GET,HEAD");
    }
    let mut headers = HeaderMap::new();
    headers.insert(header::CONTENT_TYPE, HeaderValue::from_static(file_type(path)));
    headers.insert(header::VARY, HeaderValue::from_static("accept-encoding"));
    let mut served = path.to_owned();
    for (encoding, extension) in [("br", ".br"), ("gzip", ".gz")] {
        let mut packed = path.as_os_str().to_owned();
        packed.push(extension);
        if accepts(&head.headers, encoding) && Path::new(&packed).is_file() {
            headers.insert(header::CONTENT_ENCODING, HeaderValue::from_static(encoding));
            served = packed.into();
            break;
        }
    }
    let open = || {
        let info = std::fs::metadata(&served)?;
        if !info.is_file() {
            return Ok(empty(StatusCode::NOT_FOUND));
        }
        serve(&head.headers, headers, info.modified()?, Content::File(File::open(&served)?))
    };
    open().unwrap_or_else(|_: std::io::Error| empty(StatusCode::NOT_FOUND))
}

#[cfg(test)]
pub mod tests {
    use super::*;
    use crate::{
        db::tests::TempDir,
        http::tests::{bytes, request},
        value::json,
    };

    /// A site of these files, gzipped when their name says so.
    pub fn site(files: &[(&str, &str)]) -> &'static Site {
        let dir = Box::leak(Box::new(TempDir::new()));
        for (name, text) in files.iter().chain([&("index.html", "<head><title>Qbix</title></head>")]) {
            let path = dir.file(name);
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            let gzipped = name.ends_with(".gz");
            std::fs::write(path, if gzipped { crate::http::gzip(text.as_bytes()) } else { text.as_bytes().to_vec() }).unwrap();
        }
        Box::leak(Box::new(Site::open(dir.0.clone(), Db::open(&dir.file("cubix.db")).unwrap()).unwrap()))
    }

    pub async fn get(site: &'static Site, method: &str, path: &str, encoding: &str) -> Res {
        site.answer(request(method, path, &[("accept-encoding", encoding), ("host", "example.com")], "").head).await
    }

    #[tokio::test]
    async fn a_trailing_slash_is_moved_for_good() {
        let site = site(&[]);
        for (path, to) in [
            ("/timer/?puzzle=333", "/timer?puzzle=333"),
            ("/fr/algorithms/OLL%2021/", "/fr/algorithms/OLL%2021"),
            ("/fr/", ""),
            ("//evil.example/timer/", ""),
            ("/timer//", ""),
        ] {
            let res = get(site, "GET", path, "").await;
            assert_eq!((res.status() == 301, text(res.headers(), header::LOCATION)), (!to.is_empty(), to), "{path}");
        }
    }

    #[tokio::test]
    async fn pages_go_in_what_the_client_takes() {
        let site = site(&[("pages/en/timer.html.gz", "<h1>Timer</h1>"), ("pages/en/timer.html.br", "brotli")]);
        let packed = crate::http::gzip(b"<h1>Timer</h1>");
        for (encoding, body) in [("br, gzip", &b"brotli"[..]), ("gzip", &packed), ("", b"<h1>Timer</h1>")] {
            let mut res = get(site, "GET", "/timer", encoding).await;
            assert_eq!((res.status().as_u16(), &bytes(&mut res)[..]), (200, body), "{encoding}");
        }
        // A revisit with the page's ETag gets 304, without the page.
        let etag = text(get(site, "GET", "/timer", "gzip").await.headers(), header::ETAG).to_owned();
        let head = request("GET", "/timer", &[("accept-encoding", "gzip"), ("if-none-match", &etag)], "").head;
        let mut res = site.answer(head).await;
        assert_eq!((res.status().as_u16(), bytes(&mut res).len()), (304, 0));
    }

    #[tokio::test]
    async fn a_page_only_english_has_is_not_indexed_elsewhere() {
        let site = site(&[("pages/en/algorithms/OLL 21.html.gz", "case"), ("pages/fr/timer.html.gz", "chrono")]);
        for (path, robots) in [
            ("/fr/algorithms/OLL%2021", "noindex"),
            ("/de/algorithms/OLL%2021?puzzle=333", "noindex"),
            ("/algorithms/OLL%2021", ""),
            ("/fr/timer", ""),
            ("/fr/training", ""),
        ] {
            for method in ["GET", "HEAD"] {
                let res = get(site, method, path, "gzip").await;
                assert_eq!((res.status().as_u16(), text(res.headers(), "x-robots-tag")), (200, robots), "{method} {path}");
            }
        }
    }

    #[tokio::test]
    async fn a_shared_solve_has_its_own_page() {
        let site = site(&[]);
        let solve = r#"{"time_ms":12340,"penalty":"+2","puzzle_id":"333","username":"sam"}"#;
        let add = move |db: &rusqlite::Connection| {
            db.execute("INSERT INTO users(id,username) VALUES('u','sam')", [])?;
            Ok(db.execute("INSERT INTO shared_solves(id,user_id,solve_id,solve) VALUES('abcDEF1234','u',7,?)", [solve])?)
        };
        site.db.call(add).await.unwrap();
        let mut res = get(site, "GET", "/fr/s/abcDEF1234", "").await;
        let page = String::from_utf8(bytes(&mut res).to_vec()).unwrap();
        assert_eq!(res.status(), 200);
        assert!(page.contains(r#"<meta property="og:title" content="14.34+ · 3×3 on Qbix" />"#), "{page}");
        assert!(page.contains(r#"<meta property="og:url" content="https://example.com/s/abcDEF1234" />"#), "{page}");
    }

    #[test]
    fn a_shared_solve_is_told_in_a_few_words() {
        for (solve, title) in [
            (json!({"time_ms": 12340, "penalty": "+2", "puzzle_id": "333"}), "14.34+ · 3×3"),
            (json!({"time_ms": 65_050, "penalty": "none", "puzzle_id": "333"}), "1:05.05 · 3×3"),
            (json!({"time_ms": 9000, "penalty": "dnf", "puzzle_id": "333"}), "DNF · 3×3"),
            (json!({"time_ms": 9000, "penalty": "none", "puzzle_id": "333", "moves": 28}), "28 moves · 3×3 Fewest Moves"),
            (json!({"time_ms": 9000, "penalty": "none", "puzzle_id": "333", "cubes_solved": 3, "cubes_attempted": 4}), "3/4 · 3×3 Multi-Blind"),
        ] {
            assert_eq!(solve_title(&solve), title);
        }
    }
}
