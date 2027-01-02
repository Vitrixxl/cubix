//! The frame every page sits in: the page on the ground, its colour standing on the window's bottom (`block`), and there
//! what is pressed: the sections' icons, and on a phone, over them, the page's puzzle, its pages, its tools
//! and its main button. Menus and the drawer rise from the bottom of a phone, float over the desktop's page.
use crate::icon;
use crate::lifted::painted;
use crate::kit;
use crate::page::{Drawer, Piece, View};
use crate::press::{Bit, Look, W, press};
use crate::block::{self, Standing};
use crate::surface::{draw_surface, fill};
use crate::theme::*;
use crate::turn::{Part, Reach, Turn};
use egui::{Rect, Sense, Ui, UiBuilder, Vec2, pos2, vec2};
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
pub const MAIN: [(Section, char, &str); 4] = [(Section::Timer, icon::TIMER, "Timer"), (Section::Training, icon::DUMBBELL, "Training"), (Section::Algs, icon::GRID, "Algs"), (Section::Challenges, icon::TROPHY, "Challenges")];
/// The rest: behind the last button on a phone, but for the first of them, which has its own; all in the desktop's row.
pub const REST: [(Section, char, &str, &str); 5] = [
    (Section::Social, icon::CHAT, "Social", "Messages, friends, groups, coaching"),
    (Section::Profile, icon::USER, "Profile", "Records, statistics, awards, analysis"),
    (Section::Devices, icon::BLUETOOTH, "Devices", "Smart cubes"),
    (Section::Settings, icon::SETTINGS, "Settings", "Account, appearance, data"),
    (Section::Help, icon::HELP, "Help", "Guides"),
];

/// The sections of a phone's navigation, in its order.
pub fn phone_order() -> impl Iterator<Item = Section> { MAIN.iter().map(|m| m.0).chain([REST[0].0]) }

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

/// Who is here, for a phone's menu: the name, the level and how far into it, the best time of what is practised and its
/// name, the cube connected.
#[derive(Default)]
pub struct Me {
    pub name: String,
    pub level: (u32, f32),
    pub record: Option<(String, String)>,
    pub cube: Option<String>,
}

pub struct Frame<'a, M> {
    pub section: Section,
    /// The one a finger takes the page from.
    pub swiped: Option<Section>,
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
    pub me: Me,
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
        let [_, top, ..] = crate::system::bars(ui.ctx());
        return ((top + 8.0).max(40.0), block::foot() + block::pad())
    }
    let (whole, safe) = (ui.ctx().viewport_rect(), ui.ctx().content_rect());
    ((safe.top() - whole.top()).max(0.0) + 12.0, block::foot() + block::pad())
}

/// A wide window but for what Android's bars cover of it, on any of its sides: what is pressed keeps its margins from the
/// buttons, and clears the rest.
fn clear(ui: &Ui, window: Rect) -> Rect {
    let [left, top, right, foot] = crate::system::bars(ui.ctx());
    let past = |bar: f32, margin: f32| (bar + 4.0 - margin).max(0.0);
    Rect::from_min_max(window.min + vec2(past(left, 40.0), past(top, if low(window) { 8.0 } else { 26.0 })), window.max - vec2(past(right, 40.0), foot))
}

/// A phone's menu as it was last drawn: what it held, how its dock stood, and when.
struct Held {
    at: u64,
    on: Vec<egui::epaint::ClippedShape>,
    stands: block::Stands,
    /// How far the sheet chosen in it has come.
    m: f32,
}

