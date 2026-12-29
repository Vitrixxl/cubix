//! The frame every page sits in: the page on the ground, its colour standing on the window's bottom (`block`), and there
//! what is pressed: the sections' icons, and on a phone, over them, the page's puzzle, its pages, its tools
//! and its main button. Menus and the drawer rise from the bottom of a phone, float over the desktop's page.
use crate::icon;
use crate::kit::{self, icon_at};
use crate::page::{Drawer, Piece, View};
use crate::press::{Bit, Look, W, press};
use crate::block::{self, Standing};
use crate::surface::{draw_surface, fill};
use crate::theme::*;
use crate::turn::{Part, Reach, Turn};
use egui::{Rect, Sense, Ui, UiBuilder, Vec2, pos2, vec2};
use crate::ctx::{Search, Update};
use qbix_core::{t, tf};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Section {
    Timer,
    Training,
    Algs,
    Challenges,
    Social,
    Profile,
    Settings,
    Help,
    Devices,
}

/// What rises from the bottom of a phone: the section's pages, or the sections that are not in its capsule.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Menu {
    Closed,
    Pages,
    Sections,
}

/// The sections first in the navigation, on a phone and on the desktop.
pub const MAIN: [(Section, char, &str); 4] = [(Section::Timer, icon::TIMER, "Timer"), (Section::Training, icon::TARGET, "Training"), (Section::Algs, icon::GRID, "Algs"), (Section::Challenges, icon::TROPHY, "Challenges")];
/// The rest: behind the last button on a phone, but for the profile, which has its own; all in the desktop's row.
pub const REST: [(Section, char, &str, &str); 5] = [
    (Section::Social, icon::CHAT, "Social", "Messages, friends, groups, coaching"),
    (Section::Profile, icon::USER, "Profile", "Records, statistics, awards, analysis"),
    (Section::Devices, icon::BLUETOOTH, "Devices", "Smart cubes"),
    (Section::Settings, icon::SETTINGS, "Settings", "Account, appearance, data"),
    (Section::Help, icon::HELP, "Help", "Guides"),
];

/// The shell's motion, owned by the app.
pub struct Motion {
    pub drawer: f32,
    pub enter: f32,
    pub toast: f32,
    /// A phone's menu of pages or sections, rising, and whether it is on its way up.
    pub menu: f32,
    pub menu_open: bool,
}

/// The toast: its text, how far what it tells of is (in hundredths, as it goes on) and, if it has a button, its name and
/// what it does.
pub struct Told<M> {
    pub text: String,
    pub share: Option<u8>,
    pub action: Option<(String, M)>,
}

pub struct Frame<'a, M> {
    pub section: Section,
    pub view: View<'a, M>,
    /// The change from the page left, while it slides out.
    pub turn: &'a Turn,
    pub motion: Motion,
    pub phone: bool,
    pub toast: Option<Told<M>>,
    /// What sends it away.
    pub toast_close: M,
    pub go: fn(Section) -> M,
    pub sync: Option<(char, String)>,
    /// A phone's menu: which one is open, and what opens or closes it.
    pub menu: Menu,
    pub on_menu: fn(Menu) -> M,
    /// A choice made in a menu: it closes the menu, then does what was chosen.
    pub pick: fn(M) -> M,
    /// The mix of colours chosen, and what takes another, from a phone's menu.
    pub mix: &'a str,
    pub on_mix: fn(&'static str) -> M,
    /// The app's own build, where a newer one can come: the search for it, it once there is one, and what goes on with it.
    pub version: Option<(Search, Option<Update>, M)>,
    pub user: String,
    pub signed_in: bool,
    pub stand: &'a Standing,
}

/// Draws `f` in `rect`, clipped to `clip`.
pub fn area<R>(ui: &mut Ui, rect: Rect, clip: Rect, f: impl FnOnce(&mut Ui) -> R) -> R {
    ui.scope_builder(UiBuilder::new().max_rect(rect), |ui| {
        ui.set_clip_rect(clip.intersect(ui.clip_rect()));
        f(ui)
    }).inner
}

/// `area` for what floats over the page: it takes no room from it, or a sheet still under the window would make the
/// window taller for what is drawn after it.
fn afloat<R>(ui: &mut Ui, rect: Rect, clip: Rect, f: impl FnOnce(&mut Ui) -> R) -> R {
    let mut ui = ui.new_child(UiBuilder::new().max_rect(rect));
    ui.set_clip_rect(clip.intersect(ui.clip_rect()));
    f(&mut ui)
}

/// The room the system's bars take at the top and the bottom of a phone (the status bar, the gesture line), where
/// nothing is pressed: Android's (its buttons, or the line of its gestures), the iPhone's as it says (its notch, its home
/// line), a phone-sized window's margins.
fn bars(ui: &Ui) -> (f32, f32) {
    if crate::system::android() {
        let [_, top, _, foot] = crate::system::bars(ui.ctx());
        return ((top + 8.0).max(40.0), if foot > 0.0 { foot + 8.0 } else { 18.0 })
    }
    let (whole, safe) = (ui.ctx().viewport_rect(), ui.ctx().content_rect());
    ((safe.top() - whole.top()).max(0.0) + 12.0, (whole.bottom() - safe.bottom()).max(0.0) + 16.0)
}

/// A wide window but for what Android's bars cover of it, on any of its sides: what is pressed keeps its margins from the
/// buttons, and clears the rest.
fn clear(ui: &Ui, window: Rect) -> Rect {
    let [left, top, right, foot] = crate::system::bars(ui.ctx());
    let past = |bar: f32, margin: f32| (bar + 4.0 - margin).max(0.0);
    Rect::from_min_max(window.min + vec2(past(left, 40.0), past(top, if low(window) { 8.0 } else { 26.0 })), window.max - vec2(past(right, 40.0), foot))
}

