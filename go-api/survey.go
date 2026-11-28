package main

// survey.go: the research survey (/enquete, desktop/renderer/survey): how learning algorithms by repeating them one
// at a time or by mixing them compares, during practice and a week later. Its answers are anonymous and kept apart
// from accounts and solves; anyone can read them back, as the study's open data.

import (
	"encoding/json"
	"net/http"
)

// surveyNumbers: each numeric answer and its bounds (times in seconds).
var surveyNumbers = []struct {
	key      string
	min, max float64
	integer  bool
}{
	{"level", 5, 300, false}, {"months", 0, 600, true}, {"hours", 0, 80, false},
	{"s1", 0.3, 30, false}, {"s2", 0.3, 30, false}, {"s3", 0.3, 30, false},
	{"e1", 0, 200, true}, {"e2", 0, 200, true}, {"e3", 0, 200, true},
	{"predicted", 0.3, 30, false}, {"confidence", 1, 7, true},
	{"retention", 0.3, 30, false}, {"retentionErrors", 0, 200, true}, {"transfer", 0.3, 60, false},
	{"difficulty", 1, 7, true},
}

// surveyAnswers: the answers of a body, checked; only the known ones are kept.
func surveyAnswers(body any) (M, error) {
	out := M{}
	for _, n := range surveyNumbers {
		v, ok := asFloat(idx(body, n.key))
		if !ok || v < n.min || v > n.max || (n.integer && v != float64(int64(v))) {
			return nil, validation()
		}
		out[n.key] = v
	}
	enums := map[string][]string{"group": {"repeat", "mix"}, "method": {"cfop", "roux", "zz", "other"}, "preference": {"repeat", "mix", "none"}}
	for key, allowed := range enums {
		s, err := apiEnumString(body, key, allowed...)
		if err != nil {
			return nil, err
		}
		out[key] = s
	}
	revised, ok := asBool(idx(body, "revised"))
	if !ok {
		return nil, validation()
	}
	out["revised"] = revised
	comment, err := apiString(body, "comment", 0, 1000)
	if err != nil {
		return nil, err
	}
	out["comment"] = comment
	return out, nil
}

// survey: `POST /api/survey` keeps one participant's answers; `GET /api/survey` gives them all back.
func survey(state *AppState, r *http.Request, method string, body any) (any, error) {
	if method == http.MethodGet {
		return dbRead(state.db, func(db *Conn) (any, error) {
			rows, err := dbAll(db, "SELECT id, source, answers, created_at createdAt FROM survey_responses ORDER BY id")
			if err != nil {
				return nil, err
			}
			for _, row := range rows {
				var answers any
				if json.Unmarshal([]byte(str(row["answers"])), &answers) == nil {
					row["answers"] = answers
				}
			}
			return M{"responses": rows}, nil
		})
	}
	source, err := apiEnumString(body, "source", "form", "simulation")
	if err != nil {
		return nil, err
	}
	answers, err := surveyAnswers(body)
	if err != nil {
		return nil, err
	}
	// ponytail: a cap per address over 15 minutes, a classroom behind one address included; a token if spam ever comes.
	if err := apiLimited(state, "survey:"+trafficKey(state.traffic.ip(peerIP(r), r.Header)).String(), 120); err != nil {
		return nil, err
	}
	text, _ := json.Marshal(answers)
	return dbCall(state.db, func(db *Conn) (any, error) {
		if _, err := db.Exec("INSERT INTO survey_responses (source, answers) VALUES (?, ?)", source, string(text)); err != nil {
			return nil, err
		}
		return M{"ok": true, "id": db.LastInsertRowid()}, nil
	})
}
