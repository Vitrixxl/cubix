//! The WCA (the server's wca/ routes, which keep the WCA's answers an hour): its rankings, its records, its
//! competitions and its people, each in a table of its own under its filters. A person or a competition opens in a
//! dialog (a sheet on a phone), where one leads to the other; the region or the country is chosen in one too.
use crate::ctx::{Ctx, spawn};
use crate::icon;
use crate::kit::{self, tx1};
use crate::page::{Drawer, View, piece};
use crate::press::{Bit, Look, W, galley1, label_at, press};
use crate::swap::{fold, swap};
use crate::task::Task;
use crate::theme::*;
use egui::{Align, Align2, Margin, Rect, Sense, Ui, Vec2, pos2, vec2};
use qbix_core::api::{ApiError, encode};
use qbix_core::time::fmt_time;
use qbix_core::{t, tf};
use serde_json::Value;
use std::collections::{HashMap, HashSet};
use std::time::{Duration, Instant};

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Tab {
    Rankings,
    Records,
    Competitions,
    People,
}

/// What the dialog shows: a person, a competition, or the regions (the countries alone, for the competitions).
#[derive(Debug, Clone, PartialEq)]
pub enum Open {
    Person(Seen),
    Competition(Seen),
    Regions,
}

/// A person or a competition as the row pressed says it: its id, its name, what is under it. It is its dialog's title until
/// the WCA has said more.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Seen {
    id: String,
    name: String,
    sub: String,
}

/// The list on the page, and what it was asked with: it stays while the next one is on its way.
struct List {
    path: String,
    event: String,
    kind: &'static str,
}