thread_local! {
    /// Whether a phone's sheet stands over the window's foot, in the frame drawn.
    static SHEET: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

/// Whether a wide window has little height (a phone lying down): the frame around the page keeps closer to its sides.
fn low(window: Rect) -> bool { window.height() < 480.0 }

/// Where things lie in the window: what is pressed at the bottom, then the page's floor over it.
struct Lay {
    nav: Rect,
    /// A phone's row (the puzzle, the pages, the tools) and the room of its page's main button.
    row: Option<Rect>,
    start: Option<Rect>,
    floor: f32,
}

fn lay(window: Rect, phone: bool, bottom: f32, start: bool, row: bool) -> Lay {
    let side = if phone { 20.0 } else { 40.0 };
    let across = |top: f32, bottom: f32| Rect::from_min_max(pos2(window.left() + side, top), pos2(window.right() - side, bottom));
    if !phone {
        let low = low(window);
        let nav = across(window.bottom() - 44.0, window.bottom()).translate(vec2(0.0, if low { -10.0 } else { -18.0 }));
        let gap = if low { 8.0 } else { 12.0 };
        let start = start.then(|| across(nav.top() - gap - if low { 46.0 } else { 54.0 }, nav.top() - gap));
        return Lay { nav, row: None, start, floor: start.map_or(nav.top() - if low { 8.0 } else { 14.0 }, |s| s.top() - if low { 10.0 } else { 16.0 }) };
    }
    let mut y = window.bottom() - bottom;
    let mut take = |h: f32, gap: f32| {
        let r = across(y - h, y);
        y -= h + gap;
        r
    };
    let nav = take(48.0, 12.0);
    let row = row.then(|| take(44.0, 10.0));
    let start = start.then(|| take(54.0, 10.0));
    Lay { nav, row, start, floor: y - if start.is_some() { 8.0 } else { 4.0 } }
}

/// How large a phone's page says its title.
const TITLE: f32 = 34.0;

/// A page's title, what it says under it, wrapped in `width`: laid out, so that the page knows where to begin.
fn words(ui: &Ui, title: &str, say: Option<&str>, width: f32, size: f32, a: f32) -> Vec<std::sync::Arc<egui::Galley>> {
    let mut out = vec![];
    if !title.is_empty() { out.push(crate::press::galley(ui, title.to_string(), size, 600, fade(ink(), a), width)) }
    if let Some(s) = say { out.push(crate::press::galley(ui, s.to_string(), if kit::phone() { 17.0 } else { 15.0 }, 500, fade(acc_ink(), a), width)) }
    out
}

pub fn frame<M: Clone>(ui: &mut Ui, f: Frame<'_, M>, out: &mut Vec<M>) {
    let Frame { section, view, turn, motion, phone, toast, toast_close, go, sync, menu, on_menu, pick, mix, on_mix, version, user, signed_in, stand } = f;
    let a = view.chrome;
    // The whole window, under the notch and the home line too; what is placed in it keeps clear of them.
    let window = ui.ctx().viewport_rect();
    fill(ui.painter(), window, 0.0, ground());
    SHEET.set(false);
    let View { title, lead, tabs, tools, body, drawer, overlay, more: about, solo, say, block, .. } = view;
    let e = motion.enter.clamp(0.0, 1.0);
    let mut pen = turn.frame(ui, window, e);
    // The colour under the controls goes from the page left's to this one's, in their place, as the two slide over it.
    let (own, tone) = (block::under(&block), turn.tone(block::under(&block), e));
    let changing = (tone - own).abs() > 0.002 && turn.reach() < Reach::Window && !solo;
    pen.tone(if changing { tone } else { own });
    // A title that changes with what its page shows goes, then the new one comes.
    let next = title.clone();
    let ((title, say), told) = kit::changed(ui.ctx(), egui::Id::unique("title"), title.clone(), (title, say));
    let told = a * told;
    let show = |ui: &mut Ui, rect: Rect, out: &mut Vec<M>| area(ui, rect, rect.expand2(vec2(40.0, 0.0)).intersect(ui.max_rect()), |ui| body(ui, out));

    // A desktop's drawer, as a dialog over the page; a phone's, and its menus, rise over it.
    let (mut opened, mut sheet, mut pages_list) = (None, None, None);
    // What the app has to say, gone with the rest while a solve runs.
    let mut note = toast.filter(|_| motion.toast > 0.002 && a > 0.02).map(|told| Note { told, close: toast_close });
    let telling = motion.toast.clamp(0.0, 1.0) * a;
    if solo {
        stand.draw(ui.painter(), window, &block, 0.0, turn.fresh());
        block::set_start_room(ui, None);
        let (top, bottom, sides) = if !phone { (if low(window) { 12.0 } else { 30.0 }, 24.0, 40.0) } else if crate::system::android() { (bars(ui).0, bars(ui).1 + 12.0, 20.0) } else { (12.0, 16.0, 20.0) };
        let room = if phone { window } else { clear(ui, window) };
        let rect = Rect::from_min_max(room.min + vec2(sides, top), room.max - vec2(sides, bottom));
        show(ui, rect, out);
        pen.end(Part::Tabs);
        // A training on its own has no navigation: at the end of its top line, what was there covered by the ground.
        if let Some(n) = note.take() {
            let line = Rect::from_min_max(pos2(rect.left() + 108.0, rect.top()), pos2(rect.right(), rect.top() + 44.0));
            let r = if phone { line } else { Rect::from_min_max(pos2(line.left().max(line.right() - n.width(ui)), line.top()), line.max) };
            fill(ui.painter(), r.expand2(vec2(6.0, 2.0)), 0.0, fade(ground(), telling));
            area(ui, r, window, |ui| n.show(ui, r, telling, out));
        }
    } else if phone {
        let (top, bottom) = bars(ui);
        let l = lay(window, true, bottom, block.start, !tools.is_empty() || !tabs.is_empty());
        stand.draw(ui.painter(), window, &block, window.bottom() - l.floor, turn.fresh());
        block::set_start_room(ui, l.start);
        let page = Rect::from_min_max(window.min + vec2(20.0, top), pos2(window.right() - 20.0, l.floor));
        let said = words(ui, if lead.is_some() { "" } else { &title }, say.as_deref(), page.width(), TITLE, told);
        let head = if lead.is_some() { 54.0 } else if said.is_empty() { 0.0 } else { said.iter().map(|g| g.size().y + 4.0).sum::<f32>() + 16.0 };
        show(ui, Rect::from_min_max(page.min + vec2(0.0, head), page.max), out);
        pen.end(Part::Body);
        // The row stays with the section's pages, and goes with another section's.
        let stays = turn.reach() == Reach::Body;
        let controls = if stays { l.row.map_or(l.nav.top() - 6.0, |r| r.top() - 10.0) } else { l.nav.top() - 6.0 };
        if changing { strip(ui, window, controls, tone) }
        pen.end(Part::Strip);
        let mut at = page.min;
        for g in said {
            let h = g.size().y;
            ui.painter().galley(at, g, egui::Color32::WHITE);
            at.y += h + 4.0;
        }
        if let Some(lead) = lead { area(ui, Rect::from_min_size(page.min, vec2(page.width(), 40.0)), window, |ui| ui.horizontal_centered(|ui| lead(ui, out))); }
        pen.end(Part::Title);
        // The row leaves with the navigation while a solve runs: nothing there takes a touch meant for the pad.
        if let Some(row) = l.row.filter(|_| a > 0.02) { pages_list = on_controls(row.center().y, (changing && stays).then_some(tone), || phone_row(ui, row, tabs, tools, a, menu, on_menu, &mut pen, out)).map(|t| (t, Vec2::ZERO, 0.0)) }
        pen.end(Part::Tabs);
        // The navigation gives its place to what the app has to say, and has it back.
        let nav = if note.is_some() { a * (1.0 - telling * 2.0).max(0.0) } else { a };
        // Gone while a solve runs, nothing of it is asked for: it is drawn sixty times a second.
        if a > 0.0 || note.is_some() { on_controls(l.nav.center().y, changing.then_some(tone), || {
            if let Some(n) = note.take() { n.show(ui, l.nav, telling, out) }
            let open = menu == Menu::Sections && motion.menu_open;
            let own = |s: Section| MAIN.iter().any(|m| m.0 == s) || s == Section::Profile;
            let cells: Vec<(Option<Section>, char, bool)> = MAIN.iter().map(|m| (m.0, m.1)).chain([(Section::Profile, icon::USER)]).map(|(s, g)| (Some(s), g, s == section)).chain([(None, icon::ELLIPSIS, !own(section))]).collect();
            let step = l.nav.width() / cells.len() as f32;
            let round = |i: usize| Rect::from_center_size(pos2(l.nav.left() + step * (i as f32 + 0.5), l.nav.center().y), Vec2::splat(l.nav.height()));
            let lit = mark(ui, cells.iter().position(|c| c.2).map(round), nav);
            for (i, (s, g, _)) in cells.into_iter().enumerate() {
                let cell = Rect::from_min_size(pos2(l.nav.left() + step * i as f32, l.nav.top()), vec2(step, l.nav.height()));
                if nav_button(ui, cell, g, 24.0, lit(round(i)), None, nav).clicked() { out.push(match s { Some(s) => go(s), None => on_menu(if open { Menu::Closed } else { Menu::Sections }) }) }
            }
        }) }
        sheet = drawer;
    } else {
        // What a page opens over itself comes as a dialog: the page keeps all its room.
        let clear = clear(ui, window);
        let l = lay(clear, false, 0.0, block.start, false);
        stand.draw(ui.painter(), window, &block, window.bottom() - l.floor, turn.fresh());
        block::set_start_room(ui, l.start);
        let top = clear.top() + if low(window) { 8.0 } else { 26.0 };
        let head = Rect::from_min_max(pos2(clear.left() + 40.0, top), pos2(clear.right() - 40.0, top + 40.0));
        let said = words(ui, "", say.as_deref(), head.width(), 0.0, told);
        let under = said.first().map_or(0.0, |g| g.size().y + 4.0);
        let gap = if low(window) { 8.0 } else { 14.0 };
        // A tablet standing up is too narrow for the title, the section's pages and the tools on one line: its pages have
        // the next one.
        let row = Rect::from_min_size(pos2(head.left(), head.bottom() + gap + under), vec2(head.width(), 40.0));
        let row = (!tabs.is_empty() && window.width() < 900.0 && window.height() > window.width()).then_some(row);
        show(ui, Rect::from_min_max(pos2(head.left(), row.map_or(head.bottom() + under, |r| r.bottom()) + gap), pos2(head.right(), l.floor)), out);
        pen.end(Part::Body);
        if changing { strip(ui, window, l.nav.top() - 14.0, tone) }
        pen.end(Part::Strip);
        let named = match lead {
            Some(lead) => area(ui, head, window, |ui| ui.horizontal_centered(|ui| {
                ui.spacing_mut().item_spacing.x = 8.0;
                lead(ui, out);
                ui.min_rect().width()
            }).inner),
            None => {
                let g = crate::press::galley1(ui, title, 28.0, 600, fade(ink(), told), head.width());
                // The pages at its side make room for the title that comes before it is there.
                let w = g.size().x.max(crate::press::galley1(ui, next, 28.0, 600, ink(), head.width()).size().x);
                ui.painter().galley(pos2(head.left(), head.center().y - g.size().y / 2.0), g, egui::Color32::WHITE);
                w
            }
        };
        for g in said { ui.painter().galley(pos2(head.left(), head.bottom() + 2.0), g, egui::Color32::WHITE); }
        pen.end(Part::Title);
        let used = area(ui, head, head, |ui| ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            ui.spacing_mut().item_spacing.x = 8.0;
            let right = ui.cursor().right();
            for tool in tools.into_iter().rev() { tool(ui, out) }
            (right - ui.min_rect().left()).max(0.0)
        }).inner);
        pen.end(Part::Tools);
        // The section's pages: a segmented control on the title's line, which it follows as the title changes. They stand
        // closer where the tools leave them little room.
        if !tabs.is_empty() {
            let key = egui::Id::unique("tabs-from");
            if turn.fresh() && turn.reach() > Reach::Body { ui.data_mut(|d| { d.remove::<crate::spring::Spring>(key); }) }
            let from = kit::glide(ui.ctx(), key, named, Some(named), crate::spring::Spring::smooth);
            let names: Vec<(String, bool)> = tabs.iter().map(|t| (t.0.clone(), t.2)).collect();
            let room = row.unwrap_or(Rect::from_min_max(pos2(head.left() + from + 22.0, head.top()), pos2(head.right() - used - 16.0, head.bottom())));
            // Where they would go past the tools, the one shown opens the list of them, as on a phone. They go while a
            // solve runs, as the rest.
            if kit::segments_fit(ui, &names, row.map_or(head.width() - used - 16.0 - named - 22.0, |r| r.width())) {
                let pressed = area(ui, room, row.unwrap_or(head), |ui| {
                    ui.multiply_opacity(a);
                    kit::segments(ui, &names)
                });
                if let Some(i) = pressed.filter(|_| a > 0.5) { out.push(tabs[i].1.clone()) }
            } else {
                let current = names.iter().find(|n| n.1).map(|n| n.0.clone()).unwrap_or_default();
                let open = menu == Menu::Pages;
                let bits = vec![Bit::Text(current, 14.0, 600, fade(ink(), a)), Bit::Icon(if open && motion.menu_open { icon::CHEVRON_UP } else { icon::CHEVRON_DOWN }, 15.0, fade(ink3(), a))];
                let r = area(ui, room, row.unwrap_or(head), |ui| press(Look::Soft, bits).height(40.0).padding(16.0, 0.0).spacing(8.0).opacity(a).id("pages").show(ui));
                if r.clicked() && a > 0.5 { out.push(on_menu(if open { Menu::Closed } else { Menu::Pages })) }
                // Its list opens under it, from its left, as wide as its names.
                if open {
                    let wide = names.iter().map(|n| crate::press::width(ui, &n.0, 15.0, 600)).fold(0.0, f32::max) + 66.0;
                    let top = r.rect.bottom() - window.top() + if low(window) { 30.0 } else { 10.0 };
                    pages_list = Some((tabs, vec2(window.right() - r.rect.left() - wide - 12.0, top), wide));
                }
            }
        }
        pen.end(Part::Tabs);
        // Drawn once the navigation is: the dialog stands over everything of the page.
        opened = drawer;
        // The navigation: every section in a row at the bottom, a coffee offered at its end; nothing of it while it is gone.
        if a > 0.0 || note.is_some() { on_controls(l.nav.center().y, changing.then_some(tone), || {
            let profile_tip = sync.as_ref().map_or_else(|| t("Profile"), |s| format!("{} · {}", t("Profile"), s.1));
            let all: Vec<(Section, char, String)> = MAIN.iter().map(|&(s, g, name)| (s, g, t(name))).chain(REST.iter().map(|&(s, g, name, _)| (s, g, if s == Section::Profile { profile_tip.clone() } else { t(name) }))).collect();
            // Each with its name where the window is wide enough for all of them, else a row of icons across it.
            let coffee = (icon::COFFEE, t("Buy me a coffee"));
            let named: Vec<f32> = all.iter().map(|x| x.2.split(" · ").next().unwrap_or_default().to_string()).map(|name| crate::press::galley(ui, name, 14.0, 600, ink(), f32::INFINITY).size().x + 21.0 + 8.0 + 32.0).collect();
            let whole = named.iter().sum::<f32>() + 50.0 <= l.nav.width();
            let icon = l.nav.width() / (named.len() + 1) as f32;
            let mut x = l.nav.left();
            let mut cells = vec![];
            for w in &named {
                let w = if whole { *w } else { icon };
                cells.push(Rect::from_min_size(pos2(x, l.nav.top()), vec2(w, 44.0)));
                x += w;
            }
            let last = if whole { l.nav.right() - 38.0 } else { x };
            // What the app has to say stands between the sections and the coffee, or in their place where it is too long.
            let mut a = a;
            if let Some(n) = note.take() {
                let free = Rect::from_min_max(pos2(x + 24.0, l.nav.top()), pos2(last - 12.0, l.nav.bottom()));
                let fits = whole && n.width(ui) <= free.width();
                if !fits { a *= (1.0 - telling * 2.0).max(0.0) }
                n.show(ui, if fits { free } else { l.nav }, telling, out);
            }
            // Round where there is but an icon.
            let own = |cell: Rect| if whole { cell } else { Rect::from_center_size(cell.center(), Vec2::splat(44.0)) };
            let lit = mark(ui, all.iter().position(|x| x.0 == section).map(|i| own(cells[i])), a);
            for ((s, g, name), cell) in all.into_iter().zip(cells) {
                let label = whole.then(|| name.split(" · ").next().unwrap_or_default().to_string());
                let r = nav_button(ui, cell, g, 21.0, lit(own(cell)), label.clone(), a);
                // What the icon does not say: its name, or how the account's changes stand.
                let r = if label.as_deref() == Some(name.as_str()) { r } else { kit::hint(r, name) };
                if r.clicked() { out.push(go(s)) }
            }
            if kit::hint(nav_button(ui, Rect::from_min_size(pos2(last, l.nav.top()), vec2(if whole { 50.0 } else { icon }, 44.0)), coffee.0, 21.0, 0.0, None, a), coffee.1).clicked() { crate::system::open_url(COFFEE); }
        }) }
    }
    pen.end(Part::Foot);
    pen.finish();
    if changing { set_tone(own) }
    if let Some(d) = sheet { bottom_sheet(ui, window, d, motion.drawer, out) }
    if phone && !solo && menu == Menu::Sections {
        // Closing, it says what it said: what was chosen in it has changed the page.
        let key = egui::Id::unique("sections-said");
        let mut about = about.map(|(n, v, m)| (n, v, pick(m)));
        let mut section = section;
        if motion.menu_open {
            ui.data_mut(|d| { d.insert_temp(key, (section, about.as_ref().map(|a| (a.0.clone(), a.1.clone())))); })
        } else if let Some((s, a)) = ui.data(|d| d.get_temp::<(Section, Option<(String, String)>)>(key)) {
            (section, about) = (s, a.map(|(n, v)| (n, v, on_menu(Menu::Closed))));
        }
        popover(ui, true, motion.menu, on_menu(Menu::Closed), 0.0, 0.0, out, |ui, out| sections(ui, section, user, signed_in, sync, about, |s| pick(go(s)), (mix, on_mix), version, out));
    } else if let Some((tabs, at, wide)) = pages_list {
        popover(ui, phone, motion.menu, on_menu(Menu::Closed), at.y, at.x, out, |ui, out| {
            if !phone { ui.set_width(wide) }
            let (size, tall) = if phone { (16.0, 52.0) } else { (15.0, 44.0) };
            for (name, m, on) in tabs {
                let bits = vec![Bit::Text(name, size, if on { 600 } else { 500 }, if on { ink() } else { ink2() }), Bit::Fill, Bit::Icon(icon::CHECK, 16.0, if on { ink() } else { Color::TRANSPARENT })];
                if press(Look::Tab { on }, bits).width(W::Fill).height(tall).padding(16.0, 0.0).show(ui).clicked() { out.push(pick(m)) }
            }
        });
    }
    if let Some(d) = opened { drawer_dialog(ui, window, d, motion.drawer, out) }
    if let Some(o) = overlay { area(ui, window, window, |ui| o(ui, out)) }
    // The system's icons are read on what is under them: the page, its colour, or the sheet over them.
    crate::system::system_icons(block::over(window.top() + 12.0, is_dark), if SHEET.get() { is_dark() } else { block::over(window.bottom() - 12.0, is_dark) });
}

