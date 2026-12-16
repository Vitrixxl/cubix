//! The WCA (the server's wca/ routes, which keep the WCA's answers an hour): its rankings, its records, its
//! competitions and its people, each in a table of its own under its filters. A person or a competition opens in a
//! dialog (a sheet on a phone), where one leads to the other; the region or the country is chosen in one too.
use crate::ctx::{Ctx, spawn};
use crate::icon;
use crate::kit::{self, tx1};
use crate::page::{Drawer, View, piece};
use crate::press::{Bit, Look, W, galley1, label_at, press};
use crate::task::Task;
use crate::theme::*;
use egui::{Align, Align2, Margin, Rect, Sense, Ui, pos2, vec2};
use qbix_core::api::{ApiError, encode};
use qbix_core::time::fmt_time;
use qbix_core::{t, tf};
use serde_json::Value;
use std::collections::{HashMap, HashSet};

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
    Person(String),
    Competition(String),
    Regions,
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

const WCA: &str = "https://www.worldcubeassociation.org";
/// The WCA's events in its own order.
const EVENTS: [&str; 17] = ["333", "222", "444", "555", "666", "777", "333bf", "333fm", "333oh", "clock", "minx", "pyram", "skewb", "sq1", "444bf", "555bf", "333mbf"];
const CONTINENTS: [(&str, &str); 6] = [("europe", "Europe"), ("north-america", "North America"), ("asia", "Asia"), ("oceania", "Oceania"), ("south-america", "South America"), ("africa", "Africa")];