#[derive(Debug, Clone)]
pub enum Msg {
    Tab(Tab),
    Kind(&'static str),
    Region(String),
    Status(&'static str),
    Query(String),
    Search,
    Page(i64),
    /// The ranking's page where the account's WCA ID stands.
    Mine,
    Loaded(String, Result<Value, ApiError>),
    Retry(String),
    Open(Open),
    Back,
    Close,
    /// Letters looked for among the countries.
    Find(String),
    /// A competition's results: the event shown.
    Results(String),
}

pub struct Page {
    /// Every answer of the WCA, by its path: a page seen again comes at once.
    loaded: HashMap<String, Result<Value, String>>,
    asked: HashSet<String>,
    /// Since when they are kept.
    since: Instant,
    /// The countries: their code, their name, their continent; and the names by code.
    countries: Vec<(String, String, String)>,
    names: HashMap<String, String>,
    list: Option<List>,
    /// Where the next list comes from (`swap`), and the page of the tab chosen.
    way: Vec2,
    side: f32,
    /// The rounds shown in a competition's dialog, by their path, until the next ones are there.
    rounds: Option<String>,
    /// The way into the dialog's pages: deeper, or back.
    deeper: f32,
    /// The account's own line is to be brought in sight.
    seek: std::cell::Cell<bool>,
    query: String,
    /// The query the list was asked with (the field may have moved on since).
    asked_query: String,
    page: i64,
    /// The person the ranking was asked to show (the account's WCA ID), until another page is chosen.
    person: Option<String>,
    open: Vec<Open>,
    shown: bool,
    find: String,
    results: Option<String>,
}

/// A list comes from under the one it takes the place of, unless what was chosen is beside it.
const UP: Vec2 = Vec2::new(0.0, 1.0);

const WCA: &str = "https://www.worldcubeassociation.org";
/// The WCA's events in its own order.
const EVENTS: [&str; 17] = ["333", "222", "444", "555", "666", "777", "333bf", "333fm", "333oh", "clock", "minx", "pyram", "skewb", "sq1", "444bf", "555bf", "333mbf"];
const CONTINENTS: [(&str, &str); 6] = [("europe", "Europe"), ("north-america", "North America"), ("asia", "Asia"), ("oceania", "Oceania"), ("south-america", "South America"), ("africa", "Africa")];

impl Page {
    pub fn new() -> Self {
        // QBIX_WCA_OPEN opens a person (person:ID), a competition (competition:ID) or the regions (regions:), for the captures.
        let open: Vec<Open> = match std::env::var("QBIX_WCA_OPEN").ok().as_deref().and_then(|o| o.split_once(':')) {
            Some(("person", id)) => vec![Open::Person(Seen { id: id.into(), ..Seen::default() })],
            Some(("competition", id)) => vec![Open::Competition(Seen { id: id.into(), ..Seen::default() })],
            Some(("regions", _)) => vec![Open::Regions],
            _ => vec![],
        };
        Self { loaded: HashMap::new(), asked: HashSet::new(), since: qbix_core::clock::now(), countries: vec![], names: HashMap::new(), list: None, way: UP, side: 1.0, rounds: None, deeper: 1.0, seek: Default::default(), query: String::new(), asked_query: String::new(), page: 1, person: None, shown: !open.is_empty(), open, find: String::new(), results: None }
    }

    fn tab(ctx: &Ctx) -> Tab {
        match ctx.store.settings.pref("wca.tab") {
            Some("records") => Tab::Records,
            Some("competitions") => Tab::Competitions,
            Some("people") => Tab::People,
            _ => Tab::Rankings,
        }
    }

    fn kind(ctx: &Ctx) -> &'static str { if ctx.store.settings.pref("wca.kind") == Some("average") { "average" } else { "single" } }

    /// The rankings' and the records' region: the world, a continent, a country (its ISO code).
    fn region(ctx: &Ctx) -> String { ctx.store.settings.pref("wca.region").unwrap_or("world").to_string() }

    /// The competitions': a country's code, or empty for anywhere.
    fn country(ctx: &Ctx) -> String { ctx.store.settings.pref("wca.country").unwrap_or("").to_string() }

    fn past(ctx: &Ctx) -> bool { ctx.store.settings.pref("wca.status") == Some("past") }

    /// Whether the region being chosen is the competitions' (countries alone).
    fn for_competitions(ctx: &Ctx) -> bool { Self::tab(ctx) == Tab::Competitions }

    fn list_path(&self, ctx: &Ctx, event: &str) -> Option<String> {
        let q = self.asked_query.trim();
        Some(match Self::tab(ctx) {
            Tab::Rankings => {
                let mut p = format!("wca/rankings/{event}/{}?region={}&page={}", Self::kind(ctx), encode(&Self::region(ctx)), self.page);
                if q.chars().count() >= 2 { p += &format!("&q={}", encode(q)) } else if let Some(id) = &self.person { p += &format!("&person={id}") }
                p
            }
            Tab::Records => format!("wca/records?region={}", encode(&Self::region(ctx))),
            Tab::Competitions => {
                let mut p = format!("wca/competitions?status={}&page={}", if Self::past(ctx) { "past" } else { "upcoming" }, self.page);
                let country = Self::country(ctx);
                if !country.is_empty() { p += &format!("&country={country}") }
                if !q.is_empty() { p += &format!("&q={}", encode(q)) }
                p
            }
            Tab::People if q.chars().count() >= 2 => format!("wca/search?q={}", encode(q)),
            Tab::People => return None,
        })
    }

    /// What the page and its dialog need, asked for when it was not yet.
    fn fetch(&mut self, ctx: &Ctx, event: &str) -> Task<Msg> {
        self.follow(ctx, event);
        let mut paths: Vec<String> = vec!["wca/countries".into()];
        paths.extend(self.list_path(ctx, event));
        match self.open.last() {
            Some(Open::Person(Seen { id, .. })) => paths.extend([format!("wca/persons/{id}"), format!("wca/persons/{id}/results")]),
            Some(Open::Competition(Seen { id, .. })) => {
                paths.push(format!("wca/competitions/{id}"));
                if let Some(e) = self.results_event(id) { paths.push(format!("wca/competitions/{id}/results/{e}")) }
            }
            _ => {}
        }
        let tasks: Vec<Task<Msg>> = paths
            .into_iter()
            .filter(|p| self.asked.insert(p.clone()))
            .map(|path| {
                let api = ctx.api();
                let key = path.clone();
                Task::perform(spawn(move || api.get_within::<Value>(&path, 30)), move |r| Msg::Loaded(key, r))
            })
            .collect();
        Task::batch(tasks)
    }

    /// The lists shown are those asked for, once they are there.
    fn follow(&mut self, ctx: &Ctx, event: &str) {
        match self.list_path(ctx, event) {
            None => self.list = None,
            Some(path) if self.loaded.contains_key(&path) && self.list.as_ref().is_none_or(|l| l.path != path) => {
                if self.person.is_some() { self.seek.set(true) }
                self.list = Some(List { path, event: event.to_string(), kind: Self::kind(ctx) });
            }
            _ => {}
        }
        if let Some(Open::Competition(c)) = self.open.last()
            && let Some(path) = self.results_event(&c.id).map(|e| format!("wca/competitions/{}/results/{e}", c.id)).filter(|p| self.loaded.contains_key(p))
        {
            self.rounds = Some(path);
        }
    }

    /// A competition's event whose results are shown: the one chosen, or its first, once its results are posted.
    fn results_event(&self, id: &str) -> Option<String> {
        let v = self.loaded.get(&format!("wca/competitions/{id}"))?.as_ref().ok()?;
        if !v["results"].as_bool().unwrap_or(false) { return None }
        let events: Vec<&str> = v["events"].as_array()?.iter().filter_map(Value::as_str).collect();
        self.results.clone().filter(|e| events.contains(&e.as_str())).or_else(|| events.first().map(|e| e.to_string()))
    }

    pub fn enter(&mut self, ctx: &Ctx, event: &str) -> Task<Msg> {
        // An hour later the WCA may say otherwise.
        let now = qbix_core::clock::now();
        if now.saturating_duration_since(self.since) > Duration::from_secs(3600) {
            self.since = now;
            self.loaded.clear();
            self.asked.clear();
        }
        self.forgive();
        self.fetch(ctx, event)
    }

    /// What failed is asked for again the next time it is needed.
    fn forgive(&mut self) {
        let Self { loaded, asked, .. } = self;
        loaded.retain(|path, r| r.is_ok() || !asked.remove(path));
    }

    pub fn update(&mut self, msg: Msg, ctx: &mut Ctx, event: &str) -> Task<Msg> {
        let set = |ctx: &mut Ctx, key: &str, value: &str| {
            ctx.store.settings.set_pref(key, value);
            ctx.changed();
        };
        match msg {
            Msg::Tab(tab) => {
                self.side = if (tab as u8) < Self::tab(ctx) as u8 { -1.0 } else { 1.0 };
                self.list = None;
                self.way = UP;
                set(ctx, "wca.tab", match tab { Tab::Rankings => "rankings", Tab::Records => "records", Tab::Competitions => "competitions", Tab::People => "people" });
                (self.page, self.person) = (1, None);
                (self.query, self.asked_query) = (String::new(), String::new());
            }
            Msg::Kind(k) => {
                self.way = vec2(if k == "single" { -1.0 } else { 1.0 }, 0.0);
                set(ctx, "wca.kind", k);
                self.page = 1;
            }
            Msg::Region(r) => {
                self.way = UP;
                set(ctx, if Self::for_competitions(ctx) { "wca.country" } else { "wca.region" }, &r);
                self.page = 1;
                self.shown = false;
            }
            Msg::Status(s) => {
                self.way = vec2(if s == "upcoming" { -1.0 } else { 1.0 }, 0.0);
                set(ctx, "wca.status", s);
                self.page = 1;
            }
            Msg::Query(q) => self.query = q,
            Msg::Search => {
                self.way = UP;
                self.asked_query = self.query.trim().to_string();
                (self.page, self.person) = (1, None);
            }
            Msg::Page(p) => {
                self.way = vec2(if p < self.page { -1.0 } else { 1.0 }, 0.0);
                self.page = p.max(1);
                self.person = None;
            }
            Msg::Mine => {
                self.way = UP;
                self.seek.set(true);
                self.person = ctx.store.user.as_ref().and_then(|u| u.wca_id.clone());
                (self.query, self.asked_query) = (String::new(), String::new());
            }
            Msg::Loaded(path, r) => {
                // The ranking asked for a person answers with the page they stand on: that page it is.
                if let Ok(v) = &r && let (Some(p), Some((of, rest))) = (v["page"].as_i64(), path.split_once("&page=")) && let Some((_, person)) = rest.split_once("&person=") {
                    // Unless another list was asked for since.
                    if self.list_path(ctx, event).as_ref() == Some(&path) { self.page = p }
                    for path in [format!("{of}&page={p}"), format!("{of}&page={p}&person={person}")] {
                        self.asked.insert(path.clone());
                        self.loaded.insert(path, Ok(v.clone()));
                    }
                }
                if let (Ok(v), "wca/countries") = (&r, path.as_str()) {
                    self.countries = rows(v).iter().map(|c| (s(c, "iso2"), s(c, "name"), s(c, "continent"))).collect();
                    self.names = self.countries.iter().map(|c| (c.0.clone(), c.1.clone())).collect();
                }
                self.loaded.insert(path, r.map_err(|e| e.message()));
            }
            Msg::Retry(path) => {
                self.loaded.remove(&path);
                self.asked.remove(&path);
            }
            Msg::Open(o) => {
                if o == Open::Regions { self.find.clear() }
                self.forgive();
                if !self.shown { self.open.clear() }
                self.deeper = 1.0;
                if let Open::Competition(_) = o { (self.results, self.rounds) = (None, None) }
                self.open.push(o);
                self.shown = true;
            }
            Msg::Back => {
                // Back from someone to a competition, its event is still the one chosen.
                if let Some(Open::Competition(_)) = self.open.pop() { (self.results, self.rounds) = (None, None) }
                self.deeper = -1.0;
            }
            Msg::Close => self.shown = false,
            Msg::Find(f) => self.find = f,
            Msg::Results(e) => self.results = Some(e),
        }
        self.fetch(ctx, event)
    }

    /// A region's name: the world, a continent's, a country's.
    fn region_name(&self, region: &str) -> String {
        if region == "world" { return t("World") }
        if let Some((_, n)) = CONTINENTS.iter().find(|c| c.0 == region) { return t(n) }
        self.names.get(region).cloned().unwrap_or_else(|| region.to_string())
    }

    /// Where a competition is: its city and its country's name.
    fn place(&self, c: &Value) -> String {
        let code = s(c, "country");
        let country = self.names.get(&code).cloned().unwrap_or(code);
        [s(c, "city"), country].into_iter().filter(|x| !x.is_empty()).collect::<Vec<_>>().join(", ")
    }

    pub fn view<'a>(&'a self, ctx: &'a Ctx, event: &'a str) -> View<'a, Msg> {
        let mut view = View::new(String::new(), move |ui: &mut Ui, out: &mut Vec<Msg>| self.body(ui, ctx, event, out));
        if let Some(open) = self.open.last() {
            let back = (self.open.len() > 1).then_some(Msg::Back);
            // What the row pressed said, until the WCA has answered.
            let seen = |x: &Seen| (if x.name.is_empty() { x.id.clone() } else { x.name.clone() }, Some(x.sub.clone()).filter(|s| !s.is_empty()));
            let (title, sub, wide) = match open {
                Open::Regions => (t(if Self::for_competitions(ctx) { "Country" } else { "Region" }), None, false),
                Open::Person(x) => match self.loaded.get(&format!("wca/persons/{}", x.id)) {
                    Some(Ok(v)) => (latin(v["name"].as_str().unwrap_or(&x.id)), Some(format!("{} · {}", v["countryName"].as_str().unwrap_or(""), x.id)), true),
                    _ => { let (title, sub) = seen(x); (title, sub, true) }
                },
                Open::Competition(x) => match self.loaded.get(&format!("wca/competitions/{}", x.id)) {
                    Some(Ok(v)) => (v["name"].as_str().unwrap_or(&x.id).to_string(), Some(format!("{} · {}", dates(v), self.place(v))), true),
                    _ => { let (title, sub) = seen(x); (title, sub, true) }
                },
            };
            view.drawer = Some(Drawer { wide, open: self.shown, key: "wca".into(), title, sub, back, close: Msg::Close, body: piece(move |ui, out| self.dialog(ui, ctx, out)) });
        }
        view
    }

    fn body(&self, ui: &mut Ui, ctx: &Ctx, event: &str, out: &mut Vec<Msg>) {
        let tab = Self::tab(ctx);
        ui.spacing_mut().item_spacing.y = 14.0;
        let tabs = [(Tab::Rankings, "Rankings"), (Tab::Records, "Records"), (Tab::Competitions, "Competitions"), (Tab::People, "People")];
        let items: Vec<(String, bool)> = tabs.iter().map(|(k, n)| (t(n), *k == tab)).collect();
        if let Some(i) = kit::segments(ui, &items) { out.push(Msg::Tab(tabs[i].0)) }
        swap(ui, "wca-tab", tab as u8, Some(vec2(self.side, 0.0)), |ui| {
            ui.spacing_mut().item_spacing.y = 14.0;
            self.filters(ui, ctx, tab, out);
            self.list(ui, ctx, event, tab, out);
        });
    }