thread_local! {
    static MENU: std::cell::RefCell<Option<Held>> = const { std::cell::RefCell::new(None) };
    /// Whether a phone's sheet stands over the window's foot, in the frame drawn.
    static SHEET: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

/// Whether a wide window has little height (a phone lying down): the frame around the page keeps closer to its sides.
fn low(window: Rect) -> bool { window.height() < 480.0 }

/// Where things lie in the window: what is pressed at the bottom, then the page's floor over it.
struct Lay {
    nav: Rect,
    /// A phone's row (the puzzle, the pages, the tools) and the room of its page's main button, the round tools beside it.
    row: Option<Rect>,
    start: Option<Rect>,
    aside: Option<Rect>,
    floor: f32,
}

/// Between things side by side on a phone's dock.
const APART: f32 = 8.0;
/// How wide `n` round tools are.
fn rounds(n: usize) -> f32 { n as f32 * (block::LINE + APART) - APART }

fn lay(window: Rect, phone: bool, bottom: f32, start: bool, row: bool, aside: usize) -> Lay {
    let side = if phone { 20.0 } else { 40.0 };
    let across = |top: f32, bottom: f32| Rect::from_min_max(pos2(window.left() + side, top), pos2(window.right() - side, bottom));
    if !phone {
        let low = low(window);
        let nav = across(window.bottom() - 44.0, window.bottom()).translate(vec2(0.0, -block::float() - block::pad()));
        let gap = if low { 8.0 } else { 12.0 };
        let start = start.then(|| across(nav.top() - gap - if low { 46.0 } else { 54.0 }, nav.top() - gap));
        return Lay { nav, row: None, start, aside: None, floor: start.map_or(nav.top(), |s| s.top()) - block::pad() };
    }
    let mut y = window.bottom() - bottom;
    let mut take = |h: f32, gap: f32| {
        let r = across(y - h, y);
        y -= h + gap;
        r
    };
    let nav = take(48.0, 10.0);
    let row = row.then(|| take(44.0, 10.0));
    let mut start = start.then(|| take(if row.is_some() { 54.0 } else { block::LINE }, 10.0));
    let floor = start.or(row).unwrap_or(nav).top() - block::pad();
    // What is round lies at its end.
    let aside = start.as_mut().filter(|_| aside > 0).map(|s| {
        let at = s.with_min_x(s.right() - rounds(aside));
        s.max.x = at.left() - APART;
        at
    });
    Lay { nav, row, start, aside, floor }
}

/// How large a phone's page says its title.
const TITLE: f32 = 34.0;
/// How tall is what chooses which of two things a phone's page shows, over its dock.
const PANES: f32 = 48.0;
/// How much wider a phone's section is in the navigation when it opens its pages: room for what says so.
const OPENS: f32 = 22.0;

/// A page's title, what it says under it, wrapped in `width`: laid out, so that the page knows where to begin.
fn words(ui: &Ui, title: &str, say: Option<&str>, width: f32, size: f32, a: f32) -> Vec<std::sync::Arc<egui::Galley>> {
    let mut out = vec![];
    if !title.is_empty() { out.push(crate::press::galley(ui, title.to_string(), size, 600, fade(ink(), a), width)) }
    if let Some(s) = say { out.push(crate::press::galley(ui, s.to_string(), if kit::phone() { 17.0 } else { 15.0 }, 500, fade(acc_ink(), a), width)) }
    out
}

pub fn frame<M: Clone>(ui: &mut Ui, f: Frame<'_, M>, out: &mut Vec<M>) {
    let Frame { section, swiped, view, turn, motion, phone, toast, toast_close, go, sync, menu, on_menu, pick, me, signed_in, stand } = f;
    let a = view.chrome;
    // The whole window, under the notch and the home line too; what is placed in it keeps clear of them.
    let window = ui.ctx().viewport_rect();
    fill(ui.painter(), window, 0.0, ground());
    SHEET.set(false);
    crate::lifted::want(view.drawer.as_ref().filter(|_| phone && motion.drawer > 0.002).and_then(|d| d.from));
    let View { title, lead, tabs, panes, faces, mut tools, aside, body, drawer, overlay, more: about, solo, say, block, .. } = view;
    let aside = if phone { aside } else {
        tools.extend(aside);
        vec![]
    };
    let e = motion.enter.clamp(0.0, 1.0);
    turn.dock(phone && !solo);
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
        pen.stands(stand.draw(ui.painter(), window, &block, 0.0, turn.fresh()));
        pen.end(Part::Ground);
        block::set_start_room(ui, None);
        let (top, bottom, sides) = if !phone { (if low(window) { 12.0 } else { 30.0 }, block::float() + block::pad(), 40.0) } else if crate::system::android() { (bars(ui).0, bars(ui).1, 20.0) } else { (12.0, bars(ui).1, 20.0) };
        let room = if phone { window } else { clear(ui, window) };
        let rect = Rect::from_min_max(room.min + vec2(sides, top), room.max - vec2(sides, bottom));
        show(ui, rect, out);
        pen.end(Part::Tabs);
        // The end of a training has its figures in a sheet.
        if phone { sheet = drawer }
        // A training on its own has no navigation: at the end of its top line, what was there covered by the ground.
        if let Some(n) = note.take() {
            let line = Rect::from_min_max(pos2(rect.left() + 108.0, rect.top()), pos2(rect.right(), rect.top() + 44.0));
            let r = if phone { line } else { Rect::from_min_max(pos2(line.left().max(line.right() - n.width(ui)), line.top()), line.max) };
            fill(ui.painter(), r.expand2(vec2(6.0, 2.0)), 0.0, fade(ground(), telling));
            area(ui, r, window, |ui| n.show(ui, r, telling, out));
        }
    } else if phone {
        let (top, bottom) = bars(ui);
        // A section of the navigation has its pages behind its own place there, and what it is of; another, on a row.
        let own = |s: Section| phone_order().any(|m| m == s);
        let folds = own(section) && (!tabs.is_empty() || about.is_some() && section != Section::Timer);
        let (listed, tabs) = if folds { (tabs, vec![]) } else { (vec![], tabs) };
        let l = lay(window, true, bottom, block.start, !tools.is_empty() || !tabs.is_empty(), aside.len());
        pen.stands(stand.draw(ui.painter(), window, &block, window.bottom() - l.floor, turn.fresh()));
        pen.end(Part::Ground);
        block::set_start_room(ui, l.start);
        let page = Rect::from_min_max(window.min + vec2(20.0, top), pos2(window.right() - 20.0, l.floor));
        // Without a main button, what is round is at the end of the title's line.
        let high = if aside.is_empty() || l.aside.is_some() { 0.0 } else { rounds(aside.len()) };
        let room = page.width() - if high > 0.0 { high + 12.0 } else { 0.0 };
        // Beside them it keeps to its line, a little smaller if it must.
        let size = if high > 0.0 { (TITLE * room / crate::press::width(ui, &title, TITLE, 600).max(1.0)).clamp(18.0, TITLE) } else { TITLE };
        let said = words(ui, if lead.is_some() { "" } else { &title }, say.as_deref(), page.width(), size, told);
        let head = if lead.is_some() { 54.0 } else if said.is_empty() { 0.0 } else { said.iter().map(|g| g.size().y + 4.0).sum::<f32>() + 16.0 };
        // What the page shows, one or the other, is chosen right over the dock, as wide as it: they go and come with the page.
        let edge = l.floor - block.height.unwrap_or(0.0) - block::float();
        let chosen = (!panes.is_empty()).then(|| Rect::from_min_max(pos2(window.left() + block::float(), edge - PANES), pos2(window.right() - block::float(), edge)));
        show(ui, Rect::from_min_max(page.min + vec2(0.0, head), chosen.map_or(page.max, |r| pos2(page.right(), r.top()))), out);
        if let Some(at) = chosen {
            let named: Vec<(String, bool)> = panes.iter().map(|t| (t.0.clone(), t.2)).collect();
            let pressed = block::over(at.center().y, || area(ui, at, at.expand(8.0), |ui| {
                ui.multiply_opacity(a);
                crate::flow::choose(ui, at, "panes", &named)
            }));
            if let Some(i) = pressed.filter(|_| a > 0.5) { out.push(panes[i].1.clone()) }
        }
        pen.end(Part::Body);
        // The row stays with the section's pages, and goes with another section's.
        let stays = turn.reach() == Reach::Body;
        let controls = if stays { l.row.map_or(l.nav.top() - 6.0, |r| r.top() - 10.0) } else { l.nav.top() - 6.0 };
        if changing { strip(ui, window, controls, tone) }
        pen.end(Part::Strip);
        let mut at = page.min;
        let middle = at.y + said.first().map_or(40.0, |g| g.size().y) / 2.0;
        let round = |ui: &mut Ui, tools: Vec<Piece<'_, M>>, r: Rect, out: &mut Vec<M>| area(ui, r, r.expand(4.0), |ui| ui.horizontal_centered(|ui| {
            ui.spacing_mut().item_spacing.x = APART;
            for tool in tools { tool(ui, out) }
        }));
        let mut aside = Some(aside);
        if high > 0.0 { round(ui, aside.take().unwrap_or_default(), Rect::from_center_size(pos2(page.right() - high / 2.0, middle), vec2(high, block::LINE)), out); }
        for g in said {
            let h = g.size().y;
            ui.painter().galley(at, g, egui::Color32::WHITE);
            at.y += h + 4.0;
        }
        if let Some(lead) = lead { area(ui, Rect::from_min_size(page.min, vec2(page.width(), 40.0)), window, |ui| ui.horizontal_centered(|ui| lead(ui, out))); }
        pen.end(Part::Title);
        if let Some((r, tools)) = l.aside.filter(|_| a > 0.02).zip(aside) { on_controls(r.center().y, (changing && stays).then_some(tone), || round(ui, tools, r, out)); }
        // The row leaves with the navigation while a solve runs: nothing there takes a touch meant for the pad.
        if let Some(row) = l.row.filter(|_| a > 0.02) { pages_list = on_controls(row.center().y, (changing && stays).then_some(tone), || phone_row(ui, row, tabs, tools, a, menu, on_menu, &mut pen, out)).map(|t| (t, Vec2::ZERO, 0.0)) }
        pen.end(Part::Tabs);
        // The navigation gives its place to what the app has to say, and has it back.
        let nav = if note.is_some() { a * (1.0 - telling * 2.0).max(0.0) } else { a };
        // Gone while a solve runs, nothing of it is asked for: it is drawn sixty times a second.
        if a > 0.0 || note.is_some() { on_controls(l.nav.center().y, changing.then_some(tone), || {
            if let Some(n) = note.take() { n.show(ui, l.nav, telling, out) }
            let open = menu == Menu::Sections && motion.menu_open;
            let cells: Vec<(Option<Section>, char, bool)> = MAIN.iter().map(|m| (m.0, m.1)).chain([(REST[0].0, REST[0].1)]).map(|(s, g)| (Some(s), g, s == section && !open)).chain([(None, icon::ELLIPSIS, !own(section) || open)]).collect();
            // The section shown is wider where it opens its pages; which did is kept, for the one a finger leaves.
            let opens = |s: Option<Section>| egui::Id::unique(("nav-opens", s.map(|s| s as u8)));
            if !open { ui.data_mut(|d| { d.insert_temp(opens(Some(section)), folds); }) }
            let more = |i: usize| if ui.data(|d| d.get_temp::<bool>(opens(cells[i].0))).unwrap_or(false) { OPENS } else { 0.0 };
            let place = |more: &[f32]| -> Vec<Rect> {
                let step = (l.nav.width() - more.iter().sum::<f32>()) / more.len() as f32;
                let mut x = l.nav.left();
                more.iter().map(|m| {
                    let cell = Rect::from_min_size(pos2(x, l.nav.top()), vec2(step + m, l.nav.height()));
                    x = cell.right();
                    cell
                }).collect()
            };
            let only = |i: usize| -> Vec<f32> { (0..cells.len()).map(|j| if i == j { more(i) } else { 0.0 }).collect() };
            let round = |cell: Rect, more: f32| Rect::from_center_size(cell.center(), vec2(l.nav.height() + more, l.nav.height()));
            let to = cells.iter().position(|c| c.2).unwrap_or(cells.len() - 1);
            let whole = |i: usize| round(place(&only(i))[i], more(i));
            // Under a finger, the pebble goes as the page does.
            let was = swiped.map(|s| phone_order().position(|m| m == s).unwrap_or(cells.len() - 1));
            let lit = mark(ui, Some(was.map_or(whole(to), |i| whole(i).lerp_towards(&whole(to), e))), was.is_some(), nav);
            let wide: Vec<f32> = (0..cells.len()).map(|i| {
                let (id, make) = (egui::Id::unique(("nav-more", i)), |v| crate::spring::Spring::with(v, 380.0, 0.86));
                let aim = if let Some(was) = was { if i == was { more(i) * (1.0 - e) } else if i == to { more(i) * e } else { 0.0 } } else if i == to { more(i) } else { 0.0 };
                if was.is_some() { ui.data_mut(|d| { d.insert_temp(id, make(aim)); }) }
                kit::glide(ui.ctx(), id, aim, Some(aim), make).max(0.0)
            }).collect();
            let listing = menu == Menu::Pages && motion.menu_open;
            for (i, ((s, g, _), cell)) in cells.iter().zip(place(&wide)).enumerate() {
                if !phone_cell(ui, cell, *g, lit(round(cell, wide[i])), wide[i], listing, nav).clicked() { continue }
                out.push(match s {
                    // Without pages, what it is of is all there is to choose.
                    Some(s) if *s == section && folds && !open => match &about { Some(x) if listed.is_empty() => x.2.clone(), _ => on_menu(if listing { Menu::Closed } else { Menu::Pages }) },
                    Some(s) => go(*s),
                    None => on_menu(if open { Menu::Closed } else { Menu::Sections }),
                })
            }
        }) }
        if folds && menu == Menu::Pages { pages_list = Some((listed, Vec2::ZERO, 0.0)) }
        sheet = drawer;
    } else {
        // What a page opens over itself comes as a dialog: the page keeps all its room.
        let clear = clear(ui, window);
        let l = lay(clear, false, 0.0, block.start, false, 0);
        pen.stands(stand.draw(ui.painter(), window, &block, window.bottom() - l.floor, turn.fresh()));
        pen.end(Part::Ground);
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
                // Its name is cut before it goes over the tools.
                const AROUND: f32 = 15.0 + 8.0 + 2.0 * 16.0;
                let mut current = names.iter().find(|n| n.1).map(|n| n.0.clone()).unwrap_or_default();
                if crate::press::width(ui, &current, 14.0, 600) + AROUND > room.width() {
                    while current.chars().count() > 3 && crate::press::width(ui, &format!("{}…", current.trim_end()), 14.0, 600) + AROUND > room.width() { current.pop(); }
                    current = format!("{}…", current.trim_end());
                }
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
            let lit = mark(ui, all.iter().position(|x| x.0 == section).map(|i| own(cells[i])), false, a);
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
        popover(ui, true, motion.menu, on_menu(Menu::Closed), 0.0, 0.0, out, |ui, out| sections(ui, section, me, signed_in, sync, about, motion.menu, |s| pick(go(s)), out));
    } else if let Some((tabs, at, wide)) = pages_list {
        popover(ui, phone, motion.menu, on_menu(Menu::Closed), at.y, at.x, out, |ui, out| {
            if phone {
                let names: Vec<(String, bool)> = tabs.iter().map(|t| (t.0.clone(), t.2)).collect();
                let of = about.as_ref().map(|a| (a.0.as_str(), a.1.as_str()));
                match crate::faces::pages(ui, &names, faces.map_or_else(Vec::new, |f| f()), of, motion.menu) {
                    Some(i) if i < tabs.len() => out.push(pick(tabs[i].1.clone())),
                    Some(_) => out.extend(about.map(|a| pick(a.2))),
                    None => {}
                }
                return;
            }
            ui.set_width(wide);
            for (name, m, on) in tabs {
                let bits = vec![Bit::Text(name, 15.0, if on { 600 } else { 500 }, if on { ink() } else { ink2() }), Bit::Fill, Bit::Icon(icon::CHECK, 16.0, if on { ink() } else { Color::TRANSPARENT })];
                if press(Look::Tab { on }, bits).width(W::Fill).height(44.0).padding(16.0, 0.0).show(ui).clicked() { out.push(pick(m)) }
            }
        });
    }
    if let Some(d) = opened { drawer_dialog(ui, window, d, motion.drawer, out) }
    if let Some(o) = overlay { area(ui, window, window, |ui| o(ui, out)) }
    turn.drawn(ui);
    // The system's icons are read on what is under them: the page, its colour, or the sheet over them.
    crate::system::system_icons(block::over(window.top() + 12.0, is_dark), if SHEET.get() { is_dark() } else { block::over(window.bottom() - 12.0, is_dark) });
}

