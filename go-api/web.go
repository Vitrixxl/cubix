package main

// The web application built by `desktop/web.ts`.
// Only files that exist are served, the administration's pages (`/admin`, `/admin/…`) and the app's: each of its
// addresses, under the prefix of its language but English's (`/fr/timer`), is its page written ahead of time
// (`desktop/prerender.tsx`) when it has one, else the single-page app's `index.html`. The site's root is the landing
// page (`landing.html`): the app lives under its own paths, `/timer` first.

import (
	"bytes"
	"compress/gzip"
	"fmt"
	"html"
	"io"
	"mime"
	"net/http"
	"os"
	"path/filepath"
	"slices"
	"strings"
	"unicode/utf8"
)

// webPages: the first segment of every address of the app (`src/client/lib/route.ts`).
var webPages = []string{
	"login", "onboarding", "timer", "algorithms", "training", "duel", "learn", "coaching", "community",
	"tournaments", "match", "daily", "wca", "profile", "solve", "s",
}

// webLanguages: the languages whose pages live under their prefix; English's are at the root.
var webLanguages = []string{"fr", "es", "it", "de"}

// webDirectory: `CUBIX_WEB_DIR`, else `dist/web` next to the working directory when it has been built.
func webDirectory() (string, bool) {
	dir, ok := os.LookupEnv("CUBIX_WEB_DIR")
	if !ok {
		dir = "dist/web"
	}
	info, err := os.Stat(filepath.Join(dir, "index.html"))
	return dir, err == nil && info.Mode().IsRegular()
}

func isFile(path string) bool {
	info, err := os.Stat(path)
	return err == nil && info.Mode().IsRegular()
}

func webRouter(dir string, db *Db) http.Handler {
	// A build from before the landing page keeps the app at the root.
	landing := "index.html"
	if isFile(filepath.Join(dir, "landing.html")) {
		landing = "landing.html"
	}
	// The administration's page: the app's without its chunks loaded ahead (`desktop/web.ts`); a build from before it, the app's.
	admin := "index.html"
	if isFile(filepath.Join(dir, "admin.html")) {
		admin = "admin.html"
	}
	files := map[string]string{
		"/":      landing,
		"/admin": admin,
		// The legal notice, the privacy policy and the terms of use, pages of their own.
		"/legal":   "legal.html",
		"/privacy": "privacy.html",
		"/terms":   "terms.html",
		// The research survey (desktop/renderer/survey).
		"/enquete": "enquete.html",
	}
	return http.HandlerFunc(func(w http.ResponseWriter, r *http.Request) {
		webCache(w, r)
		path := r.URL.EscapedPath()
		if file, ok := files[path]; ok {
			webServeFile(w, r, filepath.Join(dir, file))
			return
		}
		if page, ok := strings.CutPrefix(path, "/admin/"); ok && page != "" {
			webServeFile(w, r, filepath.Join(dir, admin))
			return
		}
		// An app's address with a trailing slash (`/timer/`) is moved for good to the one without.
		if trimmed, ok := strings.CutSuffix(path, "/"); ok && trimmed != "" {
			if _, _, ok := webAppPath(trimmed); ok {
				if r.URL.RawQuery != "" {
					trimmed += "?" + r.URL.RawQuery
				}
				http.Redirect(w, r, trimmed, http.StatusMovedPermanently)
				return
			}
		}
		webPage(dir, db, w, r)
	})
}

// webAppPath: an address of the app: its language and its path under it, decoded (`algorithms/OLL 21`); none for any
// other address or one naming anything outside the app's pages.
func webAppPath(path string) (string, string, bool) {
	rest, ok := strings.CutPrefix(path, "/")
	if !ok {
		return "", "", false
	}
	language := "en"
	if first, after, ok := strings.Cut(rest, "/"); ok && slices.Contains(webLanguages, first) {
		language = first
		rest = after
	}
	first, _, _ := strings.Cut(rest, "/")
	if !slices.Contains(webPages, first) {
		return "", "", false
	}
	decoded := percentDecode(rest)
	if !utf8.Valid(decoded) {
		return "", "", false
	}
	for _, part := range strings.Split(string(decoded), "/") {
		if part == "" || part == "." || part == ".." || strings.ContainsAny(part, "\\\x00") {
			return "", "", false
		}
	}
	return language, string(decoded), true
}