    /// The list under the filters, or its state. The one shown stays until the one asked for is there, unless that takes
    /// long.
    fn list(&self, ui: &mut Ui, ctx: &Ctx, event: &str, tab: Tab, out: &mut Vec<Msg>) {
        let want = self.list_path(ctx, event);
        let late = want.as_ref().is_some_and(|p| !self.loaded.contains_key(p)) && waited(ui, "list") >= SOON;
        let shown = self.list.as_ref().filter(|_| !late);
        let key = match (&want, shown) { (None, _) => "find", (_, Some(l)) => &l.path, _ if late => "late", _ => "soon" };
        // What takes the place of words comes from under them, and words fade.
        swap(ui, ("wca-list", tab as u8), key, shown.map(|_| self.way), |ui| {
            if want.is_none() { return kit::middle(ui, "wca-find", |ui| kit::empty(ui, t("Find a cuber"), t("Their name, or their WCA ID, then Enter."))) }
            let Some(list) = shown else { return if late { kit::middle(ui, "wca-loading", |ui| { kit::small(ui, t("Loading…")); }) } };
            match self.loaded.get(&list.path) {
                Some(Ok(v)) => kit::scroll(ui, &format!("wca-list {}", list.path), |ui| {
                    egui::Frame::new().inner_margin(Margin { right: kit::bar_room(), bottom: 20, ..Margin::ZERO }).show(ui, |ui| {
                        ui.set_width(ui.available_width());
                        ui.spacing_mut().item_spacing.y = 14.0;
                        match tab {
                            Tab::Rankings => self.rankings(ui, ctx, list, v, out),
                            Tab::Records => self.records(ui, ctx, v, out),
                            Tab::Competitions => self.competitions(ui, ctx, v, out),
                            Tab::People => self.people(ui, ctx, v, out),
                        }
                        if !beside(ctx) { self.pages(ui, ctx, out) }
                    });
                }),
                Some(Err(e)) => kit::middle(ui, "wca-error", |ui| {
                    ui.spacing_mut().item_spacing.y = 14.0;
                    kit::empty(ui, t("The WCA cannot be reached."), e.clone());
                    if kit::button(Look::Soft, Some(icon::REFRESH), t("Try again"), false).show(ui).clicked() { out.push(Msg::Retry(list.path.clone())) }
                }),
                None => {}
            }
        });
    }

    /// The pages of the list shown: at the end of the filters' line where the window is wide, else under the list.
    fn pages(&self, ui: &mut Ui, ctx: &Ctx, out: &mut Vec<Msg>) {
        let Some(Ok(v)) = self.list.as_ref().and_then(|l| self.loaded.get(&l.path)) else { return };
        let Some(pages) = v["pages"].as_i64().filter(|_| Self::tab(ctx) == Tab::Competitions || self.asked_query.trim().chars().count() < 2) else { return };
        let ranked = v["ranked"].as_i64().map(|n| tf("{0} ranked", &[&grouped(n)]));
        if beside(ctx) { pager(ui, self.page, pages, ranked, out) } else { ui.allocate_ui(vec2(ui.available_width(), 44.0), |ui| pager(ui, self.page, pages, ranked, out)); }
    }

    /// Over the table: what narrows it. A region (or a country) chosen in its dialog, single or average, past or
    /// upcoming, a name.
    fn filters(&self, ui: &mut Ui, ctx: &Ctx, tab: Tab, out: &mut Vec<Msg>) {
        let phone = ctx.phone;
        let region_button = |ui: &mut Ui, out: &mut Vec<Msg>, width: Option<f32>| {
            let (glyph, name) = if tab == Tab::Competitions {
                let c = Self::country(ctx);
                (icon::MAP_PIN, if c.is_empty() { t("Anywhere") } else { self.region_name(&c) })
            } else {
                (icon::GLOBE, self.region_name(&Self::region(ctx)))
            };
            let bits = vec![Bit::Icon(glyph, 16.0, ink3()), Bit::Text(name, 14.0, 600, ink()), Bit::Fill, Bit::Icon(icon::CHEVRON_DOWN, 15.0, ink3())];
            let mut b = press(Look::Soft, bits).height(if phone { 44.0 } else { 40.0 }).radius(12.0).padding(14.0, 0.0).spacing(8.0).id("wca-region");
            b = b.width(width.map_or(W::Shrink, W::Fixed));
            if b.show(ui).clicked() { out.push(Msg::Open(Open::Regions)) }
        };
        let search = |ui: &mut Ui, out: &mut Vec<Msg>, hint: &str, width: f32| {
            let mut q = self.query.clone();
            let r = ui.allocate_ui(vec2(width, 40.0), |ui| kit::field(ui, hint, &mut q)).inner;
            if r.changed() { out.push(Msg::Query(q)) }
            if r.lost_focus() && (ui.input(|i| i.key_pressed(egui::Key::Enter)) || phone) && self.query.trim() != self.asked_query { out.push(Msg::Search) }
        };
        let mine = ctx.store.user.as_ref().and_then(|u| u.wca_id.clone());
        let me_button = |ui: &mut Ui, out: &mut Vec<Msg>| {
            if mine.is_some() && kit::hint(press(if self.person.is_some() { Look::Tonal } else { Look::Soft }, vec![Bit::Icon(icon::USER, 16.0, if self.person.is_some() { acc_ink() } else { ink2() })]).width(W::Fixed(40.0)).height(40.0).radius(12.0).padding(0.0, 0.0).id("wca-me").show(ui), t("Where I stand")).clicked() {
                out.push(Msg::Mine)
            }
        };
        match tab {
            Tab::Rankings => {
                let kinds = [(t("Single"), Self::kind(ctx) == "single"), (t("Average"), Self::kind(ctx) == "average")];
                if phone {
                    kit::row(ui, 8.0, |ui| {
                        // As wide as their names, which German has long: the region has the rest.
                        let kinds_w = (kinds.iter().map(|k| crate::press::galley(ui, k.0.clone(), 14.0, 600, ink(), f32::INFINITY).size().x).sum::<f32>() + 10.0 + 4.0 * 13.0).max(176.0);
                        let w = ui.available_width() - 8.0 - kinds_w;
                        region_button(ui, out, Some(w));
                        ui.allocate_ui(vec2(kinds_w, 44.0), |ui| if let Some(i) = kit::segments(ui, &kinds) { out.push(Msg::Kind(["single", "average"][i])) });
                    });
                    kit::row(ui, 8.0, |ui| {
                        let w = ui.available_width() - if mine.is_some() { 48.0 } else { 0.0 };
                        search(ui, out, &t("A name in this ranking"), w);
                        me_button(ui, out);
                    });
                } else {
                    kit::row(ui, 10.0, |ui| {
                        region_button(ui, out, None);
                        if let Some(i) = kit::segments(ui, &kinds) { out.push(Msg::Kind(["single", "average"][i])) }
                        search(ui, out, &t("A name in this ranking"), 280.0);
                        me_button(ui, out);
                        if beside(ctx) { self.pages(ui, ctx, out) }
                    });
                }
            }
            Tab::Records => kit::row(ui, 10.0, |ui| region_button(ui, out, phone.then(|| ui.available_width()))),
            Tab::Competitions => {
                let when = [(t("Upcoming"), !Self::past(ctx)), (t("Past"), Self::past(ctx))];
                if phone {
                    kit::row(ui, 8.0, |ui| {
                        // The place has the room its name takes, the segments what is left.
                        let place = Self::country(ctx);
                        let place = if place.is_empty() { t("Anywhere") } else { self.region_name(&place) };
                        let names: f32 = when.iter().map(|k| crate::press::width(ui, &k.0, 14.0, 600)).sum();
                        let when_w = (ui.available_width() - 8.0 - crate::press::width(ui, &place, 14.0, 600) - 78.0).min(196.0).max(names + 40.0);
                        ui.allocate_ui(vec2(when_w, 44.0), |ui| if let Some(i) = kit::segments(ui, &when) { out.push(Msg::Status(["upcoming", "past"][i])) });
                        region_button(ui, out, Some(ui.available_width()));
                    });
                    search(ui, out, &t("A competition's name"), ui.available_width());
                } else {
                    kit::row(ui, 10.0, |ui| {
                        if let Some(i) = kit::segments(ui, &when) { out.push(Msg::Status(["upcoming", "past"][i])) }
                        region_button(ui, out, None);
                        search(ui, out, &t("A competition's name"), 280.0);
                        if beside(ctx) { self.pages(ui, ctx, out) }
                    });
                }
            }
            Tab::People => search(ui, out, &t("Name or WCA ID"), if phone { ui.available_width() } else { 420.0 }),
        }
    }