/// What is under the controls from `top` down, while its colour changes: `tone` of the page's.
fn strip(ui: &Ui, window: Rect, top: f32, tone: f32) {
    ui.painter().rect_filled(Rect::from_min_max(pos2(window.left(), top), window.max + vec2(0.0, 2.0)), crate::shape::corners(block::corner(window, top), 0.0), shade_of(tone));
}

/// Draws controls whose middle is at `y`: on what the page stands on there, or on `tone` of its colour while it changes.
fn on_controls<R>(y: f32, tone: Option<f32>, f: impl FnOnce() -> R) -> R {
    let Some(k) = tone else { return block::over(y, f) };
    set_tone(k);
    on_block_if(k > 0.004, f)
}

/// A section's icon, `lit` as much as the pebble of the one shown is under it.
fn nav_button(ui: &mut Ui, cell: Rect, g: char, size: f32, lit: f32, label: Option<String>, a: f32) -> egui::Response {
    let c = fade(mix(ink3(), marked().1, lit), a);
    let mut bits = vec![Bit::Icon(g, size, c)];
    if let Some(name) = label { bits.push(Bit::Text(name, 14.0, 600, c)) }
    press(Look::Nav { on: false }, bits).spacing(8.0).padding(0.0, 0.0).opacity(a).enabled(a > 0.02).id(("nav", g)).show_at(ui, cell)
}

