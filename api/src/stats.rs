use crate::value::{Value, json};
use std::collections::VecDeque;

/// The time a solve counts for: none for a DNF, two more seconds for +2.
pub fn effective_ms(ms: f64, penalty: &str) -> Option<f64> {
    match penalty {
        "dnf" => None,
        "+2" => Some(ms + 2000.),
        _ => Some(ms),
    }
}

/// `effective_ms` over the `time_ms` and `penalty` columns of a solve, in SQL.
pub const EFFECTIVE_MS_SQL: &str = "CASE WHEN penalty='dnf' THEN NULL ELSE time_ms+CASE WHEN penalty='+2' THEN 2000 ELSE 0 END END";

pub fn effective(solve: &Value) -> Option<f64> {
    effective_ms(solve["time_ms"].as_f64().unwrap_or(0.), solve["penalty"].text())
}

/// The average of `times` without its best and its worst; none with two DNFs.
pub fn average(times: &[Option<f64>]) -> Option<f64> {
    if times.len() < 3 || times.iter().filter(|v| v.is_none()).count() > 1 {
        return None;
    }
    let mut sorted: Vec<f64> = times.iter().map(|n| n.unwrap_or(f64::INFINITY)).collect();
    sorted.sort_by(f64::total_cmp);
    Some(sorted[1..sorted.len() - 1].iter().fold(0., |sum, v| sum + v) / (sorted.len() - 2) as f64)
}

/// `average` of the last `n` times at each of them, in one pass: `lows` and `highs` hold the times that may still become
/// the window's best and worst, with their places.
fn rolling(times: &[Option<f64>], n: usize) -> Vec<Option<f64>> {
    let (mut lows, mut highs) = (VecDeque::<(usize, f64)>::new(), VecDeque::<(usize, f64)>::new());
    let (mut sum, mut dnfs) = (0., 0);
    let mut result = Vec::with_capacity(times.len());
    for (i, &time) in times.iter().enumerate() {
        if i >= n {
            match times[i - n] {
                Some(old) => sum -= old,
                None => dnfs -= 1,
            }
            for queue in [&mut lows, &mut highs] {
                while queue.front().is_some_and(|first| first.0 <= i - n) {
                    queue.pop_front();
                }
            }
        }
        match time {
            Some(time) => {
                sum += time;
                while lows.back().is_some_and(|last| last.1 >= time) {
                    lows.pop_back();
                }
                while highs.back().is_some_and(|last| last.1 <= time) {
                    highs.pop_back();
                }
                lows.push_back((i, time));
                highs.push_back((i, time));
            }
            None => dnfs += 1,
        }
        result.push(match (lows.front(), highs.front()) {
            (Some(low), Some(high)) if i + 1 >= n && dnfs <= 1 => {
                let middle = sum - low.1 - if dnfs == 0 { high.1 } else { 0. };
                Some(middle / (n - 2) as f64)
            }
            _ => None,
        });
    }
    result
}

fn minimum(values: &[Option<f64>]) -> Option<f64> {
    values.iter().flatten().copied().reduce(f64::min)
}

/// A case's solves, oldest first, with its best and its averages after each.
pub fn history(case_id: &str, solves: &[Value]) -> Value {
    let times: Vec<_> = solves.iter().map(effective).collect();
    let (ao5, ao12) = (rolling(&times, 5), rolling(&times, 12));
    let mut best: Option<f64> = None;
    let entry = |(s, time): (&Value, &Option<f64>)| {
        best = [best, *time].into_iter().flatten().reduce(f64::min);
        json!({"id": s["id"], "time": time, "timeMs": s["time_ms"], "penalty": s["penalty"], "comment": s["comment"], "at": s["created_at"], "best": best, "sessionId": s["session_id"]})
    };
    let entries: Vec<_> = solves.iter().zip(&times).map(entry).collect();
    let last_at = solves.last().map(|s| &s["created_at"]);
    json!({"summary": summary_of(case_id, last_at.into(), &times, &ao5, &ao12), "history": entries, "ao5": ao5, "ao12": ao12})
}

/// A case's summary from its effective times, oldest first, the last made at `last_at`.
pub fn summary(case_id: &str, times: &[Option<f64>], last_at: &str) -> Value {
    summary_of(case_id, last_at.into(), times, &rolling(times, 5), &rolling(times, 12))
}

fn summary_of(case_id: &str, last_at: Value, times: &[Option<f64>], ao5: &[Option<f64>], ao12: &[Option<f64>]) -> Value {
    let done: Vec<f64> = times.iter().flatten().copied().collect();
    let mean = (!done.is_empty()).then(|| done.iter().fold(0., |sum, v| sum + v) / done.len() as f64);
    let last = |values: &[Option<f64>]| values.last().copied().flatten();
    json!({
        "caseId": case_id, "count": times.len(), "best": minimum(times), "worst": done.iter().copied().reduce(f64::max), "mean": mean,
        "ao5": last(ao5), "ao12": last(ao12), "bestAo5": minimum(ao5), "bestAo12": minimum(ao12),
        "last": last(times), "lastAt": last_at,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rolling_matches_sorted_windows() {
        let times: Vec<_> = (0..2000).map(|i| (i % 17 >= 2).then_some(f64::from((i * 7919) % 100) * 123.)).collect();
        for size in [3, 5, 12, 100] {
            let expected: Vec<_> = (0..times.len()).map(|i| if i + 1 < size { None } else { average(&times[i + 1 - size..=i]) }).collect();
            assert_eq!(rolling(&times, size), expected);
        }
        let row = |time: &Option<f64>| json!({"time_ms": time.unwrap_or(1000.), "penalty": if time.is_none() { "dnf" } else { "none" }, "created_at": "2026-01-01"});
        let rows: Vec<_> = times.iter().map(row).collect();
        assert_eq!(summary("case", &times, "2026-01-01"), history("case", &rows)["summary"]);
    }

    #[test]
    fn dnf_and_trimming() {
        assert_eq!(average(&[Some(1000.), Some(2000.), Some(3000.), Some(4000.), None]), Some(3000.));
        assert_eq!(average(&[Some(1000.), Some(2000.), Some(3000.), None, None]), None);
        assert_eq!(effective(&json!({"time_ms": 1000, "penalty": "+2"})), Some(3000.));
        assert!(history("empty", &[])["summary"]["lastAt"].is_null());
    }
}