    fn rankings(&self, ui: &mut Ui, ctx: &Ctx, list: &List, v: &Value, out: &mut Vec<Msg>) {
        let people = rows(&v["rows"]);
        let mine = ctx.store.user.as_ref().and_then(|u| u.wca_id.as_deref());
        let wide = !ctx.phone;
        let single = list.kind == "single";
        let heads = |ui: &mut Ui| head(ui, &[("#", 0.0), (&t("Name"), 1.0)], if wide { Some(t("Country")) } else { None }, &t(if single { "Single" } else { "Average" }));
        if people.is_empty() { return table(ui, |ui| empty_row(ui, t("No one by that name in this ranking"))) }
        tables(ui, ctx, people.len(), heads, |ui, i| {
            let r = &people[i];
            let id = s(r, "id");
            let own = mine == Some(id.as_str());
            if own && self.seek.replace(false) { ui.scroll_to_rect(Rect::from_min_size(ui.cursor().min, vec2(10.0, 48.0)), Some(Align::Center)) }
            let country = s(r, "country");
            if person_row(ui, ("rank", &id), Some(n(r, "rank")), &s(r, "name"), &country, wide.then(|| self.region_name(&country)), &wca_result(&list.event, list.kind, n(r, "best")), own) { out.push(self.someone(r)) }
        });
    }

    /// What opens a person, as their row tells them.
    fn someone(&self, r: &Value) -> Msg {
        let (id, country) = (s(r, "id"), s(r, "country"));
        Msg::Open(Open::Person(Seen { name: latin(&s(r, "name")), sub: if country.is_empty() { id.clone() } else { format!("{} · {id}", self.region_name(&country)) }, id }))
    }

    /// What opens a competition, as its row tells it.
    fn meeting(&self, c: &Value) -> Msg { Msg::Open(Open::Competition(Seen { id: s(c, "id"), name: s(c, "name"), sub: format!("{} · {}", dates(c), self.place(c)) })) }

