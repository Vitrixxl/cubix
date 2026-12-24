//! WCA: the official rankings, records, competitions and people of the World Cube Association, for anyone (no account, no
//! OAuth), read from two public sources and served here in slices the apps can show:
//!
//!   - the WCA's own API (`site`): persons and their results, competitions and their results, the records, the countries,
//!     the search;
//!   - for the rankings, which the WCA's API does not give, the daily static export of github.com/robiningelbrecht/
//!     wca-rest-api (`ranks`): rank/<world|continent|ISO 2>/<single|average>/<event>.json, the top 1000 of each (about
//!     125 kB), built from the WCA's results export once a day; the names come from the WCA's API.
//!
//! What was read is kept within `BUDGET` bytes, each kind for its own time (rankings and records a day, competitions an
//! hour, the results of a competition over a week); an expired answer still serves while a source is down. A request
//! counts once against its client's allowance, and only when something was not kept.
//!
//! What is not kept waits on the network: `route` runs it off the server's own tasks.

use crate::{
    AppState,
    accounts::{DAY_MS, now},
    activity::day,
    api::Attempts,
    error::{ApiError, Result, fail},
    http::{Reply, fetch, percent_encode},
    value::{Map, Value, json, parse},
};
use hyper::HeaderMap;
use std::{
    any::Any,
    collections::{HashMap, HashSet},
    num::IntErrorKind,
    sync::{
        Arc, Mutex, MutexGuard, OnceLock, PoisonError,
        atomic::{AtomicUsize, Ordering},
    },
    time::Duration,
};
use tokio::sync::Semaphore;

/// The WCA's current events, in its order.
const EVENTS: [&str; 17] =
    ["333", "222", "444", "555", "666", "777", "333bf", "333fm", "333oh", "clock", "minx", "pyram", "skewb", "sq1", "444bf", "555bf", "333mbf"];

/// The rankings' names of the continents, and the WCA's.
const CONTINENTS: [(&str, &str); 6] = [
    ("africa", "_Africa"),
    ("asia", "_Asia"),
    ("europe", "_Europe"),
    ("north-america", "_North America"),
    ("oceania", "_Oceania"),
    ("south-america", "_South America"),
];

/// Room for two world rankings and what is read around them.
const BUDGET: usize = 48 << 20;
const PAGE: usize = 50;
const MINUTE: i64 = 60_000;
const HOUR: i64 = 60 * MINUTE;

/// How many requests wait on the sources at once. Each holds one of the 512 threads the site's files are read on, which a
/// slow WCA would otherwise take whole.
static WAITING: Semaphore = Semaphore::const_new(128);

type Shared = Arc<dyn Any + Send + Sync>;

pub struct Wca {
    site: String,
    ranks: String,
    cache: Mutex<Cache>,
    /// What is being read, by its key: whoever asks for the same meanwhile waits for that answer.
    flights: Mutex<HashMap<String, Arc<OnceLock<Result<Shared>>>>>,
    /// The names and countries of the people the rankings and records showed.
    /// ponytail: never expire, emptied whole past 50,000; names and nationalities hardly change.
    names: Mutex<HashMap<String, Who>>,
}

#[derive(Default)]
struct Cache {
    entries: HashMap<String, Kept>,
    size: usize,
    /// Counts the uses, to know the oldest.
    clock: u64,
}

struct Kept {
    value: Shared,
    size: usize,
    until: i64,
    used: u64,
}

/// What an answer weighs, about what its JSON does.
trait Weighed: Any + Send + Sync {
    fn weight(&self) -> usize;
}

/// JSON, ready to be served.
type Text = Vec<u8>;
/// Whether a country belongs to the region asked for.
type Inside = Box<dyn Fn(&str) -> bool>;

impl Weighed for Text {
    fn weight(&self) -> usize {
        self.len()
    }
}

impl Cache {
    fn get(&mut self, key: &str) -> Option<(Shared, i64)> {
        self.clock += 1;
        let kept = self.entries.get_mut(key)?;
        kept.used = self.clock;
        Some((kept.value.clone(), kept.until))
    }

    fn put(&mut self, key: &str, value: Shared, size: usize, until: i64) {
        self.clock += 1;
        self.size += size;
        let old = self.entries.insert(key.to_owned(), Kept { value, size, until, used: self.clock });
        self.size -= old.map_or(0, |old| old.size);
        while self.size > BUDGET && self.entries.len() > 1 {
            let oldest = self.entries.iter().min_by_key(|(_, kept)| kept.used).map(|(key, _)| key.clone());
            self.size -= oldest.and_then(|key| self.entries.remove(&key)).map_or(0, |old| old.size);
        }
    }
}

/// A request's client, counted against its allowance once, the first time something must be fetched.
struct Client<'a> {
    attempts: &'a Attempts,
    ip: &'a str,
    asked: OnceLock<Result<()>>,
}

/// The status of a `Client` that may fetch nothing: what it asks for was not kept.
const NOT_KEPT: u16 = 0;

impl<'a> Client<'a> {
    fn new(attempts: &'a Attempts, ip: &'a str) -> Self {
        Self { attempts, ip, asked: OnceLock::new() }
    }

    /// One answered from what is kept alone.
    fn of_kept(attempts: &'a Attempts, ip: &'a str) -> Self {
        Self { attempts, ip, asked: Err(ApiError::new(NOT_KEPT, "")).into() }
    }

    fn ask(&self) -> Result<()> {
        self.asked.get_or_init(|| self.attempts.count(format!("wca@{}", self.ip), 120)).clone()
    }
}

fn unknown() -> ApiError {
    ApiError::new(404, "Unknown WCA ID.")
}

pub const DOWN: &str = "The WCA cannot be reached.";

/// A person as a row shows them.
#[derive(Clone, Debug, PartialEq)]
struct Who {
    id: String,
    name: String,
    country: String,
}

impl Who {
    /// As upstream gives a person or a result's.
    fn read(v: &Value) -> Self {
        let text = |key: &str| v[key].text().to_owned();
        Self { id: text("wca_id"), name: text("name"), country: text("country_iso2") }
    }