impl Page {
    pub fn new() -> Self {
        // QBIX_WCA_OPEN opens a person (person:ID), a competition (competition:ID) or the regions (regions:), for the captures.
        let open: Vec<Open> = match std::env::var("QBIX_WCA_OPEN").ok().as_deref().and_then(|o| o.split_once(':')) {
            Some(("person", id)) => vec![Open::Person(id.into())],
            Some(("competition", id)) => vec![Open::Competition(id.into())],
            Some(("regions", _)) => vec![Open::Regions],
            _ => vec![],
        };
        Self { loaded: HashMap::new(), asked: HashSet::new(), query: String::new(), asked_query: String::new(), page: 1, person: None, shown: !open.is_empty(), open, find: String::new(), results: None }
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
        let mut paths: Vec<String> = vec!["wca/countries".into()];
        paths.extend(self.list_path(ctx, event));
        match self.open.last() {
            Some(Open::Person(id)) => paths.extend([format!("wca/persons/{id}"), format!("wca/persons/{id}/results")]),
            Some(Open::Competition(id)) => {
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

    /// A competition's event whose results are shown: the one chosen, or its first, once its results are posted.
    fn results_event(&self, id: &str) -> Option<String> {
        let v = self.loaded.get(&format!("wca/competitions/{id}"))?.as_ref().ok()?;
        if !v["results"].as_bool().unwrap_or(false) { return None }
        let events: Vec<&str> = v["events"].as_array()?.iter().filter_map(Value::as_str).collect();
        self.results.clone().filter(|e| events.contains(&e.as_str())).or_else(|| events.first().map(|e| e.to_string()))
    }

    pub fn enter(&mut self, ctx: &Ctx, event: &str) -> Task<Msg> { self.fetch(ctx, event) }

    pub fn update(&mut self, msg: Msg, ctx: &mut Ctx, event: &str) -> Task<Msg> {
        let set = |ctx: &mut Ctx, key: &str, value: &str| {
            ctx.store.settings.set_pref(key, value);
            ctx.changed();
        };
        match msg {
            Msg::Tab(tab) => {
                set(ctx, "wca.tab", match tab { Tab::Rankings => "rankings", Tab::Records => "records", Tab::Competitions => "competitions", Tab::People => "people" });
                (self.page, self.person) = (1, None);
                (self.query, self.asked_query) = (String::new(), String::new());
            }
            Msg::Kind(k) => {
                set(ctx, "wca.kind", k);
                self.page = 1;
            }
            Msg::Region(r) => {
                set(ctx, if Self::for_competitions(ctx) { "wca.country" } else { "wca.region" }, &r);
                self.page = 1;
                self.shown = false;
            }
            Msg::Status(s) => {
                set(ctx, "wca.status", s);
                self.page = 1;
            }
            Msg::Query(q) => self.query = q,
            Msg::Search => {
                self.asked_query = self.query.trim().to_string();
                (self.page, self.person) = (1, None);
            }
            Msg::Page(p) => {
                self.page = p.max(1);
                self.person = None;
            }
            Msg::Mine => {
                self.person = ctx.store.user.as_ref().and_then(|u| u.wca_id.clone());
                (self.query, self.asked_query) = (String::new(), String::new());
            }
            Msg::Loaded(path, r) => {
                // The ranking asked for a person answers with the page they stand on: that page it is.
                if let (Ok(v), true) = (&r, path.contains("&person=")) && let Some(p) = v["page"].as_i64() {
                    let page_path = path.replace(&format!("page={}", self.page), &format!("page={p}"));
                    self.loaded.insert(page_path.split("&person=").next().unwrap_or(&page_path).to_string(), r.as_ref().map(Clone::clone).map_err(|e| e.message()));
                    self.page = p;
                }
                self.loaded.insert(path, r.map_err(|e| e.message()));
            }
            Msg::Retry(path) => {
                self.loaded.remove(&path);
                self.asked.remove(&path);
            }
            Msg::Open(o) => {
                if o == Open::Regions { self.find.clear() }
                if !self.shown { self.open.clear() }
                if let Open::Competition(_) = o { self.results = None }
                self.open.push(o);
                self.shown = true;
            }
            Msg::Back => {
                self.open.pop();
                self.results = None;
            }
            Msg::Close => self.shown = false,
            Msg::Find(f) => self.find = f,
            Msg::Results(e) => self.results = Some(e),
        }
        self.fetch(ctx, event)
    }

    fn countries(&self) -> Vec<(String, String, String)> {
        let s = |x: &Value, k: &str| x[k].as_str().unwrap_or("").to_string();
        self.loaded.get("wca/countries").and_then(|r| r.as_ref().ok()).and_then(Value::as_array).map(|a| a.iter().map(|c| (s(c, "iso2"), s(c, "name"), s(c, "continent"))).collect()).unwrap_or_default()
    }

    /// A region's name: the world, a continent's, a country's.
    fn region_name(&self, region: &str) -> String {
        if region == "world" { return t("World") }
        if let Some((_, n)) = CONTINENTS.iter().find(|c| c.0 == region) { return t(n) }
        self.countries().into_iter().find(|c| c.0 == region).map_or_else(|| region.to_string(), |c| c.1)
    }

    pub fn view<'a>(&'a self, ctx: &'a Ctx, event: &'a str) -> View<'a, Msg> {
        let mut view = View::new(String::new(), move |ui: &mut Ui, out: &mut Vec<Msg>| self.body(ui, ctx, event, out));
        if let Some(open) = self.open.last() {
            let back = (self.open.len() > 1).then_some(Msg::Back);
            let (title, sub, wide) = match open {
                Open::Regions => (t(if Self::for_competitions(ctx) { "Country" } else { "Region" }), None, false),
                Open::Person(id) => match self.loaded.get(&format!("wca/persons/{id}")) {
                    Some(Ok(v)) => (latin(v["name"].as_str().unwrap_or(id)), Some(format!("{} · {id}", v["countryName"].as_str().unwrap_or(""))), true),
                    _ => (id.clone(), None, true),
                },
                Open::Competition(id) => match self.loaded.get(&format!("wca/competitions/{id}")) {
                    Some(Ok(v)) => (v["name"].as_str().unwrap_or(id).to_string(), Some(format!("{} · {}", dates(v), place(v, &self.countries()))), true),
                    _ => (id.clone(), None, true),
                },
            };
            let key = format!("{open:?}");
            view.drawer = Some(Drawer { wide, open: self.shown, key, title, sub, back, close: Msg::Close, body: piece(move |ui, out| self.dialog(ui, ctx, out)) });
        }
        view
    }

    fn body(&self, ui: &mut Ui, ctx: &Ctx, event: &str, out: &mut Vec<Msg>) {
        let tab = Self::tab(ctx);
        let phone = ctx.phone;
        ui.spacing_mut().item_spacing.y = 14.0;
        let tabs = [(Tab::Rankings, "Rankings"), (Tab::Records, "Records"), (Tab::Competitions, "Competitions"), (Tab::People, "People")];
        let items: Vec<(String, bool)> = tabs.iter().map(|(k, n)| (t(n), *k == tab)).collect();
        if let Some(i) = kit::segments_of(ui, &items, phone) { out.push(Msg::Tab(tabs[i].0)) }
        self.filters(ui, ctx, tab, out);
        let Some(path) = self.list_path(ctx, event) else {
            kit::middle(ui, "wca-find", |ui| kit::empty(ui, t("Find a cuber"), t("Their name, or their WCA ID, then Enter.")));
            return;
        };
        match self.loaded.get(&path) {
            None => {
                kit::middle(ui, "wca-loading", |ui| {
                    kit::small(ui, t("Loading…"));
                });
            }
            Some(Err(e)) => kit::middle(ui, "wca-error", |ui| {
                ui.spacing_mut().item_spacing.y = 14.0;
                kit::empty(ui, t("The WCA cannot be reached."), e.clone());
                if kit::button(Look::Soft, Some(icon::REFRESH), t("Try again"), false).show(ui).clicked() { out.push(Msg::Retry(path.clone())) }
            }),
            Some(Ok(v)) => kit::scroll(ui, "wca-list", |ui| {
                egui::Frame::new().inner_margin(Margin { right: if phone { 0 } else { 12 }, bottom: 20, ..Margin::ZERO }).show(ui, |ui| {
                    ui.set_max_width(ui.available_width().min(960.0));
                    match tab {
                        Tab::Rankings => self.rankings(ui, ctx, event, v, out),
                        Tab::Records => self.records(ui, ctx, v, out),
                        Tab::Competitions => self.competitions(ui, ctx, v, out),
                        Tab::People => self.people(ui, v, out),
                    }
                });
            }),
        }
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
                        let w = ui.available_width() - 8.0 - 176.0;
                        region_button(ui, out, Some(w));
                        ui.allocate_ui(vec2(176.0, 44.0), |ui| if let Some(i) = kit::segments_of(ui, &kinds, true) { out.push(Msg::Kind(["single", "average"][i])) });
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
                    });
                }
            }
            Tab::Records => kit::row(ui, 10.0, |ui| region_button(ui, out, phone.then(|| ui.available_width()))),
            Tab::Competitions => {
                let when = [(t("Upcoming"), !Self::past(ctx)), (t("Past"), Self::past(ctx))];
                if phone {
                    kit::row(ui, 8.0, |ui| {
                        ui.allocate_ui(vec2(196.0, 44.0), |ui| if let Some(i) = kit::segments_of(ui, &when, true) { out.push(Msg::Status(["upcoming", "past"][i])) });
                        region_button(ui, out, Some(ui.available_width()));
                    });
                    search(ui, out, &t("A competition's name"), ui.available_width());
                } else {
                    kit::row(ui, 10.0, |ui| {
                        if let Some(i) = kit::segments(ui, &when) { out.push(Msg::Status(["upcoming", "past"][i])) }
                        region_button(ui, out, None);
                        search(ui, out, &t("A competition's name"), 280.0);
                    });
                }
            }
            Tab::People => search(ui, out, &t("Name or WCA ID"), if phone { ui.available_width() } else { 420.0 }),
        }
    }

    fn rankings(&self, ui: &mut Ui, ctx: &Ctx, event: &str, v: &Value, out: &mut Vec<Msg>) {
        let rows = v["rows"].as_array().cloned().unwrap_or_default();
        let (page, pages, ranked) = (v["page"].as_i64().unwrap_or(self.page), v["pages"].as_i64().unwrap_or(1), v["ranked"].as_i64().unwrap_or(0));
        let kind = Self::kind(ctx);
        let mine = ctx.store.user.as_ref().and_then(|u| u.wca_id.clone());
        let wide = !ctx.phone;
        table(ui, |ui| {
            head(ui, &[("#", 0.0), (&t("Name"), 1.0)], if wide { Some(t("Country")) } else { None }, &t(if kind == "single" { "Single" } else { "Average" }));
            if rows.is_empty() { return empty_row(ui, t("No one by that name in this ranking")) }
            for r in &rows {
                let id = s(r, "id");
                let pressed = person_row(ui, ("rank", &id), Some(n(r, "rank")), &s(r, "name"), &s(r, "country"), wide.then(|| self.region_name(&s(r, "country"))), &wca_result(event, kind, n(r, "best")), mine.as_deref() == Some(id.as_str()));
                if pressed { out.push(Msg::Open(Open::Person(id))) }
            }
            if self.asked_query.trim().chars().count() < 2 { pager(ui, page, pages, Some(tf("{0} ranked", &[&grouped(ranked)])), out) }
        });
    }

    fn records(&self, ui: &mut Ui, ctx: &Ctx, v: &Value, out: &mut Vec<Msg>) {
        let phone = ctx.phone;
        table(ui, |ui| {
            let first = if phone { 96.0 } else { 200.0 };
            let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), 34.0), Sense::hover());
            let each = (rect.width() - first - 16.0) / 2.0;
            for (x, label) in [(rect.left() + 16.0, t("Event")), (rect.left() + first, t("Single")), (rect.left() + first + each, t("Average"))] { label_at(ui.painter(), pos2(x, rect.center().y), Align2::LEFT_CENTER, label, 12.0, 500, ink3()); }
            kit::rule(ui);
            let mut records = v.as_array().cloned().unwrap_or_default();
            records.sort_by_key(|r| EVENTS.iter().position(|e| *e == s(r, "event")).unwrap_or(99));
            for r in records {
                let ev = s(&r, "event");
                let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), 60.0), Sense::hover());
                // On a phone a long name takes two lines rather than reach the times.
                let name = crate::press::galley(ui, label_of(&ev), 14.0, 500, ink(), first - 24.0);
                let nh = name.size().y;
                ui.painter().galley(pos2(rect.left() + 16.0, rect.center().y - nh / 2.0), name, egui::Color32::WHITE);
                for (i, k) in ["single", "average"].into_iter().enumerate() {
                    let Some(held) = r.get(k).filter(|h| !h.is_null()) else { continue };
                    let cell = Rect::from_min_size(pos2(rect.left() + first + each * i as f32 - 8.0, rect.top() + 6.0), vec2(each - 4.0, rect.height() - 12.0));
                    let holders: Vec<&Value> = held["holders"].as_array().map(|a| a.iter().collect()).unwrap_or_default();
                    let response = ui.interact(cell, ui.make_persistent_id(("record", &ev, k)), Sense::click());
                    let (h, p) = crate::press::springs(ui, response.id, response.hovered() && !cfg!(target_os = "android"), response.is_pointer_button_down_on());
                    ui.painter().rect_filled(cell, 8.0, fade(mix(track(), line2(), p), h.max(p) * 0.7));
                    let value = galley1(ui, wca_result(&ev, k, n(held, "best")), 15.0, 600, ink(), cell.width() - 16.0);
                    let who = galley1(ui, holders.iter().map(|x| format!("{} {}", s(x, "country"), latin(&s(x, "name")))).collect::<Vec<_>>().join(", "), 12.0, 400, ink3(), cell.width() - 16.0);
                    let top = cell.center().y - (value.size().y + who.size().y + 2.0) / 2.0;
                    ui.painter().galley(pos2(cell.left() + 8.0, top), value.clone(), egui::Color32::WHITE);
                    ui.painter().galley(pos2(cell.left() + 8.0, top + value.size().y + 2.0), who, egui::Color32::WHITE);
                    if response.on_hover_cursor(egui::CursorIcon::PointingHand).clicked() && let Some(first) = holders.first() { out.push(Msg::Open(Open::Person(s(first, "id")))) }
                }
                kit::rule(ui);
            }
        });
    }

    fn competitions(&self, ui: &mut Ui, ctx: &Ctx, v: &Value, out: &mut Vec<Msg>) {
        let items = v["items"].as_array().cloned().unwrap_or_default();
        let countries = self.countries();
        let wide = !ctx.phone;
        table(ui, |ui| {
            if items.is_empty() { return empty_row(ui, t("No competition found")) }
            for c in &items {
                let id = s(c, "id");
                let (rect, response) = row(ui, ("competition", &id), if wide { 72.0 } else { 76.0 }, false);
                let p = ui.painter();
                // Its first day, as a calendar's leaf.
                let leaf = Rect::from_min_size(pos2(rect.left() + 14.0, rect.center().y - 23.0), vec2(46.0, 46.0));
                p.rect_filled(leaf, 10.0, track());
                let (day, month) = day_month(&s(c, "start"));
                label_at(p, pos2(leaf.center().x, leaf.top() + 13.0), Align2::CENTER_CENTER, month.to_uppercase(), 10.0, 600, acc_ink());
                label_at(p, pos2(leaf.center().x, leaf.top() + 30.0), Align2::CENTER_CENTER, day, 17.0, 600, ink());
                let x = leaf.right() + 14.0;
                let room = rect.right() - x - if wide { 150.0 } else { 34.0 };
                let name = galley1(ui, s(c, "name"), 15.0, 600, ink(), room);
                let where_ = galley1(ui, place(c, &countries), 13.0, 400, ink3(), room);
                let events = c["events"].as_array().map(|a| a.iter().filter_map(Value::as_str).map(label_of).collect::<Vec<_>>().join(", ")).unwrap_or_default();
                let events = galley1(ui, events, 12.0, 400, ink3(), room);
                let total = name.size().y + where_.size().y + events.size().y + 4.0;
                let mut y = rect.center().y - total / 2.0;
                for g in [name, where_, events] {
                    let h = g.size().y;
                    ui.painter().galley(pos2(x, y), g, egui::Color32::WHITE);
                    y += h + 2.0;
                }
                if wide { label_at(ui.painter(), pos2(rect.right() - 40.0, rect.center().y), Align2::RIGHT_CENTER, dates(c), 13.0, 500, ink2()); }
                kit::icon_at(ui.painter(), pos2(rect.right() - 20.0, rect.center().y), icon::CHEVRON_RIGHT, 15.0, ink3());
                if response.clicked() { out.push(Msg::Open(Open::Competition(id))) }
                kit::rule(ui);
            }
            pager(ui, v["page"].as_i64().unwrap_or(self.page), v["pages"].as_i64().unwrap_or(1), None, out);
        });
    }

    fn people(&self, ui: &mut Ui, v: &Value, out: &mut Vec<Msg>) {
        let people = v.as_array().cloned().unwrap_or_default();
        table(ui, |ui| {
            if people.is_empty() { return empty_row(ui, t("No one found")) }
            for p in &people {
                let id = s(p, "id");
                if person_row(ui, ("person", &id), None, &s(p, "name"), &s(p, "country"), None, &id, false) { out.push(Msg::Open(Open::Person(id))) }
            }
        });
    }

    fn dialog(&self, ui: &mut Ui, ctx: &Ctx, out: &mut Vec<Msg>) {
        match self.open.last() {
            Some(Open::Regions) => self.regions(ui, ctx, out),
            Some(Open::Person(id)) => self.person(ui, ctx, id, out),
            Some(Open::Competition(id)) => self.competition(ui, ctx, id, out),
            None => {}
        }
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
            let countries = self.countries();
            if countries.is_empty() { kit::small(ui, t("Loading…")); }
            for (code, name, _) in countries.into_iter().filter(|c| needle.is_empty() || c.1.to_lowercase().contains(&needle) || c.0.to_lowercase() == needle) {
                if choice(ui, &code, name, current == code) { out.push(Msg::Region(code)) }
            }
        });
    }

    /// A person: their medals and records set, their personal records with their ranks, their competitions.
    fn person(&self, ui: &mut Ui, ctx: &Ctx, id: &str, out: &mut Vec<Msg>) {
        let path = format!("wca/persons/{id}");
        let Some(v) = self.loaded_or_status(ui, &path, out) else { return };
        let phone = ctx.phone;
        kit::scroll(ui, "wca-person", |ui| {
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
            kit::sec(ui, t("Personal records"), None, |ui| {
                table(ui, |ui| {
                    // The desktop has room for the three ranks of each; a phone shows the best of them under its time.
                    let cols: Vec<(String, f32)> = if phone { vec![(t("Event"), 0.36), (t("Single"), 0.32), (t("Average"), 0.32)] } else { vec![(t("Event"), 1.6), (t("Single"), 1.0), ("NR".into(), 0.55), ("CR".into(), 0.55), ("WR".into(), 0.55), (t("Average"), 1.0), ("NR".into(), 0.55), ("CR".into(), 0.55), ("WR".into(), 0.55)] };
                    let total: f32 = cols.iter().map(|c| c.1).sum();
                    let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), 34.0), Sense::hover());
                    let inner = rect.shrink2(vec2(16.0, 0.0));
                    let xs: Vec<f32> = cols.iter().scan(inner.left(), |x, c| { let at = *x; *x += inner.width() * c.1 / total; Some(at) }).collect();
                    for (i, (label, _)) in cols.iter().enumerate() { label_at(ui.painter(), pos2(xs[i], rect.center().y), Align2::LEFT_CENTER, label, 12.0, 500, ink3()); }
                    kit::rule(ui);
                    let Some(records) = v["records"].as_object() else { return };
                    for ev in EVENTS {
                        let Some(r) = records.get(ev) else { continue };
                        let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), if phone { 52.0 } else { 42.0 }), Sense::hover());
                        let y = rect.center().y;
                        let p = ui.painter();
                        label_at(p, pos2(xs[0], y), Align2::LEFT_CENTER, label_of(ev), 14.0, 500, ink());
                        let rank = |x: &Value, k: &str| x.get(k).and_then(Value::as_i64).unwrap_or(0);
                        for (j, k) in ["single", "average"].into_iter().enumerate() {
                            let Some(x) = r.get(k).filter(|x| !x.is_null()) else { continue };
                            let time = wca_result(ev, k, n(x, "best"));
                            let (nr, cr, wr) = (rank(x, "country_rank"), rank(x, "continent_rank"), rank(x, "world_rank"));
                            if phone {
                                let at = xs[1 + j];
                                label_at(p, pos2(at, y - 8.0), Align2::LEFT_CENTER, time, 14.0, 600, ink());
                                let (what, value) = if wr <= 100 { ("WR", wr) } else if cr <= 100 { ("CR", cr) } else { ("NR", nr) };
                                label_at(p, pos2(at, y + 10.0), Align2::LEFT_CENTER, format!("{what} {}", grouped(value)), 12.0, 500, rank_colour(value));
                            } else {
                                let base = 1 + j * 4;
                                label_at(p, pos2(xs[base], y), Align2::LEFT_CENTER, time, 14.0, 600, ink());
                                for (m, value) in [nr, cr, wr].into_iter().enumerate() { label_at(p, pos2(xs[base + 1 + m], y), Align2::LEFT_CENTER, grouped(value), 13.0, 500, rank_colour(value)); }
                            }
                        }
                        kit::rule(ui);
                    }
                });
            });
            if let Some(Ok(h)) = self.loaded.get(&format!("wca/persons/{id}/results")) {
                let comps = h["competitions"].as_array().cloned().unwrap_or_default();
                let countries = self.countries();
                let mut aside = |ui: &mut Ui| kit::aside(ui, comps.len().to_string());
                kit::sec(ui, t("Competitions"), Some(&mut aside), |ui| {
                    table(ui, |ui| {
                        for c in comps.iter().take(60) {
                            let cid = s(c, "id");
                            let (rect, response) = row(ui, ("person-competition", &cid), 56.0, false);
                            let room = rect.width() - 16.0 - if phone { 34.0 } else { 140.0 };
                            let name = galley1(ui, s(c, "name"), 14.0, 600, ink(), room);
                            let sub = galley1(ui, if phone { format!("{} · {}", dates(c), place(c, &countries)) } else { place(c, &countries) }, 12.0, 400, ink3(), room);
                            let top = rect.center().y - (name.size().y + sub.size().y + 2.0) / 2.0;
                            let h1 = name.size().y;
                            ui.painter().galley(pos2(rect.left() + 16.0, top), name, egui::Color32::WHITE);
                            ui.painter().galley(pos2(rect.left() + 16.0, top + h1 + 2.0), sub, egui::Color32::WHITE);
                            if !phone { label_at(ui.painter(), pos2(rect.right() - 40.0, rect.center().y), Align2::RIGHT_CENTER, dates(c), 13.0, 500, ink2()); }
                            kit::icon_at(ui.painter(), pos2(rect.right() - 20.0, rect.center().y), icon::CHEVRON_RIGHT, 15.0, ink3());
                            if response.clicked() { out.push(Msg::Open(Open::Competition(cid))) }
                            kit::rule(ui);
                        }
                    });
                });
            }
            if kit::button(Look::Soft, Some(icon::EXTERNAL_LINK), t("Open on the WCA's site"), false).show(ui).clicked() { crate::ctx::open_url(&format!("{WCA}/persons/{id}")); }
        });
    }

    /// A competition: where and when, its events, and once posted its results, round by round.
    fn competition(&self, ui: &mut Ui, ctx: &Ctx, id: &str, out: &mut Vec<Msg>) {
        let path = format!("wca/competitions/{id}");
        let Some(v) = self.loaded_or_status(ui, &path, out) else { return };
        let phone = ctx.phone;
        kit::scroll(ui, "wca-competition", |ui| {
            ui.spacing_mut().item_spacing.y = 22.0;
            kit::rows(ui, |ui| {
                let venue = s(v, "venue");
                if !venue.is_empty() { kit::line(venue).sub(s(v, "address")).show(ui); }
                let events = v["events"].as_array().map(|a| a.iter().filter_map(Value::as_str).map(label_of).collect::<Vec<_>>().join(", ")).unwrap_or_default();
                kit::line(t("Events")).sub(events).show(ui);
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
                let events: Vec<String> = v["events"].as_array().map(|a| a.iter().filter_map(Value::as_str).map(String::from).collect()).unwrap_or_default();
                let items: Vec<(String, bool)> = events.iter().map(|e| (label_of(e), *e == event)).collect();
                if let Some(i) = kit::pills(ui, &items) { out.push(Msg::Results(events[i].clone())) }
                let path = format!("wca/competitions/{id}/results/{event}");
                let Some(rounds) = self.loaded_or_status(ui, &path, out) else { return };
                for round in rounds.as_array().cloned().unwrap_or_default() {
                    let format = s(&round, "format");
                    let averaged = matches!(format.as_str(), "a" | "m");
                    kit::label(ui, format!("{} · {}", round_name(&s(&round, "round")), format_name(&format)));
                    table(ui, |ui| {
                        for (k, r) in round["results"].as_array().cloned().unwrap_or_default().iter().enumerate() {
                            let rid = s(r, "id");
                            let main = if averaged { wca_result(&event, "average", n(r, "average")) } else { wca_result(&event, "single", n(r, "best")) };
                            let attempts = r["attempts"].as_array().map(|a| a.iter().filter_map(Value::as_i64).filter(|x| *x != 0).map(|x| wca_result(&event, "single", x)).collect::<Vec<_>>().join("  ")).unwrap_or_default();
                            let (rect, response) = row(ui, ("result", &rid, k), if phone { 56.0 } else { 46.0 }, false);
                            let p = ui.painter();
                            rank_mark(p, pos2(rect.left() + 28.0, rect.center().y), n(r, "pos"));
                            let x = rect.left() + 52.0;
                            let right = rect.right() - 16.0;
                            let value = label_at(p, pos2(right, rect.center().y - if phone { 9.0 } else { 0.0 }), Align2::RIGHT_CENTER, main, 14.0, 600, ink());
                            let code = code_at(p, pos2(x, rect.center().y - if phone { 9.0 } else { 0.0 }), &s(r, "country"));
                            let room = value.left() - code.right() - 18.0 - if phone { 0.0 } else { 260.0 };
                            let name = galley1(ui, latin(&s(r, "name")), 14.0, 600, ink(), room.max(40.0));
                            let ny = rect.center().y - if phone { 9.0 } else { 0.0 } - name.size().y / 2.0;
                            ui.painter().galley(pos2(code.right() + 8.0, ny), name, egui::Color32::WHITE);
                            let attempts_at = if phone { pos2(x, rect.center().y + 10.0) } else { pos2(value.left() - 24.0, rect.center().y) };
                            label_at(ui.painter(), attempts_at, if phone { Align2::LEFT_CENTER } else { Align2::RIGHT_CENTER }, attempts, 12.0, 400, ink3());
                            if response.clicked() { out.push(Msg::Open(Open::Person(rid))) }
                            kit::rule(ui);
                        }
                    });
                }
            });
        });
    }

    /// What was loaded at `path`, or its state drawn instead (loading, or failed with a way to try again).
    fn loaded_or_status<'v>(&'v self, ui: &mut Ui, path: &str, out: &mut Vec<Msg>) -> Option<&'v Value> {
        match self.loaded.get(path) {
            Some(Ok(v)) => Some(v),
            Some(Err(e)) => {
                ui.spacing_mut().item_spacing.y = 12.0;
                kit::small(ui, e.clone());
                if kit::button(Look::Soft, Some(icon::REFRESH), t("Try again"), false).show(ui).clicked() { out.push(Msg::Retry(path.to_string())) }
                None
            }
            None => {
                kit::small(ui, t("Loading…"));
                None
            }
        }
    }
}