/// The pebble under the section shown: it glides from the one left to the one entered, as wide as it. Answers how much
/// of it is under a cell.
fn mark(ui: &Ui, cell: Option<Rect>, a: f32) -> impl Fn(Rect) -> f32 + use<> {
    let sides = cell.map(|to| [("nav-left", to.left()), ("nav-right", to.right())].map(|(id, v)| kit::glide(ui.ctx(), egui::Id::unique(id), v, Some(v), |v| crate::spring::Spring::with(v, 380.0, 0.86))));
    if let (Some(to), Some([left, right])) = (cell, sides) { crate::shape::pebble(ui.painter(), Rect::from_min_max(pos2(left, to.top()), pos2(right.max(left + 8.0), to.bottom())), fade(marked().0, a)) }
    move |cell| sides.map_or(0.0, |[left, right]| ((right.min(cell.right()) - left.max(cell.left())) / cell.width()).clamp(0.0, 1.0))
}

/// A phone page's row, under the thumb: what the page is about, its pages, its other tools; the pages to
/// list when their menu is open.
#[allow(clippy::too_many_arguments)]
fn phone_row<M: Clone>(ui: &mut Ui, row: Rect, tabs: Vec<(String, M, bool)>, tools: Vec<Piece<'_, M>>, a: f32, menu: Menu, on_menu: fn(Menu) -> M, pen: &mut crate::turn::Frame, out: &mut Vec<M>) -> Option<Vec<(String, M, bool)>> {
    let mut tools = tools.into_iter();
    let first = tools.next();
    let rest: Vec<Piece<'_, M>> = tools.collect();
    let clip = row.expand2(vec2(20.0, 4.0));
    let line = |ui: &mut Ui, rect: Rect, f: &mut dyn FnMut(&mut Ui)| area(ui, rect, clip, |ui| ui.horizontal_centered(|ui| {
        ui.spacing_mut().item_spacing.x = 8.0;
        f(ui);
        ui.min_rect().width()
    }).inner);
    // The room the pages take: what the other tools leave.
    let mut room = row;
    if let Some(first) = first {
        let mut first = Some(first);
        room.min.x += line(ui, row, &mut |ui| if let Some(f) = first.take() { f(ui, out) }) + 8.0;
    }
    room.max.x -= rest.len() as f32 * (44.0 + 8.0);
    let mut rest = Some(rest);
    line(ui, Rect::from_min_max(pos2(room.right() + 8.0, row.top()), row.max), &mut |ui| for tool in rest.take().into_iter().flatten() { tool(ui, out) });
    // A list of pages is a tool as the others: what it says changes with the page. The thumb of a few slides by itself.
    let mut pages_list = None;
    if tabs.len() > 2 {
        let current = tabs.iter().find(|t| t.2).map(|t| t.0.clone()).unwrap_or_default();
        let bits = vec![Bit::Text(current, 14.0, 600, fade(ink(), a)), Bit::Fill, Bit::Icon(icon::CHEVRON_UP, 15.0, fade(ink3(), a))];
        if press(Look::Soft, bits).padding(16.0, 0.0).id("pages").show_at(ui, room).clicked() { out.push(on_menu(if menu == Menu::Pages { Menu::Closed } else { Menu::Pages })) }
        if menu == Menu::Pages { pages_list = Some(tabs) }
        pen.end(Part::Tools);
    } else {
        pen.end(Part::Tools);
        let names: Vec<(String, bool)> = tabs.iter().map(|t| (t.0.clone(), t.2)).collect();
        if !tabs.is_empty() && let Some(i) = area(ui, room, clip, |ui| kit::segments_of(ui, &names, true)) { out.push(tabs[i].1.clone()) }
    }
    pages_list
}

/// What a phone's round button opens: who is here, then the sections that are not in the capsule, the one shown
/// marked.
#[allow(clippy::too_many_arguments)]
fn sections<M>(ui: &mut Ui, section: Section, user: String, signed_in: bool, sync: Option<(char, String)>, more: Option<(String, String, M)>, go: impl Fn(Section) -> M, mix: (&str, fn(&'static str) -> M), version: Option<(Search, Option<Update>, M)>, out: &mut Vec<M>) {
    let status = sync.map_or_else(|| if signed_in { t("Synchronized") } else { t("Sign in to keep your times everywhere") }, |s| s.1);
    egui::Frame::new().inner_margin(egui::Margin::symmetric(16, 4)).show(ui, |ui| {
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 12.0;
            if signed_in {
                kit::avatar(ui, &user, 44.0);
            } else {
                kit::disc(ui, 44.0, track(), |p, r| icon_at(p, r.center(), icon::USER, 20.0, ink3()));
            }
            ui.vertical(|ui| {
                ui.spacing_mut().item_spacing.y = 2.0;
                kit::tx1(ui, if signed_in { user } else { t("Not signed in") }, 17.0, 600, ink());
                kit::small(ui, status);
            });
        });
    });
    ui.add_space(2.0);
    let entry = |name: String, sub: String, g: char, on: bool, check: bool| {
        let lines = Bit::Lines(vec![(name, 16.0, if on { 600 } else { 500 }, ink()), (sub, 13.0, 400, ink3())], 1.0);
        let end = if check { Bit::Icon(icon::CHECK, 16.0, if on { ink() } else { Color::TRANSPARENT }) } else { Bit::Icon(icon::CHEVRON_RIGHT, 16.0, ink3()) };
        press(Look::Tab { on }, vec![Bit::Icon(g, 20.0, if on { ink() } else { ink3() }), lines, Bit::Fill, end]).width(W::Fill).height(60.0).padding(16.0, 0.0).spacing(14.0)
    };
    // What the page shown is about (the timer's puzzle), chosen from here.
    if let Some((name, value, m)) = more
        && entry(name, value, icon::LAYERS, false, false).show(ui).clicked()
    {
        out.push(m)
    }
    for &(s, g, name, sub) in REST.iter().filter(|r| r.0 != Section::Profile) {
        if entry(t(name), t(sub), g, s == section, true).show(ui).clicked() { out.push(go(s)) }
    }
    if let Some((search, update, m)) = version
        && build(ui, search, update)
    {
        out.push(m)
    }
    // The mixes of colours, tried from here: the page over the sheet wears them at once.
    ui.add_space(8.0);
    let per = 6;
    let w = (ui.available_width() - 24.0) / per as f32;
    for row in MIXES.chunks(per) {
        let (line, _) = ui.allocate_exact_size(vec2(ui.available_width(), 50.0), Sense::hover());
        for (i, one) in row.iter().enumerate() {
            let on = mix_of(mix.0).id == one.id;
            let at = pos2(line.left() + 12.0 + w * (i as f32 + 0.5), line.center().y);
            let r = ui.interact(Rect::from_center_size(at, vec2(w, 50.0)), egui::Id::unique(("mix", one.id)), Sense::click());
            r.widget_info(|| egui::WidgetInfo::selected(egui::Role::Button, true, on, t(one.name)));
            let k = kit::glide(ui.ctx(), r.id.with("on"), on as u8 as f32, Some(on as u8 as f32), crate::spring::Spring::quick).clamp(0.0, 1.1);
            let Duo { ground, colour, .. } = one.duo(is_dark());
            let p = ui.painter();
            if k > 0.01 { p.circle_stroke(at, 17.0 + 4.0 * k, egui::Stroke::new(2.5, fade(ink(), k))); }
            p.circle_filled(at, 17.0, ground);
            p.with_clip_rect(Rect::from_min_max(pos2(at.x - 18.0, at.y), at + vec2(18.0, 18.0)).intersect(ui.clip_rect())).circle_filled(at, 17.0, colour);
            if r.clicked() { out.push((mix.1)(one.id)) }
        }
    }
    ui.add_space(8.0);
    if press(Look::Primary, vec![Bit::Icon(icon::COFFEE, 20.0, on_acc()), Bit::Text(t("Buy me a coffee"), 16.0, 600, on_acc())]).width(W::Fill).height(54.0).spacing(10.0).id("menu-coffee").show(ui).clicked() {
        crate::system::open_url(COFFEE);
    }
    ui.add_space(6.0);
}