    fn fields(&self) -> [(&'static str, Value); 3] {
        [("id", (&self.id).into()), ("name", (&self.name).into()), ("country", (&self.country).into())]
    }
}

impl Weighed for Vec<Who> {
    fn weight(&self) -> usize {
        self.iter().map(|who| 32 + who.id.len() + who.name.len()).sum()
    }
}

#[derive(Clone, Debug)]
struct Ranked {
    id: String,
    best: i64,
    rank: i64,
}

/// The top of a ranking, by its rank in the region, and how many are ranked in all.
struct RankList {
    total: i64,
    items: Vec<Ranked>,
}

impl Weighed for RankList {
    fn weight(&self) -> usize {
        self.items.len() * 45
    }
}

struct Country {
    id: String,
    iso2: String,
    name: String,
    continent: String,
}

impl Weighed for Vec<Country> {
    fn weight(&self) -> usize {
        self.len() * 80
    }
}

/// A person's results: what the apps are given, and per result what `set_by` reads: the event, the single, the average
/// and the country they represented then.
struct History {
    text: Text,
    results: Vec<(String, i64, i64, String)>,
}

impl Weighed for History {
    fn weight(&self) -> usize {
        self.text.len()
    }
}

/// A competition's page, and whether its results are posted.
struct Competition {
    text: Text,
    posted: bool,
}

impl Weighed for Competition {
    fn weight(&self) -> usize {
        self.text.len()
    }
}

/// What a source answers, for the fields read here. An answer of another shape is not one (an error, a page saying it is
/// down): it is never kept for hours in the place of one. A null stands for nothing.
enum Shape {
    Words,
    Whole,
    Real,
    List(&'static Shape),
    /// An object whose members are all alike.
    Table(&'static Shape),
    Object(&'static [(&'static str, Shape)]),
}
use Shape::{List, Object, Real, Table, Whole, Words};

impl Shape {
    fn fits(&self, v: &Value) -> bool {
        v.is_null()
            || match self {
                Words => v.as_str().is_some(),
                Whole => v.as_i64().is_some(),
                Real => v.as_f64().is_some(),
                List(each) => v.as_array().is_some_and(|items| items.iter().all(|v| each.fits(v))),
                Table(each) => v.as_object().is_some_and(|map| map.iter().all(|(_, v)| each.fits(v))),
                Object(fields) => v.as_object().is_some() && fields.iter().all(|(key, shape)| shape.fits(&v[*key])),
            }
    }
}

const WHO: Shape = Object(&[("wca_id", Words), ("name", Words), ("country_iso2", Words)]);
const PEOPLE: Shape = List(&Object(&[("person", WHO)]));
const FOUND: Shape = Object(&[("result", List(&WHO))]);
const COUNTRIES: Shape = List(&Object(&[("id", Words), ("name", Words), ("iso2", Words), ("continent_id", Words)]));
const PERSON: Shape = Object(&[
    ("person", Object(&[("name", Words), ("gender", Words), ("wca_id", Words), ("country", Object(&[("name", Words), ("iso2", Words)]))])),
    ("competition_count", Whole),
    ("personal_records", Table(&Table(&Object(&[("best", Whole), ("world_rank", Whole), ("continent_rank", Whole), ("country_rank", Whole)])))),
]);
const RESULTS: Shape = List(&Object(&[
    ("pos", Whole),
    ("best", Whole),
    ("average", Whole),
    ("attempts", List(&Whole)),
    ("name", Words),
    ("country_iso2", Words),
    ("wca_id", Words),
    ("event_id", Words),
    ("round_type_id", Words),
    ("format_id", Words),
    ("competition_id", Words),
    ("regional_single_record", Words),
    ("regional_average_record", Words),
]));
const ROUNDS: Shape = Object(&[("rounds", List(&Object(&[("roundTypeId", Words), ("results", RESULTS)])))]);
const COMPETITION: Shape = Object(&[
    ("id", Words),
    ("name", Words),
    ("city", Words),
    ("country_iso2", Words),
    ("start_date", Words),
    ("end_date", Words),
    ("event_ids", List(&Words)),
    ("cancelled_at", Words),
    ("results_posted_at", Words),
    ("venue", Words),
    ("venue_address", Words),
    ("venue_details", Words),
    ("website", Words),
    ("url", Words),
    ("competitor_limit", Whole),
    ("latitude_degrees", Real),
    ("longitude_degrees", Real),
]);
const RECORDS: Shape = Object(&[
    ("world_records", Table(&Table(&Whole))),
    ("continental_records", Table(&Table(&Table(&Whole)))),
    ("national_records", Table(&Table(&Table(&Whole)))),
]);
const RANKING: Shape = Object(&[
    ("total", Whole),
    ("items", List(&Object(&[("personId", Words), ("best", Whole), ("rank", Object(&[("world", Whole), ("continent", Whole), ("country", Whole)]))]))),
]);

fn number(v: &Value) -> i64 {
    v.as_i64().unwrap_or(0)
}

/// A text or a number left out when it is empty or 0.
fn some(key: &'static str, value: Value) -> Option<(&'static str, Value)> {
    (!value.text().is_empty() || number(&value) != 0).then_some((key, value))
}

/// A round's place, the first round lowest, the final highest.
fn round_order(round: &str) -> i64 {
    match round {
        "1" | "d" => 1,
        "2" | "e" => 2,
        "3" | "g" => 3,
        "b" => 4,
        "c" | "f" => 5,
        _ => 0,
    }
}

/// A result as the apps show it.
fn row(result: &Value) -> impl Iterator<Item = (&'static str, Value)> {
    let whole = |key: &str| Value::from(number(&result[key]));
    let fixed = [("pos", whole("pos")), ("best", whole("best")), ("average", whole("average")), ("attempts", Value::list(result["attempts"].items().iter().map(number)))];
    let records = [some("single", result["regional_single_record"].clone()), some("avg", result["regional_average_record"].clone())];
    fixed.into_iter().chain(records.into_iter().flatten())
}

/// A competition in a list.
fn brief(c: &Value) -> impl Iterator<Item = (&'static str, Value)> {
    let text = |key: &str| Value::from(c[key].text());
    let cancelled = (!c["cancelled_at"].is_null()).then_some(("cancelled", true.into()));
    let fixed = [
        ("id", text("id")),
        ("name", text("name")),
        ("city", text("city")),
        ("country", text("country_iso2")),
        ("start", text("start_date")),
        ("end", text("end_date")),
        ("events", Value::list(c["event_ids"].items().iter().map(Value::text))),
    ];
    fixed.into_iter().chain(cancelled)
}

fn fields(members: impl IntoIterator<Item = (&'static str, Value)>) -> Value {
    Value::Fields(members.into_iter().collect())
}

/// Whether a text is a WCA ID, the year of a first competition, four letters of the name and a number: 2009ZEMD01.
pub fn is_id(text: &str) -> bool {
    text.len() == 10 && text.bytes().enumerate().all(|(i, c)| if (4..8).contains(&i) { c.is_ascii_uppercase() } else { c.is_ascii_digit() })
}

fn is_country(text: &str) -> bool {
    text.len() == 2 && text.bytes().all(|c| c.is_ascii_uppercase())
}

fn is_date(text: &str) -> bool {
    text.len() == 10 && text.bytes().enumerate().all(|(i, c)| if i == 4 || i == 7 { c == b'-' } else { c.is_ascii_digit() })
}

fn is_competition(text: &str) -> bool {
    (3..=48).contains(&text.len()) && text.bytes().all(|c| c.is_ascii_alphanumeric())
}

fn continent(region: &str) -> Option<&'static str> {
    CONTINENTS.iter().find(|(name, _)| *name == region).map(|(_, wca)| *wca)
}

/// A code in capitals. A letter that takes several ("ß", "ﬁ") stays: no code has it, and "ﬁ" is not Finland.
fn capitals(text: &str) -> String {
    let capital = |c: char| {
        let mut letters = c.to_uppercase();
        letters.next().filter(|_| letters.next().is_none()).unwrap_or(c)
    };
    text.chars().map(capital).collect()
}

/// "world", a continent as the rankings name it ("europe"), or a country's ISO 2 code ("FR").
fn region(query: &HashMap<String, String>) -> Result<String> {
    match query.get("region").map_or("", String::as_str) {
        "" | "world" => Ok("world".into()),
        region if continent(region).is_some() => Ok(region.into()),
        region => Some(capitals(region)).filter(|region| is_country(region)).ok_or_else(ApiError::validation),
    }
}

/// The name and the address of a venue written as a link, `[Hall](https://hall.example)`.
fn link(venue: &str) -> Option<(&str, &str)> {
    let (name, rest) = venue.strip_prefix('[')?.split_once(']')?;
    let address = rest.strip_prefix('(')?.strip_suffix(')')?;
    let site = address.strip_prefix("https://").or_else(|| address.strip_prefix("http://"))?;
    (!site.is_empty() && !site.contains(|c: char| c == ')' || c.is_ascii_whitespace())).then_some((name, address))
}

/// The page asked for: past any for a number too long, 0 for none.
fn page_of(query: &HashMap<String, String>) -> usize {
    match query.get("page").map_or("", String::as_str).parse() {
        Ok(page) => page,
        Err(error) if *error.kind() == IntErrorKind::PosOverflow => usize::MAX,
        Err(_) => 0,
    }
}

impl Default for Wca {
    fn default() -> Self {
        Self::at("https://www.worldcubeassociation.org/api/v0", "https://raw.githubusercontent.com/robiningelbrecht/wca-rest-api/v1")
    }
}

impl Wca {
    fn at(site: &str, ranks: &str) -> Self {
        Self { site: site.into(), ranks: ranks.into(), cache: Mutex::default(), flights: Mutex::default(), names: Mutex::default() }
    }