/// A list of its own: a card, its rows reaching its edges, a hairline between them.
fn table(ui: &mut Ui, add: impl FnOnce(&mut Ui)) {
    egui::Frame::new().fill(sunken().into()).stroke(egui::Stroke::new(1.0, line())).corner_radius(14).show(ui, |ui| {
        ui.set_width(ui.available_width());
        ui.spacing_mut().item_spacing.y = 0.0;
        add(ui);
    });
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
    kit::rule(ui);
}

/// A row of a table to press: lit under the pointer, darker pressed, tinted with the accent when `on`.
fn row(ui: &mut Ui, id: impl std::hash::Hash + std::fmt::Debug, height: f32, on: bool) -> (Rect, egui::Response) {
    let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), height), Sense::hover());
    let response = ui.interact(rect, ui.make_persistent_id(id), Sense::click()).on_hover_cursor(egui::CursorIcon::PointingHand);
    let (h, p) = crate::press::springs(ui, response.id, response.hovered() && !cfg!(target_os = "android"), response.is_pointer_button_down_on());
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
    kit::rule(ui);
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

/// The pages: the range shown and what it is out of at the left, the way back and on at the right.
fn pager(ui: &mut Ui, page: i64, pages: i64, total: Option<String>, out: &mut Vec<Msg>) {
    let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), 52.0), Sense::hover());
    let mut bar = ui.new_child(egui::UiBuilder::new().max_rect(rect.shrink2(vec2(12.0, 0.0))).layout(egui::Layout::left_to_right(Align::Center)));
    bar.spacing_mut().item_spacing.x = 8.0;
    bar.add_space(4.0);
    tx1(&mut bar, total.map_or_else(|| tf("Page {0} of {1}", &[&page, &pages]), |t| format!("{} · {t}", tf("Page {0} of {1}", &[&page, &pages]))), 13.0, 500, ink3());
    bar.with_layout(egui::Layout::right_to_left(Align::Center), |ui| {
        ui.spacing_mut().item_spacing.x = 6.0;
        let arrow = |g| press(Look::Soft, vec![Bit::Icon(g, 16.0, ink2())]).width(W::Fixed(36.0)).height(32.0).radius(9.0).padding(0.0, 0.0);
        if arrow(icon::CHEVRON_RIGHT).enabled(page < pages).id("wca-next").show(ui).clicked() { out.push(Msg::Page(page + 1)) }
        if arrow(icon::CHEVRON_LEFT).enabled(page > 1).id("wca-previous").show(ui).clicked() { out.push(Msg::Page(page - 1)) }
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
fn grouped(v: i64) -> String {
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

/// Where a competition is: its city and its country's name.
fn place(c: &Value, countries: &[(String, String, String)]) -> String {
    let code = s(c, "country");
    let country = countries.iter().find(|x| x.0 == code).map_or(code, |x| x.1.clone());
    [s(c, "city"), country].into_iter().filter(|x| !x.is_empty()).collect::<Vec<_>>().join(", ")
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
}