/// The menu's line about the app itself: which build it is, the search for a newer one, how far that one is, then the
/// button that puts it in its place. Whether it was pressed.
fn build(ui: &mut Ui, search: Search, update: Option<Update>) -> bool {
    let row = |look: Look, bits: Vec<Bit>| press(look, bits).width(W::Fill).height(60.0).padding(16.0, 0.0).spacing(14.0).id("menu-build");
    let lines = |name: String, sub: String| Bit::Lines(vec![(name, 16.0, 500, ink()), (sub, 13.0, 400, ink3())], 1.0);
    if let Some(coming) = update.and_then(|u| u.coming()) {
        let end = Bit::Text(format!("{coming} %"), 15.0, 600, ink());
        let r = row(Look::Tab { on: false }, vec![Bit::Icon(icon::REFRESH, 20.0, ink3()), lines(t("New version"), " ".into()), Bit::Fill, end]).show(ui);
        // Where the other lines say what they are.
        let bar = Rect::from_min_max(pos2(r.rect.left() + 50.0, r.rect.center().y + 9.0), pos2(r.rect.right() - 74.0, r.rect.center().y + 15.0));
        area(ui, bar, bar, |ui| kit::bar(ui, f32::from(coming) / 100.0, acc(), 6.0));
        return false;
    }
    if let Some(u) = update {
        let bits = vec![Bit::Icon(icon::REFRESH, 20.0, on_acc()), Bit::Text(t("New version"), 16.0, 600, on_acc()), Bit::Fill, Bit::Text(t(u.action()), 16.0, 600, on_acc()), Bit::Icon(icon::CHEVRON_RIGHT, 16.0, on_acc())];
        return row(Look::Primary, bits).show(ui).clicked();
    }
    let made = qbix_core::date::with_time(crate::system::build() as i64 * 60_000);
    let (sub, end) = match search {
        Search::Idle => (tf("Version of {0}", &[&made]), Some((icon::CHEVRON_RIGHT, ink3()))),
        Search::Asking => (t("Searching…"), None),
        Search::Newest => (t("You have the latest version"), Some((icon::CHECK, ok()))),
        Search::Lost => (t("The site does not answer, try again"), Some((icon::ALERT, bad()))),
        Search::Failed => (t("The update could not be installed"), Some((icon::ALERT, bad()))),
    };
    // Its arrows turn while it looks.
    let first = if search == Search::Asking { kit::turning(ui, icon::REFRESH, 20.0, ink3()) } else { Bit::Icon(icon::REFRESH, 20.0, ink3()) };
    let mut bits = vec![first, lines(t("Look for an update"), sub), Bit::Fill];
    bits.extend(end.map(|(g, colour)| Bit::Icon(g, 16.0, colour)));
    row(Look::Tab { on: false }, bits).show(ui).clicked()
}

/// Where a coffee is offered to the one making the app.
const COFFEE: &str = "https://buymeacoffee.com/vitrixxl";

/// What a drawer shows, its title over it. Another pane of it comes in from the side, as another page does: from the right
/// when it goes back to the one it opened from, from the left as it does.
fn drawer_pane<M: Clone>(ui: &mut Ui, d: Drawer<'_, M>, out: &mut Vec<M>) {
    let way = vec2(if d.back.is_some() { 1.0 } else { -1.0 }, 0.0);
    crate::swap::swap(ui, "drawer-pane", d.key.clone(), Some(way), |ui| {
        drawer_head(ui, &d.key, d.title, d.sub, d.back, d.close, out);
        (d.body)(ui, out);
    });
}

fn drawer_head<M: Clone>(ui: &mut Ui, pane: &str, title: String, sub: Option<String>, back: Option<M>, close: M, out: &mut Vec<M>) {
    let round = |g| press(Look::Soft, vec![Bit::Icon(g, 17.0, ink2())]).width(40.0).padding(0.0, 0.0);
    egui::Sides::new().shrink_left().show(
        ui,
        // In one pane, one title for the other, on as many lines as it takes: the way back that comes with it moves nothing at once.
        |ui| ui.vertical(|ui| crate::swap::fold(ui, ("drawer-head", pane), (&title, back.is_some()), |ui| {
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 10.0;
                if let Some(b) = back
                    && round(icon::BACK).show(ui).clicked()
                {
                    out.push(b)
                }
                ui.vertical(|ui| {
                    ui.spacing_mut().item_spacing.y = 4.0;
                    kit::tx(ui, title.clone(), 20.0, 600, ink());
                    if let Some(s) = sub { kit::tx(ui, s, 13.0, 500, ink3()); }
                });
            });
        })),
        |ui| ui.push_id("close", |ui| round(icon::CLOSE).show(ui).clicked()).inner,
    ).1.then(|| out.push(close));
}

/// A drawer's dialog, as wide as it is (on the desktop), or wider for what is seen better large.
const DRAWER: f32 = 540.0;
const DRAWER_WIDE: f32 = 760.0;
/// How far a phone's sheet hangs under the screen: its bottom corners are never seen.
const FOOT: f32 = 24.0;

/// A page's drawer on the desktop: a dialog over the page, its title and the way back at its top, what it shows under
/// them; it comes in from 0.8 of its size, transparent, and leaves the same way, as every dialog does.
fn drawer_dialog<M: Clone>(ui: &mut Ui, window: Rect, d: Drawer<'_, M>, open: f32, out: &mut Vec<M>) {
    let m = open.clamp(0.0, 1.0);
    if m <= 0.002 { return }
    if scrim(ui, window, 0.45 * m, egui::Id::unique("drawer")) { out.push(d.close.clone()) }
    let w = (if d.wide { DRAWER_WIDE } else { DRAWER }).min(window.width() - 64.0);
    let h = if low(window) { window.height() - 24.0 } else { (window.height() * 0.84).min(780.0) };
    // As wide as the pane shown, which it follows; what it shows is laid out at once in the width it will have.
    let whole = Rect::from_center_size(window.center(), vec2(w, h));
    let rect = Rect::from_center_size(window.center(), vec2(crate::shelf::follow(ui, "drawer-width", w), h));
    float(ui, egui::Id::unique("drawer-layer"), rect, m, |ui| {
        // The pane's colour, under which its cards and lists were made to show.
        draw_surface(ui.painter(), &dialog_surface(), rect, 1.0);
        ui.interact(rect, egui::Id::unique("drawer-panel"), Sense::click());
        let inner = whole.shrink2(vec2(24.0, if low(window) { 14.0 } else { 22.0 }));
        let ctx = ui.ctx().clone();
        kit::modal(&ctx, || {
            area(ui, inner, rect, |ui| {
                ui.spacing_mut().item_spacing.y = 18.0;
                drawer_pane(ui, d, out);
            })
        });
    });
}