    fn cache(&self) -> MutexGuard<'_, Cache> {
        self.cache.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn flights(&self) -> MutexGuard<'_, HashMap<String, Arc<OnceLock<Result<Shared>>>>> {
        self.flights.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn names(&self) -> MutexGuard<'_, HashMap<String, Who>> {
        self.names.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// `build`'s value for `key`, kept `ttl` milliseconds, built once however many ask for it meanwhile. A miss first asks the
    /// client's allowance; a source down serves the value kept before, expired or not.
    fn memo<T: Weighed>(&self, key: &str, ttl: i64, client: &Client, build: impl FnOnce() -> Result<T>) -> Result<Arc<T>> {
        let kept = self.cache().get(key).and_then(|(value, until)| Some((value.downcast::<T>().ok()?, until)));
        let old = match kept {
            Some((value, until)) if now() < until => return Ok(value),
            kept => kept.map(|(value, _)| value),
        };
        client.ask()?;
        let flight = self.flights().entry(key.to_owned()).or_default().clone();
        let answer = flight.get_or_init(|| {
            let found = match (build(), old) {
                (Ok(value), _) => Ok((Arc::new(value), ttl)),
                // It serves a minute more before the source is tried again: each try can wait 25 s for nothing.
                (Err(error), Some(old)) if error.status == 503 => Ok((old, MINUTE)),
                (Err(error), _) => Err(error),
            };
            let answer = found.map(|(value, ttl)| {
                self.cache().put(key, value.clone(), value.weight() + key.len(), now() + ttl);
                value as Shared
            });
            self.flights().remove(key);
            answer
        });
        answer.clone()?.downcast().map_err(|_| ApiError::internal("two kinds of answers under one key"))
    }

    /// The JSON of that shape at `address`, and its headers for the paging.
    fn get(&self, address: &str, shape: &Shape) -> Result<(Value, HeaderMap)> {
        // A veteran's results (about 1 MB) can take the WCA close to 20 s.
        let answer = fetch(address, Duration::from_secs(25), None, None);
        match answer {
            Some(answer) if answer.status == 404 => fail(404, "Not found"),
            Some(answer) if answer.status == 200 => {
                let value = parse(&answer.body).filter(|value| shape.fits(value));
                value.map(|value| (value, answer.headers)).ok_or(ApiError::new(503, DOWN))
            }
            _ => fail(503, DOWN),
        }
    }

    fn read(&self, path: &str, shape: &Shape) -> Result<Value> {
        Ok(self.get(&format!("{}{path}", self.site), shape)?.0)
    }

    fn remember(&self, people: &[Who]) {
        let mut names = self.names();
        if names.len() > 50_000 {
            names.clear();
        }
        names.extend(people.iter().map(|who| (who.id.clone(), who.clone())));
    }

    /// Who each WCA ID is, those not known yet asked of the WCA a hundred at a time.
    fn who(&self, client: &Client, ids: &[&str]) -> Result<HashMap<String, Who>> {
        let (mut out, mut missing) = (HashMap::new(), Vec::new());
        {
            let names = self.names();
            for &id in ids {
                match names.get(id) {
                    Some(who) => drop(out.insert(id.to_owned(), who.clone())),
                    None => missing.push(id),
                }
            }
        }
        for chunk in missing.chunks(100) {
            client.ask()?;
            let found = self.read(&format!("/persons?per_page=100&wca_ids={}", chunk.join(",")), &PEOPLE)?;
            let people: Vec<Who> = found.items().iter().map(|found| Who::read(&found["person"])).collect();
            self.remember(&people);
            out.extend(people.into_iter().map(|who| (who.id.clone(), who)));
        }
        for &id in ids {
            out.entry(id.to_owned()).or_insert_with(|| Who { id: id.into(), name: id.into(), country: String::new() });
        }
        Ok(out)
    }

