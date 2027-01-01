//! What is chosen to train (the cases, their order, the time each has, the daily training, the modules made here) is the
//! same on every device of an account. Each choice is an entry of the account (`Store::journey`), which goes up when it is
//! made here and comes down when it was made elsewhere. What a device did while it was off the network is kept: a choice is
//! compared with the one last agreed on, and only what changed since is told or taken.
use crate::modules::{Module, Training};
use crate::store::{Settings, Store};
use serde::{Deserialize, Serialize, de::DeserializeOwned};
use serde_json::{Value, json};
use std::collections::{BTreeMap, BTreeSet};

/// What comes before a choice's name among the account's entries.
const ENTRY: &str = "choice:";

/// The choices this device and the account last had alike, by name.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Agreed {
    /// The account's id: with another one, nothing is agreed on yet.
    pub account: String,
    pub values: BTreeMap<String, Value>,
}

/// Whether a preference is a choice of training, not where a page was left.
fn shared(key: &str) -> bool { (key.starts_with("training.") && key != "training.kind") || key.starts_with("daily.") || key == "catchup.times" || key == "algs.puzzle" || key.starts_with("algs.method.") }

/// Every choice as it stands here; one never made is left out.
fn here(s: &Settings) -> BTreeMap<String, Value> {
    let mut all: BTreeMap<String, Value> = s.prefs.iter().filter(|(k, _)| shared(k)).map(|(k, v)| (k.clone(), json!(v))).collect();
    if s.training_order != "random" { all.insert("order".into(), json!(s.training_order)); }
    if let Some(cases) = s.training_cases.get("picked").filter(|c| !c.is_empty()) { all.insert("picked".into(), json!(cases)); }
    for m in &s.modules { all.insert(format!("module:{}", m.id), json!(m)); }
    for t in &s.trainings { all.insert(format!("made:{}", t.id), json!(t)); }
    all
}

/// The choice `key` takes `value`, null when it is no longer made; one this version cannot read stays as it is.
fn take(s: &mut Settings, key: &str, value: &Value) {
    fn row<T: DeserializeOwned>(list: &mut Vec<T>, is: impl Fn(&T) -> bool, value: &Value) {
        if value.is_null() { return list.retain(|x| !is(x)) }
        let Ok(new) = T::deserialize(value) else { return };
        if !is(&new) { return }
        match list.iter_mut().find(|x| is(x)) { Some(x) => *x = new, None => list.push(new) }
    }
    if let Some(id) = key.strip_prefix("module:") {
        row(&mut s.modules, |m: &Module| m.id == id, value)
    } else if let Some(id) = key.strip_prefix("made:") {
        row(&mut s.trainings, |t: &Training| t.id == id, value)
    } else if key == "order" {
        s.training_order = value.as_str().unwrap_or("random").into()
    } else if key == "picked" {
        if let Ok(cases) = Option::<Vec<String>>::deserialize(value) { s.training_cases.insert("picked".into(), cases.unwrap_or_default()); }
    } else if shared(key) {
        match value { Value::String(v) => { s.prefs.insert(key.into(), v.clone()); } Value::Null => { s.prefs.remove(key); } _ => {} }
    }
}

/// `value` as this version would write it, to be compared with what is here.
fn written(key: &str, value: &Value) -> Value {
    let mut s = Settings::default();
    take(&mut s, key, value);
    here(&s).remove(key).unwrap_or(Value::Null)
}