fn bottom_sheet<M: Clone>(ui: &mut Ui, window: Rect, d: Drawer<'_, M>, open: f32, out: &mut Vec<M>) {
    let o = open.clamp(0.0, 1.2);
    if o <= 0.002 { return }
    if o > 0.5 { SHEET.set(true) }
    // Across the whole screen and against its bottom: only its top corners show, its foot hangs under the screen.
    let top = window.top() + window.height() / 8.0 + FOOT + window.height() * 0.9 * (1.0 - o);
    let pane = Rect::from_min_max(pos2(window.left(), top), pos2(window.right(), window.bottom() + FOOT));
    let veil = ui.interact(window, egui::Id::unique("sheet-scrim"), Sense::click()).clicked();
    let (by, shut) = pull(ui, egui::Id::unique("sheet-pane"), pane);
    if veil || shut { out.push(d.close.clone()) }
    fill(ui.painter(), window, 0.0, fade(Color::BLACK, 0.45 * o.min(1.0) * (1.0 - by / pane.height()).max(0.0)));
    let pane = pane.translate(vec2(0.0, by));
    draw_surface(ui.painter(), &bottom_surface(), pane, 1.0);
    let inner = Rect::from_min_max(pane.min + vec2(20.0, 12.0), pane.max - vec2(20.0, (bars(ui).1 + 10.0).max(28.0) + 2.0 * FOOT));
    let ctx = ui.ctx().clone();
    kit::modal(&ctx, || {
        // As wide as the pane: a band in it reaches its sides.
        afloat(ui, inner, Rect::from_min_max(pos2(pane.left(), inner.top() - 2.0), pos2(pane.right(), inner.bottom() + 2.0)), |ui| {
            ui.spacing_mut().item_spacing.y = 16.0;
            grab(ui);
            drawer_pane(ui, d, out);
        })
    });
}

/// How far a phone's sheet at `pane` is pulled down by the finger, and whether it was let go far or fast enough to
/// close it. Out of the finger's hold it always goes back to its place, as it closes too: the next opening is whole. What scrolls in it keeps its own drags; the rest pulls it.
fn pull(ui: &Ui, id: egui::Id, pane: Rect) -> (f32, bool) {
    let key = id.with("pull");
    let by = ui.data(|d| d.get_temp::<crate::spring::Spring>(key)).map_or(0.0, |s| s.value);
    let r = ui.interact(pane.translate(vec2(0.0, by)), id, Sense::click_and_drag());
    let (dt, speed, touched) = ui.input(|i| (i.stable_dt, i.pointer.velocity().y, i.pointer.latest_pos().is_some()));
    // Read before the data is held: the response asks the context, which the data's lock would block.
    let (dragged, stopped, delta) = (r.dragged(), r.drag_stopped(), r.drag_delta().y);
    // The speed the finger had as it was lifted: the frame that lifts it has none.
    let fling = key.with("fling");
    if dragged { ui.data_mut(|d| d.insert_temp(fling, speed)); }
    let shut = stopped && (by > pane.height().min(600.0) * 0.25 || ui.data(|d| d.get_temp::<f32>(fling)).unwrap_or(0.0) > 900.0);
    let (by, moving) = ui.data_mut(|d| {
        let s = d.get_temp_mut_or_insert_with(key, || crate::spring::Spring::dialog(0.0));
        // A touch the system takes back (its own gestures, a capture of the screen) ends without being let go.
        if dragged && touched { s.set((s.value + delta).max(0.0)) } else { s.to(0.0) }
        (s.value, s.step(dt))
    });
    if moving { ui.ctx().request_repaint() }
    (by, shut)
}

/// The small bar a sheet is grabbed by.
fn grab(ui: &mut Ui) {
    let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), 4.0), Sense::hover());
    fill(ui.painter(), Rect::from_center_size(rect.center(), vec2(40.0, 4.0)), 9.0, line2());
}

/// A veil over the window, darker as `alpha` grows; true when it was pressed (what closes what is over it).
fn scrim(ui: &mut Ui, window: Rect, alpha: f32, id: egui::Id) -> bool {
    fill(ui.painter(), window, 0.0, fade(Color::BLACK, alpha));
    ui.interact(window, id.with("scrim"), Sense::click()).clicked()
}

/// What the app has to say for a moment, in the room given: flat on what is there, never over what is read. Its words,
/// its button if it has one, and a cross that sends it away.
struct Note<M> {
    told: Told<M>,
    close: M,
}

impl<M: Clone> Note<M> {
    const CROSS: f32 = 40.0;
    /// The room of "100 %".
    const SHARE: f32 = 48.0;

    /// How wide it is on one line.
    fn width(&self, ui: &Ui) -> f32 {
        let of = |s: &str, weight: u16| crate::press::galley(ui, s.to_string(), 15.0, weight, ink(), f32::INFINITY).size().x;
        let end = match &self.told { Told { share: Some(_), .. } => Self::SHARE + 14.0, Told { action: Some((name, _)), .. } => of(name, 600) + 28.0 + 14.0, _ => 0.0 };
        of(&self.told.text, 500) + end + 8.0 + Self::CROSS
    }

    /// Drawn `k` of the way in: against the right of `r`, or, on a phone, its words from the left.
    fn show(self, ui: &mut Ui, r: Rect, k: f32, out: &mut Vec<M>) {
        let k = k.clamp(0.0, 1.0);
        let left = if kit::phone() { r.left() } else { r.left().max(r.right() - self.width(ui)) };
        let r = Rect::from_min_max(pos2(left, r.top()), r.max).translate(vec2(0.0, (1.0 - k) * 10.0));
        let mut x = r.right();
        let mut place = |w: f32, h: f32, gap: f32| {
            let at = Rect::from_min_max(pos2(x - w, r.center().y - h / 2.0), pos2(x, r.center().y + h / 2.0));
            x = at.left() - gap;
            at
        };
        let on = k > 0.02;
        let cross = place(Self::CROSS, 40.0, 8.0);
        let shut = press(Look::Ghost, vec![Bit::Icon(icon::CLOSE, 18.0, fade(ink(), k))]).padding(0.0, 0.0).opacity(k).enabled(on).id("note-close").show_at(ui, cross);
        if kit::hint(shut, t("Close")).clicked() { out.push(self.close) }
        let Told { text, share, action } = self.told;
        if let Some(share) = share {
            let at = place(Self::SHARE, 38.0, 14.0);
            crate::press::label_at(ui.painter(), at.right_center(), egui::Align2::RIGHT_CENTER, &format!("{share} %"), 15.0, 600, fade(ink(), k));
        } else if let Some((name, m)) = action {
            let w = crate::press::galley(ui, name.clone(), 15.0, 600, ink(), f32::INFINITY).size().x + 28.0;
            if press(Look::Soft, vec![Bit::Text(name, 15.0, 600, fade(ink(), k))]).padding(0.0, 0.0).opacity(k).enabled(on).id("note-action").show_at(ui, place(w, 38.0, 14.0)).clicked() { out.push(m) }
        }
        // Long words take a second line, smaller.
        let room = x - r.left();
        let mut words = crate::press::galley(ui, text.clone(), 15.0, 500, fade(ink(), k), room);
        if words.rows.len() > 1 { words = crate::press::galley(ui, text, 13.5, 500, fade(ink(), k), room) }
        // What goes on has its bar under its words.
        let under = if share.is_some() { 12.0 } else { 0.0 };
        let top = r.center().y - (words.size().y + under) / 2.0;
        let bar = Rect::from_min_size(pos2(r.left(), top + words.size().y + under - 4.0), vec2(room, 4.0));
        ui.painter().galley(pos2(r.left(), top), words, egui::Color32::WHITE);
        if let Some(share) = share { area(ui, bar, bar, |ui| ui.scope(|ui| { ui.set_opacity(k); kit::bar(ui, f32::from(share) / 100.0, acc(), 4.0) })); }
    }
}

