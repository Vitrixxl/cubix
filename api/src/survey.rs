//! The research survey (/enquete, desktop/renderer/survey): how learning algorithms by repeating them one at a time or by
//! mixing them compares, during practice and a week later. Its answers are anonymous and kept apart from accounts and
//! solves; anyone can read them back, as the study's open data.

use crate::{
    AppState,
    api::{choice, string},
    db::{all, exec},
    error::{ApiError, Result},
    value::{Map, Value, json, parse},
};
use rusqlite::params;

/// Each numeric answer, its bounds and whether it is whole (times in seconds).
const NUMBERS: [(&str, f64, f64, bool); 15] = [
    ("level", 5., 300., false),
    ("months", 0., 600., true),
    ("hours", 0., 80., false),
    ("s1", 0.3, 30., false),
    ("s2", 0.3, 30., false),
    ("s3", 0.3, 30., false),
    ("e1", 0., 200., true),
    ("e2", 0., 200., true),
    ("e3", 0., 200., true),
    ("predicted", 0.3, 30., false),
    ("confidence", 1., 7., true),
    ("retention", 0.3, 30., false),
    ("retentionErrors", 0., 200., true),
    ("transfer", 0.3, 60., false),
    ("difficulty", 1., 7., true),
];

/// The answers of a body, checked; only the known ones are kept.
fn answers(body: &Value) -> Result<Value> {
    let mut out = Map::new();
    for (key, min, max, whole) in NUMBERS {
        let v = body[key].as_f64().filter(|v| (min..=max).contains(v) && (!whole || v.fract() == 0.));
        out.insert(key, v.ok_or_else(ApiError::validation)?);
    }
    out.insert("group", choice(body, "group", &["repeat", "mix"])?);
    out.insert("method", choice(body, "method", &["cfop", "roux", "zz", "other"])?);
    out.insert("preference", choice(body, "preference", &["repeat", "mix", "none"])?);
    out.insert("revised", body["revised"].as_bool().ok_or_else(ApiError::validation)?);
    out.insert("comment", string(body, "comment", 0, 1000)?);
    Ok(out.into())
}

/// `GET /api/survey` gives every answer back.
pub async fn read(state: &'static AppState) -> Result<Value> {
    let read = |db: &rusqlite::Connection| {
        let mut rows = all(db, "SELECT id, source, answers, created_at createdAt FROM survey_responses ORDER BY id", [])?;
        for row in &mut rows {
            if let Some(answers) = parse(row["answers"].text().as_bytes()) {
                row["answers"] = answers;
            }
        }
        Ok(Value::from(Map::from_iter([("responses", rows)])))
    };
    state.db.read(read).await
}

/// `POST /api/survey` keeps one participant's answers.
pub async fn save(state: &'static AppState, client: &str, body: &Value) -> Result<Value> {
    let source = choice(body, "source", &["form", "simulation"])?.to_owned();
    let answers = answers(body)?.to_string();
    // ponytail: a cap per address over 15 minutes, a classroom behind one address included; a token if spam ever comes.
    state.attempts.count(format!("survey:{client}"), 120)?;
    let save = move |db: &rusqlite::Connection| {
        exec(db, "INSERT INTO survey_responses (source, answers) VALUES (?, ?)", params![source, answers])?;
        Ok(json!({"ok": true, "id": db.last_insert_rowid()}))
    };
    state.db.call(save).await
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn answers_are_checked() {
        let body = json!({"level": 18.5, "months": 24., "hours": 5., "s1": 4.1, "s2": 3.2, "s3": 2.6, "e1": 6., "e2": 3., "e3": 1.,
            "predicted": 2.5, "confidence": 6., "retention": 3.1, "retentionErrors": 2., "transfer": 3.4, "difficulty": 3.,
            "group": "mix", "method": "cfop", "preference": "none", "revised": false, "comment": "", "extra": "dropped"});
        let kept = answers(&body).unwrap();
        assert!(kept["group"] == "mix" && kept["s3"].as_f64() == Some(2.6) && kept["extra"].is_null());
        for (key, bad) in [("months", json!(2.5)), ("confidence", json!(8.)), ("s1", json!(0.)), ("group", json!("both")), ("revised", json!("no"))] {
            let mut broken = body.clone();
            broken[key] = bad;
            assert!(answers(&broken).is_err(), "{key}");
        }
    }
}