    /// A person's page: who they are, their competitions, medals and records set, and per event the single and average
    /// PRs with their ranks.
    fn person(&self, client: &Client, id: &str) -> Result<Arc<Text>> {
        self.memo(&format!("person/{id}"), 12 * HOUR, client, || {
            let v = self.read(&format!("/persons/{id}"), &PERSON).map_err(|error| if error.status == 404 { unknown() } else { error })?;
            let person = &v["person"];
            if person["wca_id"] != id {
                return fail(503, DOWN);
            }
            let country = &person["country"];
            let who = Who { id: id.into(), name: person["name"].text().into(), country: country["iso2"].text().into() };
            let counts = |v: &Value, keys: [&'static str; 3]| fields(keys.map(|key| (key, number(&v[key]).into())));
            let record = |v: &Value| fields(["best", "world_rank", "continent_rank", "country_rank"].map(|key| (key, number(&v[key]).into())));
            let members = |v: &Value, each: &dyn Fn(&Value) -> Value| {
                Value::from(Map::from_iter(v.as_object().into_iter().flat_map(Map::iter).map(|(key, v)| (key.to_owned(), each(v)))))
            };
            let records = members(&v["personal_records"], &|kinds| members(kinds, &record));
            let last = [
                ("competitions", number(&v["competition_count"]).into()),
                ("records", records),
                ("medals", counts(&v["medals"], ["gold", "silver", "bronze"])),
                ("recordsSet", counts(&v["records"], ["world", "continental", "national"])),
            ];
            let country = ("countryName", country["name"].text().into());
            let page = fields(who.fields().into_iter().chain([country]).chain(some("gender", person["gender"].clone())).chain(last));
            self.remember(&[who]);
            Ok(page.to_bytes())
        })
    }

    /// A person's results, per competition (newest first), event (in the WCA's order) and round (the final first).
    fn history(&self, client: &Client, id: &str) -> Result<Arc<History>> {
        self.memo(&format!("results/{id}"), 12 * HOUR, client, || {
            // Both at once: each can take the WCA many seconds for a veteran.
            let (results, competitions) = std::thread::scope(|scope| {
                let listed = scope.spawn(|| self.read(&format!("/persons/{id}/competitions"), &List(&COMPETITION)));
                (self.read(&format!("/persons/{id}/results"), &RESULTS), listed.join().unwrap_or_else(|_| fail(503, DOWN)))
            });
            let results = results.map_err(|error| if error.status == 404 { unknown() } else { error })?;
            let competitions = competitions?;
            let mut competitions: Vec<&Value> = competitions.items().iter().collect();
            competitions.sort_by(|a, b| b["start_date"].text().cmp(a["start_date"].text()));
            let places: HashMap<&str, usize> = competitions.iter().enumerate().map(|(i, c)| (c["id"].text(), i)).collect();
            let place = |r: &Value| {
                let event = EVENTS.iter().position(|event| r["event_id"] == *event);
                let place = places.get(r["competition_id"].text()).copied().unwrap_or(0);
                // A retired event (Magic) comes after 3x3, each kept whole.
                (place, event.unwrap_or(0), r["event_id"].text().to_owned(), -round_order(r["round_type_id"].text()))
            };
            let mut results: Vec<&Value> = results.items().iter().collect();
            results.sort_by_cached_key(|r| place(r));
            let line = |r: &&Value| {
                let text = |key: &str| Value::from(r[key].text());
                fields([("competition", text("competition_id")), ("event", text("event_id")), ("round", text("round_type_id"))].into_iter().chain(row(r)))
            };
            let page = fields([
                ("competitions", Value::list(competitions.iter().map(|c| fields(brief(c))))),
                ("results", Value::list(results.iter().map(line))),
            ]);
            let read = |r: &&Value| (r["event_id"].text().into(), number(&r["best"]), number(&r["average"]), r["country_iso2"].text().into());
            Ok(History { text: page.to_bytes(), results: results.iter().map(read).collect() })
        })
    }

    /// A page of the competitions coming up (soonest first) or past (latest first), in a country, between two dates, or
    /// named so.
    fn competitions(&self, client: &Client, query: &HashMap<String, String>) -> Result<Arc<Text>> {
        let asked = |key: &str| query.get(key).map_or("", String::as_str);
        let page = page_of(query).clamp(1, 400);
        let (mut from, mut to, country, text) = (asked("from").to_owned(), asked("to").to_owned(), capitals(asked("country")), asked("q").trim());
        let valid = [&from, &to].iter().all(|date| date.is_empty() || is_date(date)) && (country.is_empty() || is_country(&country)) && text.len() <= 60;
        if !valid {
            return Err(ApiError::validation());
        }
        let past = asked("status") == "past";
        if past {
            // Over: ended before today.
            let yesterday = day(now() - DAY_MS);
            if to.is_empty() || to > yesterday {
                to = yesterday;
            }
        } else {
            from = from.max(day(now()));
        }
        // The WCA's `start` keeps those ending on it or after, `end` those starting on it or before.
        let page_text = page.to_string();
        let sort = if past { "-end_date" } else { "start_date" };
        let params = [("country_iso2", country.as_str()), ("end", &to), ("page", &page_text), ("per_page", "25"), ("q", text), ("sort", sort), ("start", &from)];
        let params: Vec<_> = params.iter().filter(|(_, v)| !v.is_empty()).map(|(k, v)| format!("{k}={}", percent_encode(v))).collect();
        let params = params.join("&");
        self.memo(&format!("competitions?{params}"), HOUR, client, || {
            let (list, headers) = self.get(&format!("{}/competitions?{params}", self.site), &List(&COMPETITION))?;
            // The WCA's `end` bounds the start: one still under way is not over.
            let shown = list.items().iter().filter(|c| !past || c["end_date"].text() <= to.as_str());
            let total: usize = crate::http::text(&headers, "total").parse().unwrap_or(0);
            let items = Value::list(shown.map(|c| fields(brief(c))));
            Ok(json!({"items": items, "page": page, "pages": total.div_ceil(25).max(1)}).to_bytes())
        })
    }

    /// A competition's page: where, when, its events, and whether its results are posted.
    fn competition(&self, client: &Client, id: &str) -> Result<Arc<Competition>> {
        self.memo(&format!("competition/{id}"), 6 * HOUR, client, || {
            let c = self.read(&format!("/competitions/{id}"), &COMPETITION)?;
            let text = |key: &str| c[key].text();
            if text("id").is_empty() {
                return fail(503, DOWN);
            }
            let (venue, address) = link(text("venue")).unwrap_or((text("venue"), ""));
            let at = |key: &str| c[key].as_f64().unwrap_or(0.);
            let (latitude, longitude) = (at("latitude_degrees"), at("longitude_degrees"));
            let map = if latitude != 0. || longitude != 0. {
                format!("https://www.openstreetmap.org/?mlat={latitude:.6}&mlon={longitude:.6}#map=16/{latitude:.6}/{longitude:.6}")
            } else {
                String::new()
            };
            let posted = !c["results_posted_at"].is_null();
            let place = [
                Some(("venue", venue.into())),
                some("venueUrl", address.into()),
                Some(("address", text("venue_address").into())),
                some("details", c["venue_details"].clone()),
                Some(("website", text("website").into())),
                Some(("url", text("url").into())),
                some("map", map.into()),
                some("limit", c["competitor_limit"].clone()),
                Some(("results", posted.into())),
            ];
            Ok(Competition { text: fields(brief(&c).chain(place.into_iter().flatten())).to_bytes(), posted })
        })
    }

    /// An event's rounds at a competition, the final first, each its results by place; kept a week once posted, an hour
    /// before.
    fn competition_results(&self, client: &Client, id: &str, event: &str) -> Result<Arc<Text>> {
        let ttl = if self.competition(client, id)?.posted { 7 * 24 * HOUR } else { HOUR };
        self.memo(&format!("competition/{id}/{event}"), ttl, client, || {
            let v = self.read(&format!("/competitions/{id}/results/{event}"), &ROUNDS)?;
            let mut rounds: Vec<&Value> = v["rounds"].items().iter().collect();
            rounds.sort_by_key(|round| -round_order(round["roundTypeId"].text()));
            let round = |round: &Value| {
                let results = round["results"].items();
                let format = results.last().map_or("", |r| r["format_id"].text());
                let rows = Value::list(results.iter().map(|r| fields(Who::read(r).fields().into_iter().chain(row(r)))));
                fields([("round", round["roundTypeId"].text().into()), ("format", format.into()), ("results", rows)])
            };
            Ok(Value::list(rounds.into_iter().map(round)).to_bytes())
        })
    }

    fn rank_list(&self, client: &Client, region: &str, kind: &str, event: &str) -> Result<Arc<RankList>> {
        self.memo(&format!("rank/{region}/{kind}/{event}"), DAY_MS, client, || {
            let file = match self.get(&format!("{}/rank/{region}/{kind}/{event}.json", self.ranks), &RANKING) {
                Ok((file, _)) => file,
                // Nobody of that region in that event.
                Err(error) if error.status == 404 => Value::Null,
                Err(error) => return Err(error),
            };
            let within = match region {
                "world" => "world",
                region if continent(region).is_some() => "continent",
                _ => "country",
            };
            let mut seen = HashSet::new();
            // The export lists a few people twice.
            let once = file["items"].items().iter().filter(|it| seen.insert(it["personId"].text()));
            let mut items: Vec<_> = once.map(|it| Ranked { id: it["personId"].text().into(), best: number(&it["best"]), rank: number(&it["rank"][within]) }).collect();
            items.sort_by_key(|it| it.rank);
            Ok(RankList { total: number(&file["total"]), items })
        })
    }

    /// A page of a ranking; `person` the page they are on, `q` the people of that name in it.
    fn rankings(&self, client: &Client, event: &str, kind: &str, query: &HashMap<String, String>) -> Result<Value> {
        let region = region(query)?;
        if !matches!(kind, "single" | "average") || !EVENTS.contains(&event) {
            return Err(ApiError::validation());
        }
        let ranked = self.rank_list(client, &region, kind, event)?;
        let items = &ranked.items;
        let asked = |key: &str| query.get(key).map_or("", String::as_str);
        let (text, person) = (asked("q").trim(), capitals(asked("person")));
        let pages = items.len().div_ceil(PAGE).max(1);
        let (page, shown): (usize, Vec<&Ranked>) = if !text.is_empty() {
            let named = self.search(client, text)?;
            let of_that_name = |it: &&Ranked| named.iter().any(|who| who.id == it.id);
            (0, items.iter().filter(of_that_name).take(PAGE).collect())
        } else {
            let page = if person.is_empty() {
                page_of(query).clamp(1, pages)
            } else {
                items.iter().position(|it| it.id == person).ok_or(ApiError::new(404, "Not in this ranking"))? / PAGE + 1
            };
            (page, items.iter().skip((page - 1) * PAGE).take(PAGE).collect())
        };
        let who = self.who(client, &shown.iter().map(|it| it.id.as_str()).collect::<Vec<_>>())?;
        let inside = self.inside(client, &region, !shown.is_empty())?;
        let rows = shown.iter().map(|it| (it, &who[&it.id])).filter(|(_, who)| inside(&who.country));
        let rows = rows.map(|(it, who)| fields([("rank", it.rank.into())].into_iter().chain(who.fields()).chain([("best", it.best.into())])));
        Ok(json!({"rows": Value::list(rows), "page": page, "pages": pages, "ranked": ranked.total}))
    }

    /// Whether a person of a country belongs to the region: the export files a few people under a country (and its
    /// continent) they no longer represent. `needed` false: no country list asked for.
    fn inside(&self, client: &Client, region: &str, needed: bool) -> Result<Inside> {
        if region == "world" || !needed {
            return Ok(Box::new(|_| true));
        }
        let region = region.to_owned();
        if region.len() == 2 {
            return Ok(Box::new(move |country| country.is_empty() || country == region));
        }
        let countries = self.countries(client)?;
        Ok(Box::new(move |country| countries.iter().find(|c| c.iso2 == country).is_none_or(|c| c.continent == region)))
    }

    /// The people of that name or WCA ID.
    fn search(&self, client: &Client, text: &str) -> Result<Arc<Vec<Who>>> {
        if !(2..=60).contains(&text.len()) {
            return Err(ApiError::validation());
        }
        self.memo(&format!("search/{}", text.to_lowercase()), HOUR, client, || {
            let v = self.read(&format!("/search/persons?q={}", percent_encode(text)), &FOUND)?;
            let people: Vec<Who> = v["result"].items().iter().map(Who::read).filter(|who| !who.id.is_empty()).collect();
            self.remember(&people);
            Ok(people)
        })
    }

    /// The WCA's countries, by name, each with its continent as the rankings name it; without the codes standing for
    /// several countries (XA, XE…).
    fn countries(&self, client: &Client) -> Result<Arc<Vec<Country>>> {
        self.memo("countries", 7 * DAY_MS, client, || {
            let list = self.read("/countries", &COUNTRIES)?;
            let real = |c: &&Value| c["iso2"].text().len() == 2 && (!c["iso2"].text().starts_with('X') || c["iso2"] == "XK");
            let country = |c: &Value| {
                let continent = c["continent_id"].text();
                let continent = continent.strip_prefix('_').unwrap_or(continent).replace(' ', "-").to_lowercase();
                Country { id: c["id"].text().into(), iso2: c["iso2"].text().into(), name: c["name"].text().into(), continent }
            };
            let mut countries: Vec<Country> = list.items().iter().filter(real).map(country).collect();
            countries.sort_by(|a, b| a.name.cmp(&b.name));
            Ok(countries)
        })
    }

    /// The region's records per event (the world's, a continent's or a country's), each with who holds it: the value from
    /// the WCA, its holders the top of the region's ranking at that value. Someone who set it and has since moved to
    /// another country is in the region's file with their best of any time, not the record (`set_by`).
    fn records(&self, client: &Client, region: &str) -> Result<Arc<Text>> {
        self.memo(&format!("records/{region}"), DAY_MS, client, || {
            let all = self.read("/records", &RECORDS)?;
            let values = if region == "world" {
                &all["world_records"]
            } else if let Some(continent) = continent(region) {
                &all["continental_records"][continent]
            } else {
                let countries = self.countries(client)?;
                let id = countries.iter().find(|c| c.iso2 == region).map_or("", |c| c.id.as_str());
                &all["national_records"][id]
            };
            let single = |event: &&str| number(&values[*event]["single"]) > 0;
            let records: Vec<(&str, &str, i64)> = EVENTS
                .iter()
                .filter(|event| single(event))
                .flat_map(|event| ["single", "average"].map(|kind| (*event, kind, number(&values[*event][kind]))))
                .filter(|(.., best)| *best > 0)
                .collect();
            let holders = self.holders(client, region, &records)?;
            let ids: Vec<&str> = holders.iter().flatten().map(|it| it.id.as_str()).collect();
            let who = self.who(client, &ids)?;
            let inside = self.inside(client, region, !ids.is_empty())?;
            let mut rows: Vec<(&str, Vec<(&'static str, Value)>)> = Vec::new();
            for (&(event, kind, best), ranked) in records.iter().zip(&holders) {
                let at_it = ranked.iter().filter(|it| it.best == best).map(|it| who[&it.id].clone());
                let mut held: Vec<Who> = at_it.filter(|who| inside(&who.country)).collect();
                if held.is_empty() {
                    held = self.set_by(client, ranked, (event, kind, best), &inside, &who)?;
                }
                let held = fields([("best", best.into()), ("holders", Value::list(held.iter().map(|who| fields(who.fields()))))]);
                if rows.last().is_none_or(|(last, _)| *last != event) {
                    rows.push((event, vec![("event", event.into())]));
                }
                if let Some((_, row)) = rows.last_mut() {
                    row.push((if kind == "single" { "single" } else { "average" }, held));
                }
            }
            Ok(Value::list(rows.into_iter().map(|(_, row)| fields(row))).to_bytes())
        })
    }

    /// Per record, those ranked at its value or better: the rankings' files, six at a time.
    fn holders(&self, client: &Client, region: &str, records: &[(&str, &str, i64)]) -> Result<Vec<Vec<Ranked>>> {
        let next = AtomicUsize::new(0);
        let found: Vec<OnceLock<Result<Vec<Ranked>>>> = records.iter().map(|_| OnceLock::new()).collect();
        std::thread::scope(|scope| {
            for _ in 0..6 {
                scope.spawn(|| {
                    while let Some((&(event, kind, best), found)) = records.iter().zip(&found).nth(next.fetch_add(1, Ordering::Relaxed)) {
                        let top = |list: Arc<RankList>| {
                            let from = list.items.iter().skip_while(|it| it.best > best);
                            from.take_while(|it| it.best <= best).cloned().collect()
                        };
                        let _ = found.set(self.rank_list(client, region, kind, event).map(top));
                    }
                });
            }
        });
        found.into_iter().map(|found| found.into_inner().unwrap_or_else(|| fail(503, DOWN))).collect()
    }

    /// Who of `ranked` (at the record's value or better in the region's file) set it there: a result of theirs at that
    /// value, under a country of the region; named with that country. The first five asked, their results kept.
    fn set_by(&self, client: &Client, ranked: &[Ranked], (event, kind, best): (&str, &str, i64), inside: &dyn Fn(&str) -> bool, who: &HashMap<String, Who>) -> Result<Vec<Who>> {
        let mut out = Vec::new();
        for it in ranked.iter().take(5) {
            let history = match self.history(client, &it.id) {
                Err(error) if error.status == 404 => continue,
                history => history?,
            };
            let set = history.results.iter().find(|(of, single, average, country)| {
                of == event && *(if kind == "average" { average } else { single }) == best && !country.is_empty() && inside(country)
            });
            if let Some((.., country)) = set {
                out.push(Who { country: country.clone(), ..who[&it.id].clone() });
            }
        }
        Ok(out)
    }

    /// `GET /api/wca/…`, open to guests too:
    ///
    /// ```text
    /// persons/<WCA ID>                     a person, their PRs, medals and records
    /// persons/<WCA ID>/results             their results, per competition, event and round
    /// search?q=                            people by name or WCA ID
    /// rankings/<event>/<single|average>    ?region=world|<continent>|<ISO 2>&page= or &person=<WCA ID> or &q=<name>
    /// records?region=                      the records of the world, a continent or a country
    /// competitions                         ?status=upcoming|past&country=&from=&to=&q=&page=
    /// competitions/<id>                    a competition
    /// competitions/<id>/results/<event>    its results in that event, by round
    /// countries                            the countries, with their continents
    /// ```
    fn answer(&self, client: &Client, path: &str, query: &HashMap<String, String>) -> Result<Reply> {
        let text = |text: Arc<Text>| Reply::Text(text.to_vec());
        let person = |id: &str| Some(capitals(id)).filter(|id| is_id(id)).ok_or_else(ApiError::validation);
        match path.split('/').collect::<Vec<_>>()[..] {
            ["countries"] => {
                let countries = self.countries(client)?;
                let country = |c: &Country| fields([("iso2", (&c.iso2).into()), ("name", (&c.name).into()), ("continent", (&c.continent).into())]);
                Ok(Value::list(countries.iter().map(country)).into())
            }
            ["search"] => {
                let people = self.search(client, query.get("q").map_or("", |q| q.trim()))?;
                Ok(Value::list(people.iter().map(|who| fields(who.fields()))).into())
            }
            ["records"] => self.records(client, &region(query)?).map(text),
            ["competitions"] => self.competitions(client, query).map(text),
            ["rankings", event, kind] => self.rankings(client, event, kind, query).map(Reply::from),
            ["persons", id] => self.person(client, &person(id)?).map(text),
            ["persons", id, "results"] => self.history(client, &person(id)?).map(|history| Reply::Text(history.text.clone())),
            ["competitions", id] if is_competition(id) => self.competition(client, id).map(|competition| Reply::Text(competition.text.clone())),
            ["competitions", id, "results", event] if is_competition(id) && EVENTS.contains(&event) => {
                self.competition_results(client, id, event).map(text)
            }
            ["competitions", _] | ["competitions", _, "results", _] => Err(ApiError::validation()),
            _ => fail(404, "Not found"),
        }
    }
}

pub async fn route(state: &'static AppState, client: &str, path: &str, query: &HashMap<String, String>) -> Result<Reply> {
    // What is kept is answered at once, however many wait on the sources.
    match state.wca.answer(&Client::of_kept(&state.attempts, client), path, query) {
        Err(error) if error.status == NOT_KEPT => {}
        answer => return answer,
    }
    let turn = WAITING.acquire().await.map_err(ApiError::internal)?;
    let (client, path, query) = (client.to_owned(), path.to_owned(), query.clone());
    let answer = move || {
        // Held by the thread, which goes on when its client leaves.
        let _turn = turn;
        state.wca.answer(&Client::new(&state.attempts, &client), &path, &query)
    };
    tokio::task::spawn_blocking(answer).await.map_err(ApiError::internal)?
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::http::tests::fake;

    fn query(pairs: &[(&str, &str)]) -> HashMap<String, String> {
        pairs.iter().map(|(k, v)| (k.to_string(), v.to_string())).collect()
    }

    struct Asked {
        wca: Wca,
        attempts: Attempts,
    }

    impl Asked {
        fn text(&self, path: &str, asked: &[(&str, &str)]) -> Result<String> {
            Ok(match self.wca.answer(&Client::new(&self.attempts, "ip"), path, &query(asked))? {
                Reply::Json(value) => value.to_string(),
                Reply::Text(text) => String::from_utf8(text).unwrap(),
                Reply::Kept(_) | Reply::Packed(_) => panic!("not from the WCA"),
            })
        }

        fn json(&self, path: &str, asked: &[(&str, &str)]) -> Value {
            parse(self.text(path, asked).unwrap().as_bytes()).unwrap()
        }

        fn status(&self, path: &str, asked: &[(&str, &str)]) -> u16 {
            self.text(path, asked).unwrap_err().status
        }
    }

    /// The WCA's answers come through, trimmed, and are kept: a person, their results; an unknown ID, a malformed one and
    /// a WCA down are told apart, and an answer kept from before serves while the WCA is down. A fake WCA stands in.
    #[test]
    fn a_person_and_their_results() {
        let mut site = fake(|path, _| {
            Some(match path {
                "/persons/2009ZEMD01" => r#"{"person":{"name":"Feliks Zemdegs","gender":"m","wca_id":"2009ZEMD01","country":{"id":"Australia","name":"Australia","iso2":"AU"}},
                    "competition_count":178,"personal_records":{"333":{"single":{"id":1,"person_id":"2009ZEMD01","event_id":"333","best":412,"world_rank":56,"continent_rank":4,"country_rank":4},
                    "average":{"best":553,"world_rank":53,"continent_rank":2,"country_rank":2}}},"medals":{"gold":801,"silver":168,"bronze":82,"total":1051},"records":{"national":7,"continental":228,"world":121,"total":356}}"#.into(),
                "/persons/2009ZEMD01/results" => r#"[{"pos":3,"best":900,"average":1100,"competition_id":"Old","event_id":"333","round_type_id":"f","format_id":"a","attempts":[900,1000,1100,1200,-1]},
                    {"pos":1,"best":500,"average":600,"competition_id":"New","event_id":"222","round_type_id":"1","attempts":[500,600,700]},
                    {"pos":2,"best":412,"average":700,"competition_id":"New","event_id":"333","round_type_id":"1","attempts":[412],"regional_single_record":"WR"},
                    {"pos":1,"best":450,"average":550,"competition_id":"New","event_id":"333","round_type_id":"f","attempts":[450]}]"#.into(),
                "/persons/2009ZEMD01/competitions" => r#"[{"id":"Old","name":"Old Open","start_date":"2010-01-01","end_date":"2010-01-01","event_ids":["333"]},
                    {"id":"New","name":"New Open","start_date":"2020-01-01","end_date":"2020-01-02","event_ids":["333","222"]}]"#.into(),
                _ => return None,
            })
        });
        let asked = Asked { wca: Wca::at(&site.origin, &site.origin), attempts: Attempts::default() };
        let person = r#"{"id":"2009ZEMD01","name":"Feliks Zemdegs","country":"AU","countryName":"Australia","gender":"m","competitions":178,"records":{"333":{"average":{"best":553,"world_rank":53,"continent_rank":2,"country_rank":2},"single":{"best":412,"world_rank":56,"continent_rank":4,"country_rank":4}}},"medals":{"gold":801,"silver":168,"bronze":82},"recordsSet":{"world":121,"continental":228,"national":7}}"#;
        assert_eq!(asked.text("persons/2009zemd01", &[]).unwrap(), person);
        asked.text("persons/2009ZEMD01", &[]).unwrap();
        assert_eq!(site.asked().iter().filter(|path| *path == "/persons/2009ZEMD01").count(), 1);
        for (path, status) in [
            ("persons/2009ZEMD1", 422),
            ("persons/../x", 404),
            ("persons/2020UNKN01", 404),
            ("people/2009ZEMD01", 404),
            ("competitions/a.b", 422),
            ("competitions/WC2025/results/magic", 422),
        ] {
            assert_eq!(asked.status(path, &[]), status, "{path}");
        }
        // Their results: the latest competition first, the WCA's order of events, the final before the first round.
        let history = asked.json("persons/2009ZEMD01/results", &[]);
        assert_eq!(history["competitions"][0].to_string(), r#"{"city":"","country":"","end":"2020-01-02","events":["333","222"],"id":"New","name":"New Open","start":"2020-01-01"}"#);
        let order: Vec<_> = history["results"].items().iter().map(|r| ["competition", "event", "round"].map(|key| r[key].text()).join(":")).collect();
        assert_eq!(order, ["New:333:f", "New:333:1", "New:222:1", "Old:333:f"]);
        assert!(history["results"][1]["single"] == "WR" && history["results"][3]["attempts"].items().len() == 5);
        // The WCA down: an answer kept, even expired, still serves; nothing kept is a 503.
        site.stop();
        asked.wca.cache().entries.get_mut("person/2009ZEMD01").unwrap().until = 0;
        assert_eq!(asked.text("persons/2009ZEMD01", &[]).unwrap(), person);
        assert_eq!(asked.status("persons/2015ABCD01", &[]), 503);
        // Misses are limited per client: 120 every 15 minutes, a request counting once.
        let flood: Vec<u16> = (0..130).map(|i| asked.status(&format!("persons/2015ABCD{:02}", i % 100), &[])).collect();
        assert_eq!((flood[0], flood[129]), (503, 429));
    }

    /// The rankings: the export's top of a region by rank, its names from the WCA, a page, a person's page, the people of a
    /// name; the records with their holders; the competitions and a competition's results.
    #[test]
    fn rankings_records_and_competitions() {
        let site = fake(|path, query| {
            Some(match path {
                "/rank/FR/single/333.json" => {
                    let item = |i: i32| format!(r#"{{"personId":"20{:02}PERS{:02}","best":{},"rank":{{"world":{},"continent":{},"country":{i}}}}}"#, i / 100, i % 100, 400 + i, i * 10, i * 3);
                    let mut items: Vec<_> = (1..=120).rev().map(item).collect();
                    // One filed under France who no longer represents it.
                    items.push(r#"{"personId":"2016UKAJ01","best":401,"rank":{"world":5,"continent":2,"country":1}}"#.into());
                    format!(r#"{{"total":4812,"items":[{}]}}"#, items.join(","))
                }
                // Listed twice, and one now representing a country of Asia.
                "/rank/europe/single/333.json" => r#"{"total":3,"items":[{"personId":"2000PERS01","best":401,"rank":{"continent":1}},{"personId":"2000PERS01","best":401,"rank":{"continent":1}},
                    {"personId":"2000ASIA01","best":402,"rank":{"continent":2}},{"personId":"2016UKAJ01","best":403,"rank":{"continent":3}}]}"#.into(),
                "/countries" => r#"[{"id":"France","name":"France","iso2":"FR","continent_id":"_Europe"},{"id":"Kosovo","name":"Kosovo","iso2":"XK","continent_id":"_Europe"},{"id":"Japan","name":"Japan","iso2":"JP","continent_id":"_Asia"}]"#.into(),
                "/rank/world/single/333.json" => r#"{"total":9,"items":[{"personId":"2023GENG02","best":251,"rank":{"world":1}},{"personId":"2009ZEMD01","best":300,"rank":{"world":2}}]}"#.into(),
                "/rank/world/average/333.json" => r#"{"total":9,"items":[{"personId":"2019WANY36","best":351,"rank":{"world":1}}]}"#.into(),
                "/persons" => {
                    let country = |id: &str| match id {
                        "2016UKAJ01" => "XK",
                        "2000ASIA01" => "JP",
                        _ => "FR",
                    };
                    let ids = query["wca_ids"].split(',').map(|id| format!(r#"{{"person":{{"wca_id":"{id}","name":"Name {id}","country_iso2":"{}"}}}}"#, country(id)));
                    format!("[{}]", ids.collect::<Vec<_>>().join(","))
                }
                "/search/persons" => r#"{"result":[{"wca_id":"2000PERS07","name":"Name 2000PERS07","country_iso2":"FR"},{"wca_id":"","name":"No ID"},{"wca_id":"2000PERS77","name":"Elsewhere"},{"wca_id":"2009ZEMD01","name":"Not ranked here"}]}"#.into(),
                "/records" => r#"{"world_records":{"333":{"single":251,"average":351},"333mbf":{"single":380350302}},"continental_records":{"_Europe":{"333":{"single":401,"average":400}}},"national_records":{}}"#.into(),
                // The record's holder, now of Asia, filed with a better average set since.
                "/rank/europe/average/333.json" => r#"{"total":2,"items":[{"personId":"2000ASIA01","best":380,"rank":{"continent":1}},{"personId":"2000PERS01","best":420,"rank":{"continent":2}}]}"#.into(),
                "/persons/2000ASIA01/results" => r#"[{"best":350,"average":380,"event_id":"333","country_iso2":"JP","competition_id":"B"},{"best":390,"average":400,"event_id":"333","country_iso2":"FR","competition_id":"A"}]"#.into(),
                "/persons/2000ASIA01/competitions" => "[]".into(),
                "/competitions" => r#"[{"id":"Soon","name":"Soon Open","city":"Paris","country_iso2":"FR","start_date":"2030-01-01","end_date":"2030-01-02","event_ids":["333"],"cancelled_at":null},
                    {"id":"Still","start_date":"2000-01-01","end_date":"2999-01-01"},{"id":"Done","start_date":"2001-01-01","end_date":"2001-01-02"}]"#.into(),
                "/competitions/Soon" => r#"{"id":"Soon","name":"Soon Open","venue":"[Hall](https://hall.example)","latitude_degrees":48.5,"longitude_degrees":2.25,"results_posted_at":"2030-01-03T00:00:00Z","event_ids":["333"]}"#.into(),
                "/competitions/Soon/results/333" => r#"{"id":"333","rounds":[{"roundTypeId":"1","results":[{"pos":1,"best":500,"average":600,"name":"A","wca_id":"2000PERS01","country_iso2":"FR","format_id":"a","attempts":[500,600,700,800,900]}]},{"roundTypeId":"f","results":[]}]}"#.into(),
                _ => return None,
            })
        });
        let asked = Asked { wca: Wca::at(&site.origin, &site.origin), attempts: Attempts::default() };
        let single = "rankings/333/single";
        // By rank, 50 a page; the one filed under the wrong country left out.
        let page = asked.json(single, &[("region", "fr")]);
        assert!(page["pages"] == 3 && page["page"] == 1 && page["ranked"] == 4812 && page["rows"].items().len() == 49);
        assert!(asked.text(single, &[("region", "fr")]).unwrap().contains(r#""rows":[{"rank":1,"id":"2000PERS01","name":"Name 2000PERS01","country":"FR","best":401}"#));
        let page = asked.json(single, &[("region", "FR"), ("person", "2001pers20")]);
        assert!(page["page"] == 3 && page["rows"].items().len() == 21);
        let page = asked.json(single, &[("region", "FR"), ("q", "name")]);
        assert!(page["rows"].items().len() == 2 && page["rows"][0]["id"] == "2000PERS07" && page["page"] == 0);
        assert_eq!(asked.status(single, &[("region", "Mars")]), 422);
        assert_eq!(asked.status(single, &[("region", "FR"), ("q", "x")]), 422);
        assert_eq!(asked.status(single, &[("region", "FR"), ("person", "2009ZEMD01")]), 404);
        // A continent: each person once, those of other continents left out.
        let page = asked.json(single, &[("region", "europe")]);
        assert!(page["rows"].items().len() == 2 && page["rows"][1]["id"] == "2016UKAJ01");
        // Nobody of a region in an event: an empty ranking.
        assert!(asked.json("rankings/444/single", &[("region", "europe")])["rows"].items().is_empty());
        // The rank file was read once.
        assert_eq!(site.asked().iter().filter(|path| path.starts_with("/rank/FR/")).count(), 1);
        // The world's records with their holders.
        assert_eq!(
            asked.text("records", &[]).unwrap(),
            r#"[{"event":"333","single":{"best":251,"holders":[{"id":"2023GENG02","name":"Name 2023GENG02","country":"FR"}]},"average":{"best":351,"holders":[{"id":"2019WANY36","name":"Name 2019WANY36","country":"FR"}]}},{"event":"333mbf","single":{"best":380350302,"holders":[]}}]"#
        );
        // A continent's: a holder who has since moved away found in their results, with the country they set it for.
        let records = asked.json("records", &[("region", "europe")]);
        assert!(records.items().len() == 1 && records[0]["single"]["holders"][0]["id"] == "2000PERS01");
        assert_eq!(records[0]["average"]["holders"].to_string(), r#"[{"country":"FR","id":"2000ASIA01","name":"Name 2000ASIA01"}]"#);
        // The competitions coming up, their pages; a competition's page and an event's rounds, the final first.
        let page = asked.json("competitions", &[("country", "fr"), ("q", "open"), ("page", "2")]);
        assert!(page["pages"] == 3 && page["items"].items().len() == 3 && page["items"][0]["city"] == "Paris");
        let last = || site.asked().pop().unwrap();
        for part in ["country_iso2=FR", "q=open", "sort=start_date", "page=2"] {
            assert!(last().contains(part), "{}", last());
        }
        // Past: one still under way is left out.
        assert_eq!(asked.json("competitions", &[("status", "past")])["items"].items().len(), 1);
        assert!(last().contains("sort=-end_date"));
        assert_eq!(asked.status("competitions", &[("from", "tomorrow")]), 422);
        let info = asked.json("competitions/Soon", &[]);
        assert!(info["venue"] == "Hall" && info["venueUrl"] == "https://hall.example" && info["results"] == true);
        assert!(info["map"].text().contains("mlat=48.500000") && info.get("details").is_none() && info.get("limit").is_none());
        let rounds = asked.json("competitions/Soon/results/333", &[]);
        assert!(rounds[0]["round"] == "f" && rounds[1]["format"] == "a" && rounds[1]["results"][0]["name"] == "A" && rounds[1]["results"][0]["attempts"].items().len() == 5);
        assert_eq!(asked.status("competitions/Gone", &[]), 404);
    }

    fn asked(site: &str) -> Asked {
        Asked { wca: Wca::at(site, site), attempts: Attempts::default() }
    }

    /// Several asking for the same at once: the source is asked once, and all have its answer.
    #[test]
    fn one_fetch_for_all_who_ask_at_once() {
        let site = fake(|_, _| {
            std::thread::sleep(Duration::from_millis(100));
            Some(r#"[{"id":"France","name":"France","iso2":"FR","continent_id":"_Europe"}]"#.into())
        });
        let asked = asked(&site.origin);
        let together = std::sync::Barrier::new(8);
        std::thread::scope(|scope| {
            for _ in 0..8 {
                scope.spawn(|| {
                    together.wait();
                    assert_eq!(asked.text("countries", &[]).unwrap(), r#"[{"iso2":"FR","name":"France","continent":"europe"}]"#);
                });
            }
        });
        assert_eq!(site.asked().len(), 1);
        assert!(asked.wca.flights().is_empty());
    }

    /// An answer that is not one is refused, never kept; what was kept serves instead, and the source is left alone for a
    /// minute.
    #[test]
    fn an_answer_of_another_shape_is_not_one() {
        let good = Arc::new(std::sync::atomic::AtomicBool::new(true));
        let now_good = good.clone();
        let site = fake(move |path, _| {
            Some(match path {
                "/persons/2010GOOD01/competitions" => "[]".into(),
                "/persons/2010GOOD01/results" if now_good.load(Ordering::Relaxed) => r#"[{"event_id":"333","best":900,"attempts":[900,null]}]"#.into(),
                "/competitions/Blank" => "{}".into(),
                "/competitions/Words" => r#"{"id":"Words","competitor_limit":"120"}"#.into(),
                _ => r#"{"error":"Something went wrong"}"#.into(),
            })
        });
        let asked = asked(&site.origin);
        let results = "persons/2010GOOD01/results";
        let kept = asked.text(results, &[]).unwrap();
        assert!(kept.contains(r#""attempts":[900,0]"#), "{kept}");
        good.store(false, Ordering::Relaxed);
        asked.wca.cache().entries.get_mut("results/2010GOOD01").unwrap().until = 0;
        for _ in 0..3 {
            assert_eq!(asked.text(results, &[]).unwrap(), kept);
        }
        assert_eq!(site.asked().iter().filter(|path| path.ends_with("GOOD01/results")).count(), 2);
        for path in ["countries", "persons/2010ABCD01/results", "competitions", "competitions/Blank", "competitions/Words"] {
            assert_eq!(asked.status(path, &[]), 503, "{path}");
        }
        assert_eq!(asked.wca.cache().entries.len(), 1);
    }

    /// A request answered from what is kept never waits for the sources, and one that is not says so without asking them.
    #[test]
    fn what_is_kept_is_told_apart() {
        let site = fake(|_, _| Some("[]".into()));
        let asked = asked(&site.origin);
        let kept = || asked.wca.answer(&Client::of_kept(&asked.attempts, "ip"), "countries", &query(&[])).map(|_| ()).map_err(|error| error.status);
        assert_eq!(kept(), Err(NOT_KEPT));
        assert!(site.asked().is_empty());
        asked.text("countries", &[]).unwrap();
        assert_eq!(kept(), Ok(()));
    }

    #[test]
    fn pages_and_codes_as_typed() {
        for (text, page) in [("", 0), ("x", 0), ("-3", 0), ("+3", 3), ("7", 7), ("99999999999999999999999", usize::MAX)] {
            assert_eq!(page_of(&query(&[("page", text)])), page, "{text}");
        }
        assert_eq!(region(&query(&[("region", "fr")])).unwrap(), "FR");
        assert!(region(&query(&[("region", "ﬁ")])).is_err() && region(&query(&[("region", "ß")])).is_err());
    }

    /// The cache keeps within its budget, the least recently used going first.
    #[test]
    fn the_cache_keeps_within_its_budget() {
        let (wca, attempts) = (Wca::default(), Attempts::default());
        let client = Client::new(&attempts, "ip");
        let keep = |key: &str| wca.memo(key, HOUR, &client, || Ok(vec![0u8; BUDGET / 4])).unwrap();
        for key in ["a", "b", "c"] {
            keep(key);
        }
        wca.memo::<Text>("a", HOUR, &client, || panic!("a was not kept")).unwrap();
        keep("d");
        let cache = wca.cache();
        assert!(!cache.entries.contains_key("b") && cache.entries.contains_key("a") && cache.size <= BUDGET);
    }

    #[test]
    fn a_venue_may_be_a_link() {
        assert_eq!(link("[Hall](https://hall.example)"), Some(("Hall", "https://hall.example")));
        for bad in ["Hall", "[Hall](ftp://x)", "[Hall](https://a b)", "[Hall](https://a) x", "[Hall] (https://a)", "[Hall](https://)"] {
            assert_eq!(link(bad), None, "{bad}");
        }
    }
}