/// Tells the account what was chosen here since they last agreed, and takes what was chosen elsewhere; whether anything
/// changed. The account's entries are to be up to date: the first time, its choices win over those of this device, which
/// keeps and tells the ones the account has never had.
pub fn agree(store: &mut Store) -> bool {
    let Some(account) = store.user.as_ref().filter(|_| store.signed_in()).map(|u| u.id.clone()) else { return false };
    let was = &store.settings.agreed;
    let first = was.account != account;
    let agreed = if first { BTreeMap::new() } else { was.values.clone() };
    let mine = here(&store.settings);
    let told: BTreeMap<String, Value> = store.journey.iter().filter_map(|(k, v)| Some((k.strip_prefix(ENTRY)?.to_string(), v.clone()))).collect();
    let keys: BTreeSet<&String> = mine.keys().chain(agreed.keys()).chain(told.keys()).collect();
    let (mut now, mut up, mut down) = (BTreeMap::new(), vec![], vec![]);
    for key in keys {
        let (here, there, before) = (mine.get(key).unwrap_or(&Value::Null), told.get(key), agreed.get(key));
        let same = |v: &Value| written(key, v) == *here;
        match there {
            Some(there) if same(there) => {}
            // Not changed here since: the account's. Nor is what it never had, met for the first time.
            Some(there) if before.is_none_or(same) => down.push((key.clone(), there.clone())),
            // Never made, or taken back before it was told.
            None if here.is_null() => continue,
            _ => {
                up.push((key.clone(), here.clone()));
                now.insert(key.clone(), here.clone());
                continue;
            }
        }
        if let Some(there) = there { now.insert(key.clone(), there.clone()); }
    }
    let moved = first || !up.is_empty() || !down.is_empty() || now != agreed;
    if !moved { return false }
    for (key, value) in down { take(&mut store.settings, &key, &value) }
    store.settings.agreed = Agreed { account, values: now };
    for (key, value) in up { store.set_journey(&format!("{ENTRY}{key}"), value) }
    true
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::store::User;
    use crate::sync::{Page, merge};

    fn device(account: &str) -> Store {
        let mut s = Store::memory();
        s.sign_in(User { id: account.into(), username: "dev".into(), is_guest: false, created_at: String::new(), wca_id: None }, "t".into());
        s
    }

    /// What waits on a device goes to the account, then to the other ones; whether it changed anything there.
    fn pass(from: &mut Store, to: &mut Store) -> bool {
        agree(from);
        let changes: Vec<Value> = from.outbox.iter().map(|o| json!({ "kind": "personal_entries", "id": 1, "value": o.body })).collect();
        from.outbox.retain(|_| false);
        let cursor = to.cursor + 1;
        merge(to, serde_json::from_value::<Page>(json!({ "cursor": cursor, "changes": changes })).unwrap());
        agree(to)
    }

    #[test]
    fn a_choice_goes_to_the_other_devices() {
        let (mut phone, mut pc) = (device("u"), device("u"));
        phone.settings.set_pref("training.seconds", "5");
        phone.settings.set_pref("training.kind", "recognition");
        phone.settings.set_order("slowest");
        phone.settings.set_picked(vec!["OLL 1".into(), "OLL 2".into()]);
        phone.settings.modules.push(Module { id: "own:1".into(), name: "Mine".into(), ..Module::default() });
        phone.settings.trainings.push(Training { id: "training:1".into(), name: "All".into(), modules: vec!["own:1".into()] });
        assert!(pass(&mut phone, &mut pc));
        let s = &pc.settings;
        assert_eq!((s.pref("training.seconds"), s.order(), s.picked().len()), (Some("5"), "slowest", 2));
        assert_eq!((&s.modules, &s.trainings), (&phone.settings.modules, &phone.settings.trainings));
        // Where a page was left is each device's own, and nothing comes back.
        assert!(s.pref("training.kind").is_none() && pc.outbox.is_empty() && !agree(&mut pc) && !agree(&mut phone));
        // Changed and taken back on the other one.
        pc.settings.set_order("random");
        pc.settings.set_picked(vec![]);
        pc.settings.modules.clear();
        pc.settings.modules.push(Module { id: "own:2".into(), ..Module::default() });
        assert!(pass(&mut pc, &mut phone));
        let s = &phone.settings;
        assert_eq!((s.order(), s.picked().len(), s.modules.len(), s.modules[0].id.as_str(), s.pref("training.seconds")), ("random", 0, 1, "own:2", Some("5")));
        assert!(phone.outbox.is_empty() && !agree(&mut phone));
    }

    #[test]
    fn the_account_wins_the_first_time_and_nothing_made_here_is_lost() {
        let (mut phone, mut pc) = (device("u"), device("u"));
        phone.settings.set_pref("training.seconds", "5");
        phone.settings.modules.push(Module { id: "own:1".into(), ..Module::default() });
        pc.settings.set_pref("training.seconds", "8");
        pc.settings.set_pref("training.pause", "3");
        pc.settings.modules.push(Module { id: "own:2".into(), ..Module::default() });
        pass(&mut phone, &mut pc);
        assert_eq!((pc.settings.pref("training.seconds"), pc.settings.pref("training.pause"), pc.settings.modules.len()), (Some("5"), Some("3"), 2));
        pass(&mut pc, &mut phone);
        assert_eq!((phone.settings.pref("training.seconds"), phone.settings.pref("training.pause"), phone.settings.modules.len()), (Some("5"), Some("3"), 2));
        // Another account on this device: its own choices, over the last one's.
        phone.sign_out();
        phone.sign_in(User { id: "v".into(), username: "lena".into(), is_guest: false, created_at: String::new(), wca_id: None }, "t".into());
        phone.journey.insert("choice:training.seconds".into(), json!("9"));
        assert!(agree(&mut phone) && phone.settings.pref("training.seconds") == Some("9"));
    }

    #[test]
    fn what_both_changed_apart_is_kept() {
        let (mut phone, mut pc) = (device("u"), device("u"));
        phone.settings.set_pref("training.seconds", "5");
        phone.settings.set_pref("training.pause", "1");
        pass(&mut phone, &mut pc);
        // One choice each, off the network: both stand.
        phone.settings.set_pref("training.seconds", "6");
        pc.settings.set_pref("training.pause", "2");
        pass(&mut phone, &mut pc);
        pass(&mut pc, &mut phone);
        for s in [&phone.settings, &pc.settings] { assert_eq!((s.pref("training.seconds"), s.pref("training.pause")), (Some("6"), Some("2"))) }
        // What a later version added to a module does not go back and forth.
        phone.journey.insert("choice:module:own:3".into(), json!({ "id": "own:3", "name": "Later", "colour": "red" }));
        assert!(agree(&mut phone) && phone.settings.modules[0].name == "Later" && phone.outbox.is_empty() && !agree(&mut phone));
    }
}