    fn records(&self, ui: &mut Ui, ctx: &Ctx, v: &Value, out: &mut Vec<Msg>) {
        let phone = ctx.phone;
        let mut records: Vec<&Value> = rows(v).iter().collect();
        records.sort_by_key(|r| EVENTS.iter().position(|e| r["event"].as_str() == Some(e)).unwrap_or(99));
        // On a phone the events' names take two lines, no word of theirs cut: the holders have the rest.
        let first = if phone { records.iter().flat_map(|r| label_of(&s(r, "event")).split(' ').map(|w| crate::press::width(ui, w, 14.0, 500)).collect::<Vec<_>>()).fold(48.0, f32::max) + 28.0 } else { 200.0 };
        let heads = |ui: &mut Ui| {
            let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), 34.0), Sense::hover());
            let each = (rect.width() - first - 16.0) / 2.0;
            for (x, label) in [(rect.left() + 16.0, t("Event")), (rect.left() + first, t("Single")), (rect.left() + first + each, t("Average"))] { label_at(ui.painter(), pos2(x, rect.center().y), Align2::LEFT_CENTER, label, 12.0, 500, ink3()); }
        };
        tables(ui, ctx, records.len(), heads, |ui, i| {
            let r = records[i];
            let ev = s(r, "event");
            let each = (ui.available_width() - first - 16.0) / 2.0;
            // The times, and under them who holds them, on two lines where one is too short.
            let held = ["single", "average"].map(|k| r.get(k).filter(|h| !h.is_null()).map(|held| {
                let names: Vec<String> = rows(&held["holders"]).iter().map(|x| format!("{}\u{a0}{}", s(x, "country"), latin(&s(x, "name")))).collect();
                let room = each - 20.0;
                let who = crate::press::galley(ui, some(ui, &names, 12.0, room, 2), 12.0, 400, ink3(), room);
                (held, galley1(ui, wca_result(&ev, k, n(held, "best")), 15.0, 600, ink(), room), who)
            }));
            let tall = held.iter().flatten().map(|(_, value, who)| value.size().y + who.size().y).fold(0.0, f32::max);
            between(ui);
            let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), (tall + 26.0).max(60.0)), Sense::hover());
            let name = crate::press::galley(ui, label_of(&ev), 14.0, 500, ink(), first - 24.0);
            let nh = name.size().y;
            ui.painter().galley(pos2(rect.left() + 16.0, rect.center().y - nh / 2.0), name, egui::Color32::WHITE);
            for (i, held) in held.into_iter().enumerate() {
                let Some((held, value, who)) = held else { continue };
                let cell = Rect::from_min_size(pos2(rect.left() + first + each * i as f32 - 8.0, rect.top() + 6.0), vec2(each - 4.0, rect.height() - 12.0));
                let response = ui.interact(cell, ui.make_persistent_id(("record", &ev, i)), Sense::click());
                let (h, p) = crate::press::springs(ui, response.id, response.hovered() && !crate::ctx::android(), response.is_pointer_button_down_on());
                ui.painter().rect_filled(cell, 8.0, fade(mix(track(), line2(), p), h.max(p) * 0.7));
                // The two times of an event on one line, whatever their holders take.
                let top = cell.center().y - (tall + 2.0) / 2.0;
                ui.painter().galley(pos2(cell.left() + 8.0, top), value.clone(), egui::Color32::WHITE);
                ui.painter().galley(pos2(cell.left() + 8.0, top + value.size().y + 2.0), who, egui::Color32::WHITE);
                if response.on_hover_cursor(egui::CursorIcon::PointingHand).clicked() && let Some(first) = rows(&held["holders"]).first() { out.push(self.someone(first)) }
            }
        });
    }

    fn competitions(&self, ui: &mut Ui, ctx: &Ctx, v: &Value, out: &mut Vec<Msg>) {
        let items = rows(&v["items"]);
        let wide = !ctx.phone;
        if items.is_empty() { return table(ui, |ui| empty_row(ui, t("No competition found"))) }
        tables(ui, ctx, items.len(), |_| {}, |ui, i| {
            let c = &items[i];
            // A phone has a long name on two lines.
            let name = (!wide).then(|| crate::press::galley(ui, s(c, "name"), 15.0, 600, ink(), ui.available_width() - 108.0));
            let more = name.as_ref().map_or(0.0, |g| g.size().y * (1.0 - 1.0 / g.rows.len().max(1) as f32));
            let (rect, response) = row(ui, ("competition", &s(c, "id")), if wide { 72.0 } else { 76.0 + more }, false);
            if !ui.is_rect_visible(rect) { return }
            let p = ui.painter();
            // Its first day, as a calendar's leaf.
            let leaf = Rect::from_min_size(pos2(rect.left() + 14.0, rect.center().y - 23.0), vec2(46.0, 46.0));
            p.rect_filled(leaf, 10.0, track());
            let (day, month) = day_month(&s(c, "start"));
            label_at(p, pos2(leaf.center().x, leaf.top() + 13.0), Align2::CENTER_CENTER, month.to_uppercase(), 10.0, 600, acc_ink());
            label_at(p, pos2(leaf.center().x, leaf.top() + 30.0), Align2::CENTER_CENTER, day, 17.0, 600, ink());
            let x = leaf.right() + 14.0;
            let days = if wide { label_at(p, pos2(rect.right() - 40.0, rect.center().y), Align2::RIGHT_CENTER, dates(c), 13.0, 500, ink2()).left() } else { rect.right() - 20.0 };
            let room = days - 14.0 - x;
            let name = name.unwrap_or_else(|| galley1(ui, s(c, "name"), 15.0, 600, ink(), room));
            let where_ = galley1(ui, self.place(c), 13.0, 400, ink3(), room);
            let events: Vec<String> = rows(&c["events"]).iter().filter_map(Value::as_str).map(label_of).collect();
            let events = galley1(ui, some(ui, &events, 12.0, room, 1), 12.0, 400, ink3(), room);
            let total = name.size().y + where_.size().y + events.size().y + 4.0;
            let mut y = rect.center().y - total / 2.0;
            for g in [name, where_, events] {
                let h = g.size().y;
                ui.painter().galley(pos2(x, y), g, egui::Color32::WHITE);
                y += h + 2.0;
            }
            kit::icon_at(ui.painter(), pos2(rect.right() - 20.0, rect.center().y), icon::CHEVRON_RIGHT, 15.0, ink3());
            if response.clicked() { out.push(self.meeting(c)) }
        });
    }

    fn people(&self, ui: &mut Ui, ctx: &Ctx, v: &Value, out: &mut Vec<Msg>) {
        let people = rows(v);
        if people.is_empty() { return table(ui, |ui| empty_row(ui, t("No one found"))) }
        tables(ui, ctx, people.len(), |_| {}, |ui, i| {
            let p = &people[i];
            let id = s(p, "id");
            if person_row(ui, ("person", &id), None, &s(p, "name"), &s(p, "country"), None, &id, false) { out.push(self.someone(p)) }
        });
    }

    /// The dialog's page: one deeper comes from the right, and goes back there.
    fn dialog(&self, ui: &mut Ui, ctx: &Ctx, out: &mut Vec<Msg>) {
        let key = format!("{:?}", self.open.last());
        swap(ui, "wca-dialog", key, Some(vec2(self.deeper, 0.0)), |ui| match self.open.last() {
            Some(Open::Regions) => self.regions(ui, ctx, out),
            Some(Open::Person(p)) => self.person(ui, ctx, &p.id, out),
            Some(Open::Competition(c)) => self.competition(ui, ctx, &c.id, out),
            None => {}
        });
    }

    /// The regions: the world and the continents (not for the competitions, which have anywhere instead), then the
    /// countries, narrowed by their name.
    fn regions(&self, ui: &mut Ui, ctx: &Ctx, out: &mut Vec<Msg>) {
        let comps = Self::for_competitions(ctx);
        let current = if comps { Self::country(ctx) } else { Self::region(ctx) };
        ui.spacing_mut().item_spacing.y = 12.0;
        let mut find = self.find.clone();
        if kit::field(ui, &t("A country"), &mut find).changed() { out.push(Msg::Find(find)) }
        let needle = self.find.trim().to_lowercase();
        let choice = |ui: &mut Ui, code: &str, name: String, on: bool| -> bool {
            let badge = code.len() == 2;
            let mut bits = vec![];
            if badge { bits.push(code_bit(code.to_string())) }
            bits.extend([Bit::Text(name, 15.0, if on { 600 } else { 500 }, if on { ink() } else { ink2() }), Bit::Fill, Bit::Icon(icon::CHECK, 15.0, if on { acc_ink() } else { Color::TRANSPARENT })]);
            press(Look::Tab { on }, bits).width(W::Fill).height(44.0).radius(10.0).padding(12.0, 0.0).spacing(12.0).id(("region", code.to_string())).show(ui).clicked()
        };
        kit::scroll(ui, "wca-regions", |ui| {
            ui.spacing_mut().item_spacing.y = 2.0;
            if needle.is_empty() {
                let (code, name) = if comps { ("", t("Anywhere")) } else { ("world", t("World")) };
                if choice(ui, code, name, current == code) { out.push(Msg::Region(code.into())) }
                if !comps {
                    ui.add_space(10.0);
                    kit::label(ui, t("Continents"));
                    ui.add_space(4.0);
                    for (code, name) in CONTINENTS {
                        if choice(ui, code, t(name), current == code) { out.push(Msg::Region(code.into())) }
                    }
                }
                ui.add_space(10.0);
                kit::label(ui, t("Countries"));
                ui.add_space(4.0);
            }
            fold(ui, "wca-countries", self.countries.is_empty(), |ui| {
                ui.spacing_mut().item_spacing.y = 2.0;
                if self.countries.is_empty() { waiting(ui, "countries") }
                for (code, name, _) in self.countries.iter().filter(|c| needle.is_empty() || c.1.to_lowercase().contains(&needle) || c.0.to_lowercase() == needle) {
                    // One out of sight takes its room and nothing more.
                    if !ui.is_rect_visible(Rect::from_min_size(ui.cursor().min, vec2(10.0, 44.0))) {
                        ui.allocate_space(vec2(ui.available_width(), 44.0));
                        continue;
                    }
                    if choice(ui, code, name.clone(), current == *code) { out.push(Msg::Region(code.clone())) }
                }
            });
        });
    }

    /// A person: their medals and records set, their personal records with their ranks, their competitions.
    fn person(&self, ui: &mut Ui, ctx: &Ctx, id: &str, out: &mut Vec<Msg>) {
        let path = format!("wca/persons/{id}");
        swap(ui, ("wca-person", id), self.loaded.get(&path).map(Result::is_ok), None, |ui| {
            let Some(v) = self.loaded_or_status(ui, &path, out) else { return };
            let phone = ctx.phone;
            kit::scroll(ui, &format!("wca-person {id}"), |ui| {
                ui.spacing_mut().item_spacing.y = 22.0;
                let medals = &v["medals"];
                let set = &v["recordsSet"];
                kit::rows(ui, |ui| {
                    kit::line(t("Competitions")).value(grouped(n(v, "competitions"))).show(ui);
                    // Each medal's count after a disc of its colour; the records set, world, continent, nation.
                    kit::line(t("Medals")).right(|ui| {
                        ui.spacing_mut().item_spacing.x = 14.0;
                        for (k, rank) in [("gold", 1), ("silver", 2), ("bronze", 3)] {
                            let count = grouped(n(medals, k));
                            let w = crate::press::galley(ui, count.clone(), 15.0, 600, ink(), f32::INFINITY).size().x + 24.0;
                            let (r, _) = ui.allocate_exact_size(vec2(w, 24.0), Sense::hover());
                            medal_disc(ui.painter(), pos2(r.left() + 8.0, r.center().y), rank, 8.0);
                            label_at(ui.painter(), pos2(r.right(), r.center().y), Align2::RIGHT_CENTER, count, 15.0, 600, ink());
                        }
                    }).show(ui);
                    kit::line(t("Records")).value(format!("{} WR · {} CR · {} NR", n(set, "world"), n(set, "continental"), n(set, "national"))).show(ui);
                });
                // Over what comes later under it, which would push it away.
                if kit::button(Look::Soft, Some(icon::EXTERNAL_LINK), t("Open on the WCA's site"), false).show(ui).clicked() { crate::ctx::open_url(&format!("{WCA}/persons/{id}")); }
                kit::sec(ui, t("Personal records"), None, |ui| table(ui, |ui| personal(ui, phone, v)));
                let history = self.loaded.get(&format!("wca/persons/{id}/results")).and_then(|r| r.as_ref().ok());
                fold(ui, ("wca-history", id), history.is_some(), |ui| {
                    let Some(comps) = history.map(|h| rows(&h["competitions"])) else { return };
                    let mut aside = |ui: &mut Ui| kit::aside(ui, comps.len().to_string());
                    kit::sec(ui, t("Competitions"), Some(&mut aside), |ui| table(ui, |ui| for c in comps.iter().take(60) {
                        let (rect, response) = row(ui, ("person-competition", &s(c, "id")), 56.0, false);
                        if !ui.is_rect_visible(rect) { continue }
                        let room = rect.width() - 16.0 - if phone { 34.0 } else { 140.0 };
                        let name = galley1(ui, s(c, "name"), 14.0, 600, ink(), room);
                        let sub = galley1(ui, if phone { format!("{} · {}", dates(c), self.place(c)) } else { self.place(c) }, 12.0, 400, ink3(), room);
                        let top = rect.center().y - (name.size().y + sub.size().y + 2.0) / 2.0;
                        let h1 = name.size().y;
                        ui.painter().galley(pos2(rect.left() + 16.0, top), name, egui::Color32::WHITE);
                        ui.painter().galley(pos2(rect.left() + 16.0, top + h1 + 2.0), sub, egui::Color32::WHITE);
                        if !phone { label_at(ui.painter(), pos2(rect.right() - 40.0, rect.center().y), Align2::RIGHT_CENTER, dates(c), 13.0, 500, ink2()); }
                        kit::icon_at(ui.painter(), pos2(rect.right() - 20.0, rect.center().y), icon::CHEVRON_RIGHT, 15.0, ink3());
                        if response.clicked() { out.push(self.meeting(c)) }
                    }));
                });
            });
        });
    }

    /// A competition: where and when, its events, and once posted its results, round by round.
    fn competition(&self, ui: &mut Ui, ctx: &Ctx, id: &str, out: &mut Vec<Msg>) {
        let path = format!("wca/competitions/{id}");
        swap(ui, ("wca-competition", id), self.loaded.get(&path).map(Result::is_ok), None, |ui| {
            let Some(v) = self.loaded_or_status(ui, &path, out) else { return };
            kit::scroll(ui, &format!("wca-competition {id}"), |ui| {
                ui.spacing_mut().item_spacing.y = 22.0;
                kit::rows(ui, |ui| {
                    let venue = s(v, "venue");
                    if !venue.is_empty() { kit::line(venue).sub(s(v, "address")).show(ui); }
                    kit::line(t("Events")).sub(rows(&v["events"]).iter().filter_map(Value::as_str).map(label_of).collect::<Vec<_>>().join(", ")).show(ui);
                    if n(v, "limit") > 0 { kit::line(t("Competitors")).value(tf("{0} at most", &[&n(v, "limit")])).show(ui); }
                });
                kit::row(ui, 8.0, |ui| {
                    if kit::button(Look::Primary, Some(icon::EXTERNAL_LINK), t("Open on the WCA's site"), false).show(ui).clicked() { crate::ctx::open_url(&s(v, "url")); }
                    let map = s(v, "map");
                    if !map.is_empty() && kit::button(Look::Soft, Some(icon::MAP_PIN), t("Map"), false).show(ui).clicked() { crate::ctx::open_url(&map); }
                });
                let Some(event) = self.results_event(id) else { return };
                kit::sec(ui, t("Results"), None, |ui| {
                    ui.spacing_mut().item_spacing.y = 14.0;
                    let events: Vec<&str> = rows(&v["events"]).iter().filter_map(Value::as_str).collect();
                    let items: Vec<(String, bool)> = events.iter().map(|e| (label_of(e), *e == event)).collect();
                    if let Some(i) = kit::pills(ui, &items) { out.push(Msg::Results(events[i].to_string())) }
                    // The rounds shown stay until those asked for are there.
                    let wanted = format!("wca/competitions/{id}/results/{event}");
                    let path = self.rounds.clone().unwrap_or(wanted);
                    fold(ui, ("wca-rounds", id), (&path, self.loaded.contains_key(&path)), |ui| {
                        ui.spacing_mut().item_spacing.y = 14.0;
                        if let Some(rounds) = self.loaded_or_status(ui, &path, out) { self.rounds_of(ui, ctx.phone, path.rsplit('/').next().unwrap_or(""), rounds, out) }
                    });
                });
            });
        });
    }

    /// An event's results at a competition, round by round.
    fn rounds_of(&self, ui: &mut Ui, phone: bool, event: &str, rounds: &Value, out: &mut Vec<Msg>) {
        for round in rows(rounds) {
            let format = s(round, "format");
            let averaged = matches!(format.as_str(), "a" | "m");
            kit::label(ui, format!("{} · {}", round_name(&s(round, "round")), format_name(&format)));
            table(ui, |ui| for (k, r) in rows(&round["results"]).iter().enumerate() {
                let (rect, response) = row(ui, ("result", &s(r, "id"), k), if phone { 56.0 } else { 46.0 }, false);
                if !ui.is_rect_visible(rect) { continue }
                let main = if averaged { wca_result(event, "average", n(r, "average")) } else { wca_result(event, "single", n(r, "best")) };
                let p = ui.painter();
                rank_mark(p, pos2(rect.left() + 28.0, rect.center().y), n(r, "pos"));
                let x = rect.left() + 52.0;
                let y = rect.center().y - if phone { 9.0 } else { 0.0 };
                let value = label_at(p, pos2(rect.right() - 16.0, y), Align2::RIGHT_CENTER, main, 14.0, 600, ink());
                let code = code_at(p, pos2(x, y), &s(r, "country"));
                // The attempts in columns, a time under the other: before the result, or on a phone under the name.
                let attempts: Vec<String> = rows(&r["attempts"]).iter().filter_map(Value::as_i64).filter(|x| *x != 0).map(|x| wca_result(event, "single", x)).collect();
                let each = if phone { ((rect.right() - 16.0 - x) / 5.0).min(62.0) } else { 54.0 };
                let end = if phone { x + each * attempts.len() as f32 } else { rect.right() - 100.0 };
                for (i, a) in attempts.iter().rev().enumerate() {
                    let g = galley1(ui, a.clone(), 12.0, 400, ink3(), each - 4.0);
                    let at = if phone { pos2(x + each * (attempts.len() - 1 - i) as f32, rect.center().y + 10.0) } else { pos2(end - each * i as f32 - g.size().x, y) };
                    ui.painter().galley(pos2(at.x, at.y - g.size().y / 2.0), g, egui::Color32::WHITE);
                }
                let room = if phone { value.left() } else { end - each * attempts.len() as f32 } - code.right() - 18.0;
                let name = galley1(ui, latin(&s(r, "name")), 14.0, 600, ink(), room.max(40.0));
                ui.painter().galley(pos2(code.right() + 8.0, y - name.size().y / 2.0), name, egui::Color32::WHITE);
                if response.clicked() { out.push(self.someone(r)) }
            });
        }
    }

    /// What was loaded at `path`, or its state drawn instead (loading, or failed with a way to try again).
    fn loaded_or_status<'v>(&'v self, ui: &mut Ui, path: &str, out: &mut Vec<Msg>) -> Option<&'v Value> {
        match self.loaded.get(path) {
            Some(Ok(v)) => return Some(v),
            Some(Err(e)) => {
                ui.spacing_mut().item_spacing.y = 12.0;
                kit::small(ui, e.clone());
                if kit::button(Look::Soft, Some(icon::REFRESH), t("Try again"), false).show(ui).clicked() { out.push(Msg::Retry(path.to_string())) }
            }
            None => waiting(ui, path),
        }
        None
    }
}

