package main

import (
	"path/filepath"
	"testing"
)

func TestAppSignIn(t *testing.T) {
	t.Setenv("CUBIX_DEV_LOGIN", "1")
	db, err := dbOpen(filepath.Join(t.TempDir(), "cubix.db"))
	if err != nil {
		t.Fatal(err)
	}
	state := &AppState{db: db, attempts: map[string]*attempt{}}
	started, err := appAuthStart(state, "ip")
	if err != nil {
		t.Fatal(err)
	}
	code := M{"code": str(idx(started, "code"))}
	// Nothing until the page has signed in.
	if waiting, err := appAuthFinish(code); err != nil || idx(waiting, "pending") != true {
		t.Fatal(waiting, err)
	}
	// A page that is not signed in approves nothing.
	if _, err := appAuthApprove(state, "Bearer nobody", code); err == nil {
		t.Fatal("approved without a session")
	}
	session, err := dbCall(db, func(db *Conn) (M, error) { return accountsOpen(db, "username=? COLLATE NOCASE", "dev", "dev", "") })
	if err != nil {
		t.Fatal(err)
	}
	token := str(session["token"])
	if _, err := appAuthApprove(state, "Bearer "+token, code); err != nil {
		t.Fatal(err)
	}
	// The app receives the session once, the code is spent after.
	auth, err := appAuthFinish(code)
	if err != nil || str(idx(auth, "token")) != token || str(idx(idx(auth, "user"), "username")) != "dev" {
		t.Fatal(auth, err)
	}
	if _, err := appAuthFinish(code); err == nil {
		t.Fatal("the code opened twice")
	}
	if _, err := appAuthApprove(state, "Bearer "+token, code); err == nil {
		t.Fatal("a spent code approved")
	}
}