/// What is under the controls from `top` down, while its colour changes: `tone` of the page's.
fn strip(ui: &Ui, window: Rect, top: f32, tone: f32) {
    let (at, r) = block::body(window, top);
    ui.painter().rect_filled(at, crate::surface::radius(r), shade_of(tone));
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

/// A section in a phone's navigation: its icon and, `more` wider than round, what says that it opens its pages.
fn phone_cell(ui: &mut Ui, cell: Rect, g: char, lit: f32, more: f32, open: bool, a: f32) -> egui::Response {
    let (c, seen) = (mix(ink3(), marked().1, lit), (more / OPENS).clamp(0.0, 1.0));
    let drawn = Bit::Paint(vec2(24.0 + more, 24.0), Box::new(move |p, r| {
        kit::icon_at(p, r.left_center() + vec2(12.0, 0.0), g, 24.0, fade(c, a));
        if seen > 0.02 { kit::icon_at(p, r.right_center() - vec2(7.0, 0.0), if open { icon::CHEVRON_DOWN } else { icon::CHEVRON_UP }, 15.0, fade(c, a * seen * seen)) }
    }));
    press(Look::Nav { on: false }, vec![drawn]).padding(0.0, 0.0).opacity(a).enabled(a > 0.02).id(("nav", g)).show_at(ui, cell)
}

/// The pebble under the section shown: it glides from the one left to the one entered, as wide as it. Answers how much
/// of it is under a cell. `held`, it is there at once.
fn mark(ui: &Ui, cell: Option<Rect>, held: bool, a: f32) -> impl Fn(Rect) -> f32 + use<> {
    let make = |v| crate::spring::Spring::with(v, 380.0, 0.86);
    let sides = cell.map(|to| [("nav-left", to.left()), ("nav-right", to.right())].map(|(id, v)| {
        if held { ui.data_mut(|d| { d.insert_temp(egui::Id::unique(id), make(v)); }) }
        kit::glide(ui.ctx(), egui::Id::unique(id), v, Some(v), make)
    }));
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
    // A list of pages is a tool as the others: what it says changes with the page.
    let mut pages_list = None;
    if !tabs.is_empty() {
        let current = tabs.iter().find(|t| t.2).map(|t| t.0.clone()).unwrap_or_default();
        let bits = vec![Bit::Text(current, 14.0, 600, fade(ink(), a)), Bit::Fill, Bit::Icon(icon::CHEVRON_UP, 15.0, fade(ink3(), a))];
        if press(Look::Soft, bits).padding(16.0, 0.0).id("pages").show_at(ui, room).clicked() { out.push(on_menu(if menu == Menu::Pages { Menu::Closed } else { Menu::Pages })) }
        if menu == Menu::Pages { pages_list = Some(tabs) }
    }
    pen.end(Part::Tools);
    pages_list
}

/// What a phone's round button opens: who is here, with the level and the record, then the sections that are not in its
/// navigation, each a tile, which come one after the other as the dock grows, `m` of the way.
#[allow(clippy::too_many_arguments)]
fn sections<M>(ui: &mut Ui, section: Section, me: Me, signed_in: bool, sync: Option<(char, String)>, more: Option<(String, String, M)>, m: f32, go: impl Fn(Section) -> M, out: &mut Vec<M>) {
    const GAP: f32 = 8.0;
    let tile = |ui: &mut Ui, i: usize, r: Rect, look: Look, name: &str, add: &mut dyn FnMut(&egui::Painter, Rect, f32)| crate::faces::rising(ui, i, m, r, look, name, add);
    let write = |p: &egui::Painter, at: egui::Pos2, side: egui::Align2, s: &str, size: f32, weight: u16, c: Color| crate::press::label_at(p, at, side, s, size, weight, c);
    // One's own: the ring around it is the level on its way to the next.
    let (r, _) = ui.allocate_exact_size(vec2(ui.available_width(), 96.0), Sense::hover());
    let (on, quiet) = (on_acc(), fade(on_acc(), 0.72));
    let (level, ratio) = me.level;
    let initials: String = me.name.chars().next().into_iter().flat_map(char::to_uppercase).collect();
    if tile(ui, 0, r, Look::Primary, &me.name, &mut |p, r, k| {
        let (at, round) = (pos2(r.left() + 20.0 + 28.0, r.center().y), 28.0);
        p.circle_stroke(at, round - 2.0, egui::Stroke::new(4.0, fade(on_acc(), 0.18)));
        let far = ratio.clamp(0.0, 1.0) * k;
        let line: Vec<egui::Pos2> = (0..=48).map(|i| at + (round - 2.0) * Vec2::angled(-std::f32::consts::FRAC_PI_2 + std::f32::consts::TAU * far * i as f32 / 48.0)).collect();
        if far > 0.01 { p.add(egui::Shape::line(line, egui::Stroke::new(4.0, on))); }
        if signed_in { write(p, at, egui::Align2::CENTER_CENTER, &initials, 22.0, 600, on); } else { kit::icon_at(p, at, icon::USER, 22.0, on) }
        let x = at.x + round + 16.0;
        write(p, pos2(x, r.center().y - 11.0), egui::Align2::LEFT_CENTER, &me.name, 18.0, 600, on);
        // How the account stands, when there is something to say of it.
        let said = sync.as_ref().filter(|_| signed_in).map_or_else(|| tf("Level {0}", &[&level]), |s| s.1.clone());
        write(p, pos2(x, r.center().y + 12.0), egui::Align2::LEFT_CENTER, &said, 14.0, 500, quiet);
        if let Some((of, time)) = &me.record {
            let end = r.right() - 24.0;
            write(p, pos2(end, r.center().y - 15.0), egui::Align2::RIGHT_CENTER, of, 13.0, 500, quiet);
            write(p, pos2(end, r.center().y + 9.0), egui::Align2::RIGHT_CENTER, time, 28.0, 600, on);
        }
    }) { out.push(go(Section::Profile)) }
    ui.add_space(GAP - 2.0);
    // What is practised (the timer's puzzle) first, when the page has one to choose: two by two then, else all on a line.
    let rest: Vec<&(Section, char, &str, &str)> = REST[1..].iter().filter(|r| r.0 != Section::Profile).collect();
    let count = rest.len() + more.is_some() as usize;
    let across = if count == 4 { 2 } else { 3 };
    let (all, _) = ui.allocate_exact_size(vec2(ui.available_width(), count.div_ceil(across) as f32 * (84.0 + GAP) - GAP), Sense::hover());
    let w = (all.width() - GAP * (across - 1) as f32) / across as f32;
    let place = |i: usize| Rect::from_min_size(all.min + vec2((w + GAP) * (i % across) as f32, (84.0 + GAP) * (i / across) as f32), vec2(w, 84.0));
    let from = more.is_some() as usize;
    if let Some((name, value, m)) = more
        && tile(ui, 1, place(0), Look::Soft, &name, &mut |p, r, _| {
            write(p, pos2(r.left() + 18.0, r.top() + 30.0), egui::Align2::LEFT_CENTER, &value, if value.chars().count() > 9 { 16.0 } else { 26.0 }, 600, ink());
            write(p, r.left_bottom() + vec2(18.0, -14.0), egui::Align2::LEFT_BOTTOM, &name, 14.0, 600, ink2());
        })
    {
        out.push(m)
    }
    for (i, &&(s, g, name, _)) in rest.iter().enumerate() {
        let (i, cube) = (i + from, me.cube.as_ref().filter(|_| s == Section::Devices));
        if tile(ui, i + 1, place(i), if s == section { Look::Chip { on: true } } else { Look::Soft }, &t(name), &mut |p, r, _| {
            let c = if s == section { on_acc() } else { ink() };
            kit::icon_at(p, r.left_top() + vec2(30.0, 30.0), g, 24.0, c);
            // The cube that is there is a dot beside it.
            if cube.is_some() { p.circle_filled(r.right_top() + vec2(-26.0, 30.0), 5.0, ok()); }
            write(p, r.left_bottom() + vec2(18.0, -14.0), egui::Align2::LEFT_BOTTOM, cube.map_or(&t(name), |c| c), 14.0, 600, c);
        }) { out.push(go(s)) }
    }
    ui.add_space(GAP - 2.0);
    let (r, _) = ui.allocate_exact_size(vec2(ui.available_width(), 48.0), Sense::hover());
    let coffee = t("Buy me a coffee");
    if tile(ui, count + 1, r, Look::Soft, &coffee, &mut |p, r, _| {
        let at = write(p, r.center() + vec2(13.0, 0.0), egui::Align2::CENTER_CENTER, &coffee, 15.0, 600, ink());
        kit::icon_at(p, pos2(at.left() - 18.0, r.center().y), icon::COFFEE, 19.0, ink());
    }) { crate::system::open_url(COFFEE); }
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
/// A page's drawer on the desktop: a dialog over the page, its title and the way back at its top, what it shows under
/// them; it comes in from 0.8 of its size, transparent, and leaves the same way, as every dialog does.
fn drawer_dialog<M: Clone>(ui: &mut Ui, window: Rect, d: Drawer<'_, M>, open: f32, out: &mut Vec<M>) {
    let m = open.clamp(0.0, 1.0);
    if m <= 0.002 { return }
    if scrim(ui, window, 0.45 * m, egui::Id::unique("drawer")) { out.push(d.close.clone()) }
    let w = (if d.wide { DRAWER_WIDE } else { DRAWER }).min(window.width() - 64.0);
    // As tall as what it shows, up to most of the window.
    let (most, id) = (if low(window) { window.height() - 24.0 } else { (window.height() * 0.84).min(780.0) }, egui::Id::unique("drawer-size"));
    let h = grown(ui, id, vec2(0.0, most)).y.min(most);
    // As wide as the pane shown, which it follows; what it shows is laid out at once in the width it will have.
    let whole = Rect::from_center_size(window.center(), vec2(w, h));
    let rect = Rect::from_center_size(window.center(), vec2(crate::shelf::follow(ui, "drawer-width", w), h));
    let (used, spare) = kit::spared(|| float(ui, egui::Id::unique("drawer-layer"), rect, m, |ui| {
        // The pane's colour, under which its cards and lists were made to show.
        draw_surface(ui.painter(), &dialog_surface(), rect, 1.0);
        ui.interact(rect, egui::Id::unique("drawer-panel"), Sense::click());
        let inner = whole.shrink2(vec2(24.0, if low(window) { 14.0 } else { 22.0 }));
        let ctx = ui.ctx().clone();
        kit::modal(&ctx, || {
            area(ui, inner, rect, |ui| {
                ui.spacing_mut().item_spacing.y = 18.0;
                drawer_pane(ui, d, out);
                ui.min_rect().bottom()
            })
        })
    }));
    let edge = whole.bottom() - if low(window) { 14.0 } else { 22.0 };
    grow(ui, id, vec2(0.0, (h - spare.unwrap_or(edge - used)).ceil().clamp(220.0_f32.min(most), most)));
}

/// A page's drawer on a phone: the dock that becomes a sheet, as tall as what it shows and no more, up to most of the
/// window, past which that scrolls; where the page has no dock, it rises whole from the foot of the screen. Another pane of
/// it takes it to its own height.
fn bottom_sheet<M: Clone>(ui: &mut Ui, window: Rect, d: Drawer<'_, M>, open: f32, out: &mut Vec<M>) {
    let o = open.clamp(0.0, 1.0);
    if o <= 0.002 { return }
    if o > 0.5 { SHEET.set(true) }
    // It floats, as far from the screen's sides as from its foot.
    // Over the keyboard, while one writes in it.
    let (side, foot, id) = (block::float(), block::foot().max(crate::system::keyboard()), egui::Id::unique("sheet-pane"));
    let most = window.height() * 0.875 - foot;
    let h = grown(ui, id, vec2(0.0, most)).y.min(most);
    let whole = Rect::from_min_max(pos2(window.left() + side, window.bottom() - foot - h), pos2(window.right() - side, window.bottom() - foot));
    let veil = ui.interact(window, egui::Id::unique("sheet-scrim"), Sense::click()).clicked();
    let (by, shut) = pull(ui, id, whole);
    if veil || shut { out.push(d.close.clone()) }
    let m = o * (1.0 - by / h).clamp(0.0, 1.0);
    // Out of what was pressed on the page, out of its dock, or from under the screen.
    let from = d.from.and_then(|of| crate::lifted::from(ui, of, m));
    let (pane, room, seen) = if from.is_some() {
        crate::blur::behind(ui, window, id, m, 0.45);
        (whole, whole, 1.0)
    } else {
        match becomes(ui, window, id, m, whole, Some(bottom_surface().fill)) {
            Some(b) => (whole.translate(b.under), b.room, b.seen),
            None => {
                crate::blur::behind(ui, window, id, m, 0.45);
                let pane = whole.translate(vec2(0.0, by + (h + foot + bottom_surface().blur) * (1.0 - o)));
                draw_surface(ui.painter(), &bottom_surface(), pane, 1.0);
                (pane, pane, 1.0)
            }
        }
    };
    // What it shows ends right over the system's bar, no further from the screen's foot than from its sides where there is none.
    let inner = Rect::from_min_max(pane.min + vec2(block::pad(), 12.0), pane.max - vec2(block::pad(), block::pad()));
    let ctx = ui.ctx().clone();
    let holds = |ui: &mut Ui| kit::spared(|| kit::modal(&ctx, || {
        // As wide as the pane: a band in it reaches its sides.
        afloat(ui, inner, Rect::from_min_max(pos2(pane.left(), inner.top() - 2.0), pos2(pane.right(), inner.bottom() + 2.0)).intersect(room), |ui| {
            ui.multiply_opacity(seen);
            ui.spacing_mut().item_spacing.y = 16.0;
            grab(ui);
            drawer_pane(ui, d, out);
            ui.min_rect().bottom()
        })
    }));
    let (used, spare) = match &from { Some(l) => l.grow(ui, whole, &bottom_surface(), m, holds), None => holds(ui) };
    let asked = (h - spare.unwrap_or(inner.bottom() - used)).ceil();
    grow(ui, id, vec2(0.0, asked.clamp(160.0_f32.min(most), most)));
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

/// A phone's question, risen from the foot of the screen over whatever is there, as tall as what it holds.
#[track_caller]
fn risen<M>(ui: &mut Ui, m: f32, close: M, out: &mut Vec<M>, content: impl FnOnce(&mut Ui, &mut Vec<M>)) {
    let m = m.clamp(0.0, 1.0);
    let window = ui.max_rect();
    let id = spot("menu");
    let veil = ui.interact(window, id.with("scrim"), Sense::click()).clicked();
    if m > 0.5 { SHEET.set(true) }
    let (side, under, foot) = (block::float(), block::foot().max(crate::system::keyboard()), block::pad());
    // Measured first: it rises from under the screen, whole, and leaves the same way.
    let (measured, most) = (grown(ui, id, Vec2::INFINITY).y, window.height() * 0.875 - under);
    let h = measured.min(most);
    // Closed, it is under the screen with its shadow: neither is there one frame and gone the next.
    let y = window.bottom() - under + under * (1.0 - m) + bottom_surface().blur * (1.0 - m) - h * m;
    let (by, shut) = pull(ui, id.with("pane"), Rect::from_min_max(pos2(window.left() + side, y), pos2(window.right() - side, y + h)));
    if veil || shut { out.push(close) }
    crate::blur::behind(ui, window, id, m * (1.0 - by / h).clamp(0.0, 1.0), 0.45);
    let pane = Rect::from_min_max(pos2(window.left() + side, y + by), pos2(window.right() - side, y + by + h));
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
}

/// What a phone's dock becomes, `m` of the way there: the page's own is taken off it, what is behind goes out of focus
/// (the navigation with it, unless it `stays`), and one shape goes from the one to `whole`, in the page's colour or to the
/// one of a sheet. What lay on it goes first; how much is seen of what comes after, and the room the shape has now. Nothing
/// where there is no dock to become anything.
struct Becomes {
    seen: f32,
    room: Rect,
    /// How far under its place what comes still is: it pushes what was there up and out.
    under: Vec2,
    /// Where the page begins in what is painted, and the shape is.
    page: usize,
    dock: [usize; 2],
    /// The navigation, to be drawn again over what comes.
    nav: Vec<egui::epaint::ClippedShape>,
}

fn becomes(ui: &mut Ui, window: Rect, id: egui::Id, m: f32, whole: Rect, sheet: Option<Color>) -> Option<Becomes> {
    let ([on, nav], page) = crate::turn::undock(ui, window)?;
    // Chosen in a menu, a sheet takes its place: the page is out of focus already.
    let now = ui.ctx().cumulative_frame_nr();
    let menu = MENU.with_borrow_mut(|held| {
        if sheet.is_none() { return None }
        if held.as_ref().is_some_and(|h| h.at + 1 < now || m < h.m || m >= 1.0) { *held = None }
        held.as_mut().map(|h| {
            (h.at, h.m) = (now, m);
            (h.on.clone(), h.stands)
        })
    });
    match (&menu, sheet) {
        (Some(_), _) => crate::blur::behind(ui, window, id, 1.0, 0.3 + 0.15 * m),
        (None, Some(_)) => crate::blur::behind(ui, window, id, m, 0.45),
        _ => crate::blur::behind(ui, window, id, m, 0.3),
    }
    let (on, was) = menu.unwrap_or_else(|| (on, block::stands()));
    // Its foot goes over a keyboard as the sheet's does.
    let under = Rect::from_min_max(window.min, pos2(window.right(), whole.bottom() + block::foot()));
    let now = was.between(block::Stands { top: under.bottom() - whole.top(), hill: (0.0, 0.5), tone: 1.0 }, m);
    let from = shade_of(now.tone);
    let begins = painted(ui);
    now.draw_in(ui.painter(), under, sheet.map_or(from, |c| mix(from, c, (m * 1.6).min(1.0))));
    let dock = [begins, painted(ui)];
    let (room, hill) = now.room(under);
    // On the screen's own pixels: letters would shake as they go.
    let px = ui.ctx().pixels_per_point();
    let tall = |k: f32| vec2(0.0, (k * whole.height() * px).round() / px);
    let (gone, up) = ((1.0 - 1.3 * m).max(0.0), tall(-m));
    for room in [Some(room), hill].into_iter().flatten() {
        crate::turn::again(ui, &on, up, room, gone);
        if sheet.is_some() { crate::turn::again(ui, &nav, up, room, gone) }
    }
    Some(Becomes { seen: (m / 0.4).clamp(0.0, 1.0), room, under: tall(1.0 - m), page, dock, nav: if sheet.is_some() { vec![] } else { nav } })
}

/// A phone's menu: the dock itself, which grows from what the page has of it to hold what there is to choose, over the
/// navigation, the page behind out of focus. It closes the other way, into the dock of the page it leaves, whichever that
/// is. A press out of it, or a pull down, closes it.
#[track_caller]
fn grown_dock<M>(ui: &mut Ui, m: f32, close: M, out: &mut Vec<M>, content: impl FnOnce(&mut Ui, &mut Vec<M>)) {
    let (m, window, id) = (m.clamp(0.0, 1.0), ui.max_rect(), spot("menu"));
    let (side, foot, pad) = (block::float(), block::foot(), block::pad());
    // The navigation keeps its place under it.
    let floor = window.bottom() - foot - pad - 48.0 - 10.0;
    let most = floor - window.top() - bars(ui).0;
    let measured = grown(ui, id, Vec2::INFINITY).y;
    let h = measured.min(most);
    let pane = Rect::from_min_max(pos2(window.left() + side, floor - h), pos2(window.right() - side, floor));
    let veil = ui.interact(Rect::from_min_max(window.min, pos2(window.right(), floor)), id.with("scrim"), Sense::click()).clicked();
    let (by, shut) = pull(ui, id.with("pane"), pane);
    // The navigation under it goes on being pressed: it leaves with what it goes to.
    let left = ui.input(|i| i.pointer.primary_clicked() && i.pointer.interact_pos().is_some_and(|p| p.y > floor));
    if veil || shut || left { out.push(close) }
    let m = m * (1.0 - by / h).clamp(0.0, 1.0);
    let whole = Rect::from_min_max(pane.min, pos2(pane.right(), window.bottom() - foot));
    let Some(Becomes { seen, room, under, page, dock, nav }) = becomes(ui, window, id, m, whole, None) else { return };
    let inner = Rect::from_min_max(pane.min + vec2(pad, 12.0), pane.max - vec2(pad, 0.0));
    let clip = Rect::from_min_max(room.min, pos2(room.right(), floor + 4.0));
    let ctx = ui.ctx().clone();
    let used = on_block_if(true, || kit::modal(&ctx, || afloat(ui, inner.translate(under), clip, |ui| {
        ui.multiply_opacity(seen);
        ui.spacing_mut().item_spacing.y = 8.0;
        grab(ui);
        let rows = |ui: &mut Ui| {
            ui.spacing_mut().item_spacing.y = 2.0;
            content(ui, out);
            ui.min_rect().height()
        };
        // What fits is not in a scroll, which would keep the finger's drags: anywhere, they pull it.
        if measured <= most { ui.scope(rows).inner } else { kit::scroll(ui, "menu-content", rows) }
    })));
    grow(ui, id, vec2(0.0, used + 12.0 + 12.0 + 8.0));
    // The navigation is over it, as it was drawn.
    let over = painted(ui);
    crate::turn::again(ui, &nav, Vec2::ZERO, window, 1.0);
    let stands = block::Stands { top: window.bottom() - room.top(), hill: (0.0, 0.5), tone: 1.0 };
    let on = ui.ctx().graphics_mut(|g| g.entry(ui.layer_id()).all_entries().skip(dock[1]).take(over - dock[1]).cloned().collect());
    MENU.set(Some(Held { at: ui.ctx().cumulative_frame_nr(), on, stands, m: 0.0 }));
    crate::turn::grew(crate::turn::Grew { page, dock, nav: over, stands, floor });
}

/// A menu closed by a press outside it: floating at a place of the window (`top`, `right`), or a phone's
/// dock grown to hold it (`grown_dock`). As tall as what it holds, within the window: past that, it scrolls.
#[allow(clippy::too_many_arguments)]
#[track_caller]
pub fn popover<M>(ui: &mut Ui, phone: bool, m: f32, close: M, top: f32, right: f32, out: &mut Vec<M>, content: impl FnOnce(&mut Ui, &mut Vec<M>)) {
    let m = m.clamp(0.0, 1.0);
    let window = ui.max_rect();
    if phone { return grown_dock(ui, m, close, out, content) }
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
        return risen(ui, m, no.clone(), out, |ui, out| {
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