/// How long an answer is waited for before the page says so: most come sooner, and a word that shows for that long is a
/// flicker.
const SOON: f64 = 0.35;

/// How long `what` has been waited for, drawn at each frame since.
fn waited(ui: &Ui, what: &str) -> f64 {
    let id = egui::Id::unique(("wca-waits", what));
    let (now, frame) = (ui.input(|i| i.time), ui.ctx().cumulative_frame_nr());
    let since = ui.data_mut(|d| {
        let kept = d.get_temp_mut_or_insert_with(id, || (now, frame));
        if kept.1 + 1 < frame { kept.0 = now }
        kept.1 = frame;
        kept.0
    });
    if now - since < SOON { ui.ctx().request_repaint() }
    now - since
}

/// "Loading…", once it is worth saying.
fn waiting(ui: &mut Ui, what: &str) {
    let on = waited(ui, what) >= SOON;
    let k = kit::glide(ui.ctx(), egui::Id::unique(("wca-loading", what)), 0.0, Some(on as u8 as f32), crate::spring::Spring::smooth).clamp(0.0, 1.0);
    ui.scope(|ui| {
        ui.multiply_opacity(k);
        kit::small(ui, t("Loading…"));
    });
}

/// The items of an answer.
fn rows(v: &Value) -> &[Value] { v.as_array().map_or(&[], Vec::as_slice) }

/// Whether the window has room for the pages at the end of the filters' line.
fn beside(ctx: &Ctx) -> bool { !ctx.phone && ctx.width >= 1080.0 }

/// Whether the window has room for a list in two columns.
fn two(ctx: &Ctx) -> bool { !ctx.phone && ctx.width >= 1240.0 }

/// `n` lines in a card, or in two side by side where there is room, the first half in the first; `head` over each.
fn tables(ui: &mut Ui, ctx: &Ctx, n: usize, mut head: impl FnMut(&mut Ui), mut line: impl FnMut(&mut Ui, usize)) {
    if !two(ctx) || n < 2 {
        let w = if two(ctx) { (ui.available_width() - 20.0) / 2.0 } else { ui.available_width() };
        return drop(ui.vertical(|ui| {
            ui.set_width(w);
            table(ui, |ui| {
                head(ui);
                for i in 0..n { line(ui, i) }
            })
        }));
    }
    let w = (ui.available_width() - 20.0) / 2.0;
    let half = n.div_ceil(2);
    ui.horizontal_top(|ui| {
        ui.spacing_mut().item_spacing.x = 20.0;
        for part in [0..half, half..n] {
            ui.vertical(|ui| {
                ui.set_width(w);
                table(ui, |ui| {
                    head(ui);
                    for i in part { line(ui, i) }
                })
            });
        }
    });
}

