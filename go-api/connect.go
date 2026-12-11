package main

// The native app's sign-in (native/): the app has no web view, so it sends the person to a page of its own in their
// browser, `/connect`, which is not part of the web app. The app asks `auth/app/start` for a code and opens
// `/connect?code=…`; the page signs in with Google, the WCA or (dev servers) a username, then hands the session it got
// to the code (`auth/app/approve`); the app, asking `auth/app/finish` meanwhile, receives it once. The code is 256
// random bits only the app and the page it opened know, and lasts ten minutes.

import (
	_ "embed"
	"net/http"
	"strings"
	"sync"
	"time"
)

//go:embed connect.html
var connectHTML []byte

const appAuthLife = 10 * time.Minute

type appSignIn struct {
	auth M
	at   time.Time
}

// ponytail: kept in memory, a restart drops the sign-ins under way (they start again); a table if the API ever runs twice.
var appAuth = struct {
	sync.Mutex
	pending map[string]appSignIn
}{pending: map[string]appSignIn{}}

// appAuthTake: the sign-in `code` names, if it has not expired; called with the lock held.
func appAuthTake(code string) (appSignIn, bool) {
	for k, p := range appAuth.pending {
		if time.Since(p.at) > appAuthLife {
			delete(appAuth.pending, k)
		}
	}
	p, ok := appAuth.pending[code]
	return p, ok
}

func appAuthExpired() error { return apiErr(400, "This sign-in expired. Start again from the app.") }

// appAuthStart: a code for the app to open `/connect` with.
func appAuthStart(state *AppState, ip string) (any, error) {
	if err := apiLimited(state, "app@"+ip, 30); err != nil {
		return nil, err
	}
	code := accountsRandomToken()
	appAuth.Lock()
	appAuthTake("")
	appAuth.pending[code] = appSignIn{at: time.Now()}
	appAuth.Unlock()
	return M{"code": code}, nil
}

// appAuthApprove: the page signed in; the session it holds (`token`) is left under the code for the app.
func appAuthApprove(state *AppState, token string, body any) (any, error) {
	code, err := apiString(body, "code", 16, 128)
	if err != nil {
		return nil, err
	}
	user, err := dbCall(state.db, func(db *Conn) (M, error) { return accountsSignedIn(db, token) })
	if err != nil {
		return nil, err
	}
	appAuth.Lock()
	defer appAuth.Unlock()
	p, ok := appAuthTake(code)
	if !ok || p.auth != nil {
		return nil, appAuthExpired()
	}
	p.auth = M{"token": strings.TrimPrefix(token, "Bearer "), "user": accountsPublic(user)}
	appAuth.pending[code] = p
	return M{"ok": true}, nil
}

// appAuthFinish: the session the page left, once; `pending` until then.
func appAuthFinish(body any) (any, error) {
	code, err := apiString(body, "code", 16, 128)
	if err != nil {
		return nil, err
	}
	appAuth.Lock()
	defer appAuth.Unlock()
	p, ok := appAuthTake(code)
	if !ok {
		return nil, appAuthExpired()
	}
	if p.auth == nil {
		return M{"pending": true}, nil
	}
	delete(appAuth.pending, code)
	return p.auth, nil
}

// connectPage: the sign-in page itself, never cached, never framed, its address (which carries the code) kept from
// the sites it links to.
func connectPage(_ *AppState, w http.ResponseWriter, _ *http.Request) {
	h := w.Header()
	h.Set("Content-Type", "text/html; charset=utf-8")
	h.Set("Cache-Control", "no-store")
	h.Set("Referrer-Policy", "no-referrer")
	_, _ = w.Write(connectHTML)
}