/// The size of what floats, kept under `id`: `grown` before it is drawn, `grow` once what it holds is known. It opens at
/// the size it asks for (the frame that finds it out is run again before it is shown); what changes in it then makes it
/// grow or shrink on a spring.
#[derive(Clone, Copy)]
struct Grown {
    size: [crate::spring::Spring; 2],
    /// The frame it was last drawn in: not the one before, and it opens again.
    at: u64,
    /// The frame it opened in, laid out twice: what the second time finds is its size too.
    opened: u64,
}

fn grown(ui: &Ui, id: egui::Id, guess: Vec2) -> Vec2 { ui.data(|d| d.get_temp::<Grown>(id)).map_or(guess, |g| vec2(g.size[0].value, g.size[1].value)) }

fn grow(ui: &Ui, id: egui::Id, asked: Vec2) {
    let (now, dt) = (ui.ctx().cumulative_frame_nr(), ui.input(|i| i.stable_dt).min(1.0 / 20.0));
    let known = ui.data(|d| d.get_temp::<Grown>(id));
    let opens = known.is_none_or(|g| g.at + 1 < now || g.opened == now);
    let mut g = known.unwrap_or(Grown { size: [crate::spring::Spring::dialog(asked.x), crate::spring::Spring::dialog(asked.y)], at: now, opened: now });
    if opens { g.opened = now }
    let mut moving = false;
    for (s, to) in g.size.iter_mut().zip([asked.x, asked.y]) {
        if opens || (s.target - to).abs() > 0.5 { if opens { s.set(to) } else { s.to(to) } }
        // The springs' own rest is finer than what is seen of a size.
        if (s.value - s.target).abs() < 0.2 { s.set(s.target) } else { moving |= s.step(dt) }
    }
    if opens && known.is_none_or(|k| (vec2(k.size[0].value, k.size[1].value) - asked).length() > 0.5) { ui.ctx().request_discard("what floats was measured") }
    if moving { ui.ctx().request_repaint() }
    g.at = now;
    ui.data_mut(|d| { d.insert_temp(id, g); });
}

/// What tells one floating thing from another: where in the code it is drawn from. One that closes as another opens has
/// its own size and its own place.
#[track_caller]
fn spot(what: &'static str) -> egui::Id { egui::Id::unique((what, std::panic::Location::caller())) }

/// A menu closed by a press outside it: floating at a place of the window (`top`, `right`), or rising from the
/// bottom of a phone, where the thumb is. As tall as what it holds, within the window: past that, it scrolls.
#[allow(clippy::too_many_arguments)]
#[track_caller]
pub fn popover<M>(ui: &mut Ui, phone: bool, m: f32, close: M, top: f32, right: f32, out: &mut Vec<M>, content: impl FnOnce(&mut Ui, &mut Vec<M>)) {
    let m = m.clamp(0.0, 1.0);
    let window = ui.max_rect();
    if phone {
        let id = spot("menu");
        let veil = ui.interact(window, id.with("scrim"), Sense::click()).clicked();
        if m > 0.5 { SHEET.set(true) }
        let foot = if crate::system::android() { bars(ui).1 + 12.0 } else { 16.0 } + FOOT;
        // Measured first: it rises from under the screen, whole, and leaves the same way.
        let (measured, most) = (grown(ui, id, Vec2::INFINITY).y, window.height() * 0.875 + FOOT);
        let h = measured.min(most);
        // Closed, it is under the screen with its shadow: neither is there one frame and gone the next.
        let y = window.bottom() + FOOT + bottom_surface().blur * (1.0 - m) - h * m;
        let (by, shut) = pull(ui, id.with("pane"), Rect::from_min_max(pos2(window.left(), y), pos2(window.right(), y + h)));
        if veil || shut { out.push(close) }
        fill(ui.painter(), window, 0.0, fade(Color::BLACK, 0.45 * m * (1.0 - by / h).max(0.0)));
        let pane = Rect::from_min_max(pos2(window.left(), y + by), pos2(window.right(), y + by + h));
        draw_surface(ui.painter(), &bottom_surface(), pane, 1.0);
        let inner = Rect::from_min_max(pane.min + vec2(12.0, 12.0), pos2(pane.right() - 12.0, pane.bottom() - foot));
        let ctx = ui.ctx().clone();
        let used = kit::modal(&ctx, || {
            afloat(ui, inner, window, |ui| {
                ui.spacing_mut().item_spacing.y = 8.0;
                grab(ui);
                let rows = |ui: &mut Ui| {
                    ui.spacing_mut().item_spacing.y = 2.0;
                    content(ui, out);
                    ui.min_rect().height()
                };
                // What fits is not in a scroll, which would keep the finger's drags: anywhere, they pull the sheet.
                if measured <= most { ui.scope(rows).inner } else { kit::scroll(ui, "menu-content", rows) }
            })
        });
        // The room over it, its bar and the gap under that.
        grow(ui, id, vec2(0.0, used + 12.0 + 12.0 + foot));
        return;
    }
    let id = spot("menu");
    if ui.interact(window, id.with("outside"), Sense::click()).clicked() { out.push(close) }
    let size = grown(ui, id, vec2(240.0, 200.0));
    let top = clear(ui, window).top() + top - if low(window) { 20.0 } else { 0.0 };
    let rect = Rect::from_min_size(pos2(window.right() - right - size.x, top), vec2(size.x, size.y.min(window.bottom() - 16.0 - top)));
    let used = menu_pane(ui, id, rect, m, 200.0, |ui| content(ui, out));
    grow(ui, id, used);
}

/// What floats over the page at `rect` (a dialog, a menu, the toast, a tooltip), whole: it comes in from 0.8 of its
/// size about its middle, transparent, as `m` goes to 1, and leaves the same way. Drawn opaque by `add`, on a layer of
/// its own that egui knows as an area: the pointer over it is over it (its scrolls take the wheel, its buttons the
/// presses), not over the page under it.
fn float<R>(ui: &Ui, id: egui::Id, rect: Rect, m: f32, add: impl FnOnce(&mut Ui) -> R) -> R { float_in(ui.ctx(), egui::LayerId::new(egui::Order::Foreground, id), rect, m, add) }

fn float_in<R>(ctx: &egui::Context, layer: egui::LayerId, rect: Rect, m: f32, add: impl FnOnce(&mut Ui) -> R) -> R {
    let s = 0.8 + 0.2 * m;
    ctx.set_transform_layer(layer, egui::emath::TSTransform::new(rect.center().to_vec2() * (1.0 - s), s));
    // The fade is `m`'s alone, not egui's own over it; a tooltip lets the pointer through.
    egui::Area::new(layer.id).order(layer.order).fixed_pos(rect.min).movable(false).constrain(false).fade_in(false).interactable(layer.order != egui::Order::Tooltip).show(ctx, |ui| {
        ui.set_min_size(rect.size());
        ui.set_max_size(rect.size());
        ui.multiply_opacity(m);
        add(ui)
    }).inner
}

/// A word over what it tells of (`by`), floating as the rest does, kept inside the window: it comes and goes with
/// `on`, holding what it last said where it said it while it leaves.
pub fn bubble(ctx: &egui::Context, id: egui::Id, on: Option<(Rect, String)>, above: bool, material: crate::surface::Material, colour: Color) {
    let held = id.with("bubble");
    let Some((by, text)) = on.clone().or_else(|| ctx.data(|d| d.get_temp::<(Rect, String)>(held))) else { return };
    let shown = on.is_some() as u8 as f32;
    let m = kit::glide(ctx, id.with("bubble-m"), 0.0, Some(shown), crate::spring::Spring::dialog).clamp(0.0, 1.0);
    if on.is_some() { ctx.data_mut(|d| { d.insert_temp(held, (by, text.clone())); }) } else if m <= 0.002 { ctx.data_mut(|d| { d.remove::<(Rect, String)>(held); }) }
    if m <= 0.002 { return }
    let words = crate::words::inked(ctx, &text, 13.0, 500, crate::words::Fit::Line, colour);
    let size = words.size() + vec2(20.0, 12.0);
    let window = ctx.content_rect().shrink(8.0);
    let (over, under) = (by.top() - size.y - 6.0, by.bottom() + 6.0);
    let y = if above { if over >= window.top() { over } else { under } } else if under + size.y <= window.bottom() { under } else { over };
    let rect = Rect::from_min_size(pos2((by.center().x - size.x / 2.0).min(window.right() - size.x).max(window.left()), y), size);
    float_in(ctx, egui::LayerId::new(egui::Order::Tooltip, id.with("bubble-layer")), rect, m, |ui| {
        draw_surface(ui.painter(), &material, rect, 1.0);
        ui.painter().galley(rect.min + vec2(10.0, 6.0), words, egui::Color32::WHITE);
    });
}

/// A menu's pane at `rect`, floating, and what it holds, which scrolls when it is taller; the size it asks for.
fn menu_pane(ui: &Ui, id: egui::Id, rect: Rect, m: f32, min_width: f32, content: impl FnOnce(&mut Ui)) -> Vec2 {
    let ctx = ui.ctx().clone();
    kit::modal(&ctx, || {
        float(ui, id.with("layer"), rect, m, |ui| {
            draw_surface(ui.painter(), &float_surface(), rect, 1.0);
            ui.interact(rect, id.with("panel"), Sense::click());
            area(ui, rect.shrink(6.0), rect, |ui| {
                kit::scroll(ui, "menu", |ui| {
                    ui.set_min_width(min_width);
                    ui.spacing_mut().item_spacing.y = 2.0;
                    content(ui);
                    ui.min_rect().size()
                })
            })
        })
    }) + vec2(12.0, 12.0)
}

/// A menu where the pointer was pressed (a right press): kept inside the window, closed by a press outside it.
pub fn menu_at<M>(ui: &mut Ui, m: f32, at: egui::Pos2, close: M, out: &mut Vec<M>, content: impl FnOnce(&mut Ui, &mut Vec<M>)) {
    let m = m.clamp(0.0, 1.0);
    let window = ui.max_rect();
    let outside = ui.interact(window, egui::Id::unique("context-outside"), Sense::click());
    if outside.clicked() || outside.secondary_clicked() { out.push(close) }
    let id = egui::Id::unique("context");
    let size = grown(ui, id, vec2(240.0, 160.0));
    let x = at.x.min(window.right() - size.x - 8.0).max(window.left() + 8.0);
    let y = if at.y + size.y > window.bottom() - 8.0 { (at.y - size.y).max(window.top() + 8.0) } else { at.y };
    let rect = Rect::from_min_size(pos2(x, y), size);
    let used = menu_pane(ui, id, rect, m, 228.0, |ui| content(ui, out));
    grow(ui, id, used);
}

/// The room inside a dialog, around what it says.
pub const DIALOG_PAD: f32 = 20.0;

/// A dialog: what it says, then its answers at the bottom right, in a darker band of their own under a hairline.
#[allow(clippy::too_many_arguments)]
#[track_caller]
pub fn dialog<M>(ui: &mut Ui, m: f32, close: M, width: f32, out: &mut Vec<M>, content: impl FnOnce(&mut Ui, &mut Vec<M>), answers: impl FnOnce(&mut Ui, &mut Vec<M>)) { dialog_at(ui, m, close, width, None, out, content, answers) }

/// The line of a dialog's answers.
const ANSWERS: f32 = 36.0 + 2.0 * 12.0;

/// How tall what a dialog holds may be before it scrolls.
pub fn dialog_room(window: Rect, top: Option<f32>) -> f32 { window.height() - 48.0 - top.map_or(0.0, |y| y - window.top()) - ANSWERS - 2.0 * DIALOG_PAD }

/// A dialog as `dialog` draws it, its top at `top` when given (what grows as it is used stays where it began).
#[allow(clippy::too_many_arguments)]
#[track_caller]
pub fn dialog_at<M>(ui: &mut Ui, m: f32, close: M, width: f32, top: Option<f32>, out: &mut Vec<M>, content: impl FnOnce(&mut Ui, &mut Vec<M>), answers: impl FnOnce(&mut Ui, &mut Vec<M>)) {
    let m = m.clamp(0.0, 1.0);
    let window = ui.max_rect();
    let id = spot("dialog");
    if scrim(ui, window, 0.45 * m, id) { out.push(close) }
    let w = width.min(window.width() - 32.0 - 2.0 * DIALOG_PAD) + 2.0 * DIALOG_PAD;
    // As tall as what it holds, within the window: past that, what it says scrolls between its title and its answers.
    let room = dialog_room(window, top) + ANSWERS + 2.0 * DIALOG_PAD;
    let h = grown(ui, id, vec2(0.0, 200.0)).y.min(room.max(160.0));
    let rect = match top { Some(y) => Rect::from_min_size(pos2(window.center().x - w / 2.0, y), vec2(w, h)), None => Rect::from_center_size(window.center(), vec2(w, h)) };
    let ctx = ui.ctx().clone();
    let used = kit::modal(&ctx, || float(ui, id.with("layer"), rect, m, |ui| {
        let surface = dialog_surface();
        draw_surface(ui.painter(), &surface, rect, 1.0);
        ui.interact(rect, id.with("panel"), Sense::click());
        let foot = Rect::from_min_max(pos2(rect.left(), rect.bottom() - ANSWERS), rect.max);
        // The dialog's own shape, cut: alone, it is too low to have corners as round.
        ui.painter().with_clip_rect(foot.intersect(ui.clip_rect())).rect_filled(rect, surface.radius, fade(shade(), 0.22));
        ui.painter().hline(foot.x_range(), foot.top(), egui::Stroke::new(1.0, line2()));
        let said = Rect::from_min_max(rect.min + vec2(DIALOG_PAD, DIALOG_PAD), pos2(rect.right() - DIALOG_PAD, foot.top() - DIALOG_PAD));
        let used = area(ui, said, rect, |ui| {
            kit::scroll(ui, "dialog-content", |ui| {
                content(ui, out);
                ui.min_rect().height()
            })
        });
        area(ui, foot.shrink2(vec2(DIALOG_PAD, 12.0)), foot, |ui| {
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                ui.spacing_mut().item_spacing.x = 8.0;
                answers(ui, out)
            })
        });
        used + 2.0 * DIALOG_PAD + ANSWERS
    }));
    grow(ui, id, vec2(0.0, used));
}