// webPage: the app's address `path`: its page in its language (`pages/<language>/<path>[@<puzzle>[~<step>]].html`,
// stored compressed with Brotli and gzip), trying without the step, then without the puzzle; else the app's
// `index.html`, kept out of the index when only English has the page. Any other address is a file of the build.
func webPage(dir string, db *Db, w http.ResponseWriter, r *http.Request) {
	language, path, ok := webAppPath(r.URL.EscapedPath())
	if !ok {
		webServeDir(w, r, dir)
		return
	}
	if r.Method != "GET" && r.Method != "HEAD" {
		w.WriteHeader(http.StatusMethodNotAllowed)
		return
	}
	query := parseQuery(r.URL.RawQuery)
	plain := func(key string) (string, bool) {
		v, ok := query[key]
		if !ok || v == "" {
			return "", false
		}
		for i := 0; i < len(v); i++ {
			c := v[i]
			if !('a' <= c && c <= 'z' || 'A' <= c && c <= 'Z' || '0' <= c && c <= '9') {
				return "", false
			}
		}
		return v, true
	}
	var names []string
	if puzzle, ok := plain("puzzle"); ok {
		if step, ok := plain("step"); ok {
			names = append(names, path+"@"+puzzle+"~"+step)
		}
		names = append(names, path+"@"+puzzle)
	}
	names = append(names, path)
	// Brotli, else gzip, else gzip unpacked here: a link preview or a crawler without either reads the page too.
	accepted := webAccepted(r)
	extension := ".gz"
	if accepted == "br" {
		extension = ".br"
	}
	for _, name := range names {
		file, err := os.Open(filepath.Join(dir, "pages", language, name+".html"+extension))
		if err != nil {
			continue
		}
		defer file.Close()
		info, err := file.Stat()
		if err != nil {
			break
		}
		var page io.ReadSeeker = file
		h := w.Header()
		h.Set("Content-Type", "text/html; charset=utf-8")
		h.Set("Vary", "accept-encoding")
		if accepted == "" {
			unpacked, err := gzip.NewReader(file)
			if err != nil {
				break
			}
			text, err := io.ReadAll(unpacked)
			if err != nil {
				break
			}
			page = bytes.NewReader(text)
		} else {
			h.Set("Content-Encoding", accepted)
		}
		// Pages are revalidated (no-cache): an unchanged one answers 304, by its Last-Modified or this ETag.
		h.Set("ETag", fmt.Sprintf(`"%x-%x-%s"`, info.Size(), info.ModTime().UnixNano(), accepted))
		http.ServeContent(w, r, "", info.ModTime(), page)
		return
	}
	// A language's address with no page but an English one (a case, written in English alone): the app for a person,
	// never indexed in the English page's place.
	if language != "en" && slices.ContainsFunc(names, func(name string) bool {
		return isFile(filepath.Join(dir, "pages", "en", name+".html"+extension))
	}) {
		w.Header().Set("X-Robots-Tag", "noindex")
	}
	if webSharedPage(dir, db, path, w, r) {
		return
	}
	webServeFile(w, r, filepath.Join(dir, "index.html"))
}

// webSharedPage: a shared solve's address (`s/<id>`, `solve/<token>` for the links made before) gets the app's page
// titled after it, "12.345 · 3×3 on Qbix", for the previews of its link; false for any other address or an unknown solve.
func webSharedPage(dir string, db *Db, path string, w http.ResponseWriter, r *http.Request) bool {
	page, id, _ := strings.Cut(path, "/")
	if db == nil || page != "s" && page != "solve" || id == "" || strings.Contains(id, "/") {
		return false
	}
	solve, err := dbRead(db, func(c *Conn) (any, error) { return sharedSolve(c, id) })
	if err != nil {
		return false
	}
	index, err := os.ReadFile(filepath.Join(dir, "index.html"))
	if err != nil {
		return false
	}
	ms, _ := asInt(idx(solve, "time_ms"))
	time := "DNF"
	if penalty := str(idx(solve, "penalty")); penalty != "dnf" {
		if penalty == "+2" {
			ms += 2000
		}
		ms = ms / 10 * 10
		time = fmt.Sprintf("%.2f", float64(ms)/1000)
		if minutes := ms / 60000; minutes > 0 {
			time = fmt.Sprintf("%d:%05.2f", minutes, float64(ms%60000)/1000)
		}
		if penalty == "+2" {
			time += "+"
		}
	}
	// Fewest Moves reads its move count, Multi-Blind its cubes before its time.
	puzzle, _ := practicePuzzle(str(idx(solve, "puzzle_id")))
	label := str(idx(puzzle, "label"))
	if moves, ok := asInt(idx(solve, "moves")); ok && str(idx(solve, "penalty")) != "dnf" {
		time, label = fmt.Sprintf("%d moves", moves), label+" Fewest Moves"
	} else if attempted, ok := asInt(idx(solve, "cubes_attempted")); ok {
		solved, _ := asInt(idx(solve, "cubes_solved"))
		time, label = fmt.Sprintf("%d/%d", solved, attempted), label+" Multi-Blind"
	}
	title := html.EscapeString(time + " · " + label + " on Qbix")
	by := html.EscapeString("By " + str(idx(solve, "username")))
	// The previews want absolute addresses: the site's, served over https behind its proxy.
	site := html.EscapeString("https://" + r.Host)
	head := `<title>` + title + `</title><meta property="og:type" content="website" /><meta property="og:site_name" content="Qbix" />` +
		`<meta property="og:title" content="` + title + `" /><meta property="og:description" content="` + by + `" />` +
		`<meta property="og:url" content="` + site + `/s/` + html.EscapeString(id) + `" /><meta property="og:image" content="` + site + `/og.png" />` +
		`<meta name="twitter:card" content="summary_large_image" />`
	w.Header().Set("Content-Type", "text/html; charset=utf-8")
	w.WriteHeader(200)
	if r.Method != "HEAD" {
		_, _ = w.Write([]byte(strings.Replace(string(index), "<title>Qbix</title>", head, 1)))
	}
	return true
}