/// A person's records, event by event. The desktop has room for the three ranks of each; a phone shows the best of them
/// under its time. Each column of figures ends under its name.
fn personal(ui: &mut Ui, phone: bool, v: &Value) {
    let cols: &[(&str, f32)] = if phone { &[("Event", 0.36), ("Single", 0.32), ("Average", 0.32)] } else { &[("Event", 1.5), ("Single", 0.9), ("NR", 0.75), ("CR", 0.75), ("WR", 0.75), ("Average", 1.0), ("NR", 0.75), ("CR", 0.75), ("WR", 0.75)] };
    let total: f32 = cols.iter().map(|c| c.1).sum();
    let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), 34.0), Sense::hover());
    let inner = rect.shrink2(vec2(16.0, 0.0));
    let ends: Vec<f32> = cols.iter().scan(inner.left(), |x, c| { *x += inner.width() * c.1 / total; Some(*x) }).collect();
    let cell = |p: &egui::Painter, i: usize, y: f32, what: String, size: f32, weight: u16, colour: Color| {
        let (x, anchor) = if i == 0 { (inner.left(), Align2::LEFT_CENTER) } else { (ends[i], Align2::RIGHT_CENTER) };
        label_at(p, pos2(x, y), anchor, what, size, weight, colour);
    };
    for (i, (label, _)) in cols.iter().enumerate() { cell(ui.painter(), i, rect.center().y, if label.len() > 2 { t(label) } else { label.to_string() }, 12.0, 500, ink3()) }
    let Some(records) = v["records"].as_object() else { return };
    for ev in EVENTS {
        let Some(r) = records.get(ev) else { continue };
        between(ui);
        let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), if phone { 52.0 } else { 42.0 }), Sense::hover());
        let (y, p) = (rect.center().y, ui.painter());
        cell(p, 0, y, label_of(ev), 14.0, 500, ink());
        for (j, k) in ["single", "average"].into_iter().enumerate() {
            let Some(x) = r.get(k).filter(|x| !x.is_null()) else { continue };
            let time = wca_result(ev, k, n(x, "best"));
            let [nr, cr, wr] = ["country_rank", "continent_rank", "world_rank"].map(|k| n(x, k));
            if phone {
                cell(p, 1 + j, y - 8.0, time, 14.0, 600, ink());
                let (what, value) = if wr <= 100 { ("WR", wr) } else if cr <= 100 { ("CR", cr) } else { ("NR", nr) };
                cell(p, 1 + j, y + 10.0, format!("{what} {}", grouped(value)), 12.0, 500, rank_colour(value));
            } else {
                let base = 1 + j * 4;
                cell(p, base, y, time, 14.0, 600, ink());
                for (m, value) in [nr, cr, wr].into_iter().enumerate() { cell(p, base + 1 + m, y, grouped(value), 13.0, 500, rank_colour(value)) }
            }
        }
    }
}

/// A list of its own: a card, its rows reaching its edges, a hairline between them.
fn table(ui: &mut Ui, add: impl FnOnce(&mut Ui)) {
    egui::Frame::new().fill(sunken().into()).corner_radius(16).show(ui, |ui| {
        ui.set_width(ui.available_width());
        ui.spacing_mut().item_spacing.y = 0.0;
        add(ui);
    });
}

/// The hairline between a table's line and the one over it: none at its rounded ends.
fn between(ui: &mut Ui) { if ui.min_rect().height() > 0.5 { kit::rule(ui) } }

/// As many of `all` as `lines` of `room` hold, then how many are left out ("3×3, 2×2 +4"): nothing is cut in its middle.
fn some(ui: &Ui, all: &[String], size: f32, room: f32, lines: usize) -> String {
    let said = |k: usize| if k == all.len() { all.join(", ") } else { format!("{} +{}", all[..k].join(", "), all.len() - k) };
    let fits = |s: &str| if lines == 1 { crate::press::width(ui, s, size, 400) <= room } else { crate::press::galley(ui, s, size, 400, ink3(), room).rows.len() <= lines };
    (1..=all.len()).rev().map(&said).find(|s| fits(s)).unwrap_or_else(|| if all.is_empty() { String::new() } else { said(1) })
}

/// The table's head: its columns' names (the first two from the left, a third in the middle on the desktop), the
/// result's at the right.
fn head(ui: &mut Ui, left: &[(&str, f32)], middle: Option<String>, right: &str) {
    let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), 34.0), Sense::hover());
    let p = ui.painter();
    let y = rect.center().y;
    label_at(p, pos2(rect.left() + 16.0, y), Align2::LEFT_CENTER, left[0].0, 12.0, 500, ink3());
    if let Some((name, _)) = left.get(1) { label_at(p, pos2(rect.left() + 60.0, y), Align2::LEFT_CENTER, *name, 12.0, 500, ink3()); }
    if let Some(m) = middle { label_at(p, pos2(rect.right() - 340.0, y), Align2::LEFT_CENTER, m, 12.0, 500, ink3()); }
    label_at(p, pos2(rect.right() - 16.0, y), Align2::RIGHT_CENTER, right, 12.0, 500, ink3());
}

/// A row of a table to press: lit under the pointer, darker pressed, tinted with the accent when `on`.
fn row(ui: &mut Ui, id: impl std::hash::Hash + std::fmt::Debug, height: f32, on: bool) -> (Rect, egui::Response) {
    between(ui);
    let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), height), Sense::hover());
    let response = ui.interact(rect, ui.make_persistent_id(id), Sense::click()).on_hover_cursor(egui::CursorIcon::PointingHand);
    let (h, p) = crate::press::springs(ui, response.id, response.hovered() && !crate::ctx::android(), response.is_pointer_button_down_on());
    let fill = if on { acc_tint() } else { fade(mix(track(), line2(), p), h.max(p) * 0.7) };
    ui.painter().rect_filled(rect, 0.0, fill);
    (rect, response)
}

fn empty_row(ui: &mut Ui, what: String) {
    let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), 64.0), Sense::hover());
    label_at(ui.painter(), rect.center(), Align2::CENTER_CENTER, what, 14.0, 400, ink3());
}

/// A person in a table: their rank (a medal's colour for the three first), their country's code, their name, the
/// country's name on the desktop, what is said of them at the right. True when pressed.
#[allow(clippy::too_many_arguments)]
fn person_row(ui: &mut Ui, id: impl std::hash::Hash + std::fmt::Debug, rank: Option<i64>, name: &str, country: &str, country_name: Option<String>, right: &str, mine: bool) -> bool {
    let (rect, response) = row(ui, id, 48.0, mine);
    // A row scrolled out of sight takes its room and nothing more.
    if !ui.is_rect_visible(rect) { return false }
    let p = ui.painter();
    let y = rect.center().y;
    let x = if let Some(r) = rank {
        rank_mark(p, pos2(rect.left() + 28.0, y), r);
        rect.left() + 60.0
    } else {
        rect.left() + 16.0
    };
    let value = label_at(p, pos2(rect.right() - 16.0, y), Align2::RIGHT_CENTER, right, 14.0, 600, ink());
    let code = code_at(p, pos2(x, y), country);
    let name_room = if country_name.is_some() { rect.right() - 340.0 - code.right() - 20.0 } else { value.left() - code.right() - 20.0 };
    let g = galley1(ui, latin(name), 14.0, 600, ink(), name_room.max(40.0));
    let gh = g.size().y;
    ui.painter().galley(pos2(code.right() + 8.0, y - gh / 2.0), g, egui::Color32::WHITE);
    if let Some(c) = country_name {
        let g = galley1(ui, c, 13.0, 400, ink3(), 200.0);
        let gh = g.size().y;
        ui.painter().galley(pos2(rect.right() - 340.0, y - gh / 2.0), g, egui::Color32::WHITE);
    }
    response.clicked()
}

/// A medal's colours (its disc, what is written on it), for the three first.
fn medal(rank: i64) -> Option<(Color, Color)> {
    match rank {
        1 => Some((Color::from_rgb8(0xe2, 0xb5, 0x4a), Color::from_rgb8(0x2a, 0x1c, 0x00))),
        2 => Some((Color::from_rgb8(0xbf, 0xc4, 0xce), Color::from_rgb8(0x1d, 0x22, 0x30))),
        3 => Some((Color::from_rgb8(0xc0, 0x8a, 0x62), Color::from_rgb8(0x2a, 0x14, 0x05))),
        _ => None,
    }
}

fn medal_disc(p: &egui::Painter, at: egui::Pos2, rank: i64, radius: f32) {
    if let Some((bg, _)) = medal(rank) { p.circle_filled(at, radius, bg); }
}

/// A rank: a disc of a medal's colour for the three first, the number alone after.
fn rank_mark(p: &egui::Painter, at: egui::Pos2, rank: i64) {
    match medal(rank) {
        Some((bg, fg)) => {
            p.circle_filled(at, 12.0, bg);
            label_at(p, at, Align2::CENTER_CENTER, rank.to_string(), 12.0, 700, fg);
        }
        None => {
            label_at(p, at, Align2::CENTER_CENTER, grouped(rank), 13.0, 500, ink3());
        }
    }
}