/// A deletion's question: what is asked, what it does, the answer that does it in the alarm's colour and the way out.
/// A dialog on the desktop; on a phone a sheet under the thumb, pulled down to leave, its answers across it.
#[allow(clippy::too_many_arguments)]
#[track_caller]
pub fn confirm<M: Clone>(ui: &mut Ui, phone: bool, m: f32, question: String, detail: String, action: String, yes: M, no: M, out: &mut Vec<M>) {
    let said = |ui: &mut Ui| {
        ui.spacing_mut().item_spacing.y = 6.0;
        kit::tx(ui, question, 19.0, 700, ink());
        kit::tx(ui, detail, 14.0, 400, ink2());
    };
    let answer = |look, name, phone| {
        let b = kit::button(look, None, name, false);
        if phone { b.width(W::Fill).height(50.0) } else { b.height(36.0) }
    };
    if phone {
        return popover(ui, true, m, no.clone(), 0.0, 0.0, out, |ui, out| {
            egui::Frame::new().inner_margin(egui::Margin { left: 8, right: 8, top: 8, bottom: 0 }).show(ui, |ui| {
                said(ui);
                ui.add_space(18.0);
                ui.spacing_mut().item_spacing.y = 8.0;
                if answer(Look::Alarm, action, true).show(ui).clicked() { out.push(yes) }
                if answer(Look::Outline, t("Cancel"), true).show(ui).clicked() { out.push(no) }
            });
        });
    }
    dialog(ui, m, no.clone(), 440.0, out, |ui, _| said(ui), |ui, out| {
        if answer(Look::Alarm, action, false).show(ui).clicked() { out.push(yes) }
        if answer(Look::Outline, t("Cancel"), false).show(ui).clicked() { out.push(no) }
    });
}

/// The sync's state for the rail: an icon and what it means.
pub fn sync_badge(state: &crate::ctx::SyncState, pending: usize) -> Option<(char, String)> {
    use crate::ctx::SyncState::*;
    Some(match state {
        Local => return None,
        Syncing => (icon::REFRESH, t("Synchronizing…")),
        Synced if pending == 0 => (icon::CLOUD, t("Synchronized")),
        Synced => (icon::CLOUD_OFF, qbix_core::tf("{0} changes waiting", &[&pending])),
        Offline => (icon::CLOUD_OFF, qbix_core::tf("Offline · {0} changes waiting", &[&pending])),
        SignIn => (icon::ALERT, t("Sign in again to synchronize")),
        Error(e) => (icon::ALERT, e.clone()),
    })
}