// webAccepted: br, else gzip, when the request's Accept-Encoding names it.
func webAccepted(r *http.Request) string {
	for _, encoding := range []string{"br", "gzip"} {
		if webAccepts(r, encoding) {
			return encoding
		}
	}
	return ""
}

// webAccepts: whether the request's Accept-Encoding names `encoding`.
func webAccepts(r *http.Request, encoding string) bool {
	for _, a := range strings.Split(headerText(r, "Accept-Encoding"), ",") {
		name, _, _ := strings.Cut(a, ";")
		if strings.TrimSpace(name) == encoding {
			return true
		}
	}
	return false
}

// webServeDir is tower-http's ServeDir: the request's path under `dir`, `index.html` for a directory.
func webServeDir(w http.ResponseWriter, r *http.Request, dir string) {
	if r.Method != "GET" && r.Method != "HEAD" {
		w.Header().Set("Allow", "GET,HEAD")
		w.WriteHeader(http.StatusMethodNotAllowed)
		return
	}
	decoded := percentDecode(strings.TrimPrefix(r.URL.EscapedPath(), "/"))
	if !utf8.Valid(decoded) {
		w.WriteHeader(http.StatusNotFound)
		return
	}
	full := dir
	for _, part := range strings.Split(string(decoded), "/") {
		switch {
		case part == "" || part == ".":
		case part == ".." || strings.ContainsAny(part, "\\\x00") || filepath.IsAbs(part):
			w.WriteHeader(http.StatusNotFound)
			return
		default:
			full = filepath.Join(full, part)
		}
	}
	if info, err := os.Stat(full); err == nil && info.IsDir() {
		if !strings.HasSuffix(r.URL.EscapedPath(), "/") {
			location := r.URL.EscapedPath() + "/"
			if r.URL.RawQuery != "" {
				location += "?" + r.URL.RawQuery
			}
			w.Header().Set("Location", location)
			w.WriteHeader(http.StatusTemporaryRedirect)
			return
		}
		full = filepath.Join(full, "index.html")
	}
	webServeFile(w, r, full)
}

// webServeFile is tower-http's ServeFile with precompressed br and gzip variants.
func webServeFile(w http.ResponseWriter, r *http.Request, path string) {
	if r.Method != "GET" && r.Method != "HEAD" {
		w.Header().Set("Allow", "GET,HEAD")
		w.WriteHeader(http.StatusMethodNotAllowed)
		return
	}
	served := path
	encoding := webAccepted(r)
	if encoding != "" {
		extension := ".gz"
		if encoding == "br" {
			extension = ".br"
		}
		if isFile(path + extension) {
			served = path + extension
		} else if encoding == "br" && strings.Contains(headerText(r, "Accept-Encoding"), "gzip") && isFile(path+".gz") {
			served, encoding = path+".gz", "gzip"
		} else {
			encoding = ""
		}
	}
	file, err := os.Open(served)
	if err != nil {
		w.WriteHeader(http.StatusNotFound)
		return
	}
	defer file.Close()
	info, err := file.Stat()
	if err != nil || !info.Mode().IsRegular() {
		w.WriteHeader(http.StatusNotFound)
		return
	}
	kind := mime.TypeByExtension(filepath.Ext(path))
	// The landing page's Android app (download/qbix.apk): the type a phone installs, unknown to the image's tables.
	if filepath.Ext(path) == ".apk" {
		kind = "application/vnd.android.package-archive"
	}
	if kind == "" {
		kind = "application/octet-stream"
	}
	h := w.Header()
	h.Set("Content-Type", kind)
	h.Set("Vary", "accept-encoding")
	if encoding != "" {
		h.Set("Content-Encoding", encoding)
	}
	http.ServeContent(w, r, "", info.ModTime(), file)
}

// webCache: bundles and the phone app's files carry a content hash, vendor modules their version in the path.
func webCache(w http.ResponseWriter, r *http.Request) {
	path := r.URL.EscapedPath()
	immutable := false
	for _, prefix := range []string{"/build/", "/vendor/", "/phone/_expo/static/", "/phone/assets/"} {
		immutable = immutable || strings.HasPrefix(path, prefix)
	}
	onHeader(w, func(h http.Header, status int) {
		if status >= 200 && status < 300 || status == http.StatusNotModified {
			if immutable {
				h.Set("Cache-Control", "public, max-age=31536000, immutable")
			} else {
				h.Set("Cache-Control", "no-cache")
			}
		}
		h.Set("X-Content-Type-Options", "nosniff")
	})
}