/// A country's ISO code in its small box, from `at` (its left middle); the box's rect.
fn code_at(p: &egui::Painter, at: egui::Pos2, code: &str) -> Rect {
    if code.len() != 2 { return Rect::from_min_size(at, vec2(0.0, 0.0)) }
    let rect = Rect::from_min_size(pos2(at.x, at.y - 9.0), vec2(26.0, 18.0));
    p.rect_filled(rect, 5.0, track());
    label_at(p, rect.center(), Align2::CENTER_CENTER, code, 10.0, 600, ink2());
    rect
}

fn code_bit(code: String) -> Bit {
    Bit::Paint(vec2(26.0, 18.0), Box::new(move |p: &egui::Painter, r: Rect| { code_at(p, r.left_center(), &code); }))
}

/// A rank's colour: the accent in the hundred first, muted after.
fn rank_colour(rank: i64) -> Color { if rank > 0 && rank <= 100 { acc_ink() } else { ink3() } }

/// The pages: the one shown and what they are out of, the way back and on at the right.
fn pager(ui: &mut Ui, page: i64, pages: i64, total: Option<String>, out: &mut Vec<Msg>) {
    let of = tf("Page {0} of {1}", &[&page, &grouped(pages)]);
    let (w, h) = if kit::phone() { (48.0, 44.0) } else { (40.0, 40.0) };
    ui.with_layout(egui::Layout::right_to_left(Align::Center), |ui| {
        ui.spacing_mut().item_spacing.x = 6.0;
        let arrow = |g| press(Look::Soft, vec![Bit::Icon(g, 16.0, ink2())]).width(W::Fixed(w)).height(h).radius(12.0).padding(0.0, 0.0);
        if arrow(icon::CHEVRON_RIGHT).enabled(page < pages).id("wca-next").show(ui).clicked() { out.push(Msg::Page(page + 1)) }
        if arrow(icon::CHEVRON_LEFT).enabled(page > 1).id("wca-previous").show(ui).clicked() { out.push(Msg::Page(page - 1)) }
        ui.add_space(8.0);
        // How many they are out of, where there is room to say it.
        let full = total.map(|t| format!("{of} · {t}")).filter(|s| crate::press::width(ui, s, 13.0, 500) <= ui.available_width());
        tx1(ui, full.unwrap_or(of), 13.0, 500, ink3());
    });
}

fn s(x: &Value, k: &str) -> String { x.get(k).and_then(Value::as_str).unwrap_or("").to_string() }

fn n(x: &Value, k: &str) -> i64 { x.get(k).and_then(Value::as_i64).unwrap_or(0) }

fn label_of(event: &str) -> String { crate::challenges::label_of(event) }

/// A name as the WCA writes it, its native script aside ("Yiheng Wang (王艺衡)" → "Yiheng Wang"): the app's font has
/// no glyph for it.
fn latin(name: &str) -> String {
    match name.rfind(" (") {
        Some(i) if name.ends_with(')') && name[i..].chars().any(|c| c as u32 > 0x2FF) => name[..i].to_string(),
        _ => name.to_string(),
    }
}

/// A number with its thousands apart: 293 848.
pub fn grouped(v: i64) -> String {
    let digits = v.abs().to_string();
    let mut out = String::new();
    for (i, c) in digits.chars().enumerate() {
        if i > 0 && (digits.len() - i) % 3 == 0 { out.push('\u{202f}') }
        out.push(c);
    }
    if v < 0 { format!("-{out}") } else { out }
}

/// "2026-12-17" as its day and its month's short name.
fn day_month(date: &str) -> (String, String) {
    let mut parts = date.split('-').skip(1);
    let month = parts.next().and_then(|m| m.parse::<usize>().ok()).filter(|m| (1..=12).contains(m)).map_or_else(String::new, |m| t(qbix_core::date::MONTHS[m - 1]));
    let day = parts.next().and_then(|d| d.parse::<u32>().ok()).map_or_else(String::new, |d| d.to_string());
    (day, month)
}

/// A competition's days: "17 Dec", "17 – 18 Dec", "30 Nov – 1 Dec".
fn dates(c: &Value) -> String {
    let (start, end) = (s(c, "start"), s(c, "end"));
    let ((d1, m1), (d2, m2)) = (day_month(&start), day_month(&end));
    let year = start.get(..4).filter(|y| *y != qbix_core::date::iso(qbix_core::store::now_ms() as i64).get(..4).unwrap_or("")).map(|y| format!(" {y}")).unwrap_or_default();
    if start == end || end.is_empty() { format!("{d1} {m1}{year}") } else if m1 == m2 { format!("{d1} – {d2} {m1}{year}") } else { format!("{d1} {m1} – {d2} {m2}{year}") }
}

fn round_name(id: &str) -> String {
    t(match id {
        "f" | "c" => "Final",
        "1" | "d" => "First round",
        "2" | "e" => "Second round",
        "3" | "g" => "Semi-final",
        "0" | "h" => "Qualification",
        _ => "Round",
    })
}

fn format_name(id: &str) -> String {
    match id {
        "a" => t("Average of 5"),
        "m" => t("Mean of 3"),
        "1" | "2" | "3" => tf("Best of {0}", &[&id]),
        _ => String::new(),
    }
}

/// A WCA result as the WCA writes it (centiseconds; moves for Fewest Moves; cubes for Multi-Blind).
pub fn wca_result(event: &str, kind: &str, value: i64) -> String {
    match value {
        -1 => return "DNF".into(),
        -2 => return "DNS".into(),
        v if v <= 0 => return "–".into(),
        _ => {}
    }
    if event == "333fm" { return if kind == "single" { value.to_string() } else { format!("{:.2}", value as f64 / 100.0) } }
    if event == "333mbf" {
        let missed = value % 100;
        let seconds = (value / 100) % 100_000;
        let solved = 99 - value / 10_000_000 + missed;
        return format!("{solved}/{} {}:{:02}", solved + missed, seconds / 60, seconds % 60);
    }
    fmt_time(Some(value as f64 * 10.0))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_dates_numbers() {
        assert_eq!(latin("Yiheng Wang (王艺衡)"), "Yiheng Wang");
        assert_eq!(latin("Max Park"), "Max Park");
        assert_eq!(latin("Jean (JJ) Dupont"), "Jean (JJ) Dupont");
        assert_eq!(grouped(293848), "293\u{202f}848");
        assert_eq!(grouped(5), "5");
        assert_eq!(day_month("2026-12-07").0, "7");
        assert_eq!(wca_result("333", "single", 251), "2.51");
    }

    #[test]
    fn a_late_or_failed_answer_leaves_the_page_as_it_is() {
        let mut ctx = Ctx::new(qbix_core::store::Store::memory());
        ctx.store.settings.server = "http://127.0.0.1:9".into();
        ctx.store.user = Some(serde_json::from_value(serde_json::json!({ "id": "a", "username": "a", "wcaId": "2020TEST01" })).unwrap());
        let mut p = Page::new();
        let _ = p.update(Msg::Mine, &mut ctx, "333");
        let asked = p.list_path(&ctx, "333").unwrap();
        assert!(asked.ends_with("&page=1&person=2020TEST01"), "{asked}");
        // Another tab, then the answer: its page is not the tab's.
        let _ = p.update(Msg::Tab(Tab::Competitions), &mut ctx, "333");
        let _ = p.update(Msg::Loaded(asked, Ok(serde_json::json!({ "page": 12, "rows": [] }))), &mut ctx, "333");
        assert_eq!(p.page, 1);
        assert!(p.loaded.contains_key("wca/rankings/333/single?region=world&page=12"));
        // The countries did not come: they are asked for again as their list opens.
        let _ = p.update(Msg::Loaded("wca/countries".into(), Err(ApiError::Status(502, String::new()))), &mut ctx, "333");
        assert!(p.update(Msg::Find("f".into()), &mut ctx, "333").0.is_empty());
        assert_eq!(p.update(Msg::Open(Open::Regions), &mut ctx, "333").0.len(), 1);
    }

    #[test]
    fn a_competition_come_back_to_shows_the_event_chosen() {
        let mut ctx = Ctx::new(qbix_core::store::Store::memory());
        ctx.store.settings.server = "http://127.0.0.1:9".into();
        let mut p = Page::new();
        for m in [Msg::Open(Open::Competition(Seen::default())), Msg::Results("444".into()), Msg::Open(Open::Person(Seen::default())), Msg::Back] { let _ = p.update(m, &mut ctx, "333"); }
        assert_eq!(p.results.as_deref(), Some("444"));
        let _ = p.update(Msg::Back, &mut ctx, "333");
        assert_eq!(p.results, None);
    }
}
