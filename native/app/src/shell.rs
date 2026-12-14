//! The frame every page sits in. On the desktop: the rail on the left, the sheet in the middle, the drawer on the
//! right. On a phone: the page to read at the top, and under the thumb its puzzle, its pages and its tools in a row
//! over the capsule; menus and the drawer rise from the bottom.
use crate::surface::{Backdrop, surface};
use crate::icon::{self, icon};
use crate::page::{Drawer, View};
use crate::press::{Look, press};
use crate::theme::*;
use crate::ui::{self, tx};
use iced::widget::{Space, column, container, float, mouse_area, opaque, row, stack, tooltip};
use iced::{Alignment, Element, Length, Padding, Vector};
use qbix_core::t;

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

/// The four sections of a phone's capsule (the first of the desktop's seven).
pub const MAIN: [(Section, char, &str); 4] = [(Section::Timer, icon::TIMER, "Timer"), (Section::Training, icon::TARGET, "Training"), (Section::Algs, icon::GRID, "Algs"), (Section::Challenges, icon::TROPHY, "Challenges")];
/// The rest: behind the round button on a phone, in the capsule and its round buttons on the desktop.
pub const REST: [(Section, char, &str, &str); 5] = [
    (Section::Social, icon::CHAT, "Social", "Messages, friends, groups, coaching"),
    (Section::Profile, icon::USER, "Profile", "Records, statistics, awards, analysis"),
    (Section::Devices, icon::BLUETOOTH, "Devices", "Smart cubes"),
    (Section::Settings, icon::SETTINGS, "Settings", "Account, appearance, timer, data"),
    (Section::Help, icon::HELP, "Help", "Guides"),
];

/// The shell's motion, owned by the app.
pub struct Motion {
    pub drawer: f32,
    pub content: f32,
    pub enter: f32,
    pub toast: f32,
    /// A phone's menu of pages or sections, rising.
    pub menu: f32,
    /// Where the entering page comes from: a direction, each part -1, 0 or 1.
    pub slide: Vector,
}

pub struct Frame<'a, M> {
    pub section: Section,
    pub view: View<'a, M>,
    /// The body of the section just left, while it slides out, and which of the two places the new one takes.
    pub leaving: Option<Element<'a, M>>,
    pub flip: bool,
    pub motion: Motion,
    pub phone: bool,
    /// The window's height: a low one has the rail reach the header's line.
    pub height: f32,
    /// The toast's text and, if it has a button, its name and what it does.
    pub toast: Option<(String, Option<(String, M)>)>,
    pub go: fn(Section) -> M,
    pub sync: Option<(char, String)>,
    /// A phone's menu: which one is open, and what opens or closes it.
    pub menu: Menu,
    pub on_menu: fn(Menu) -> M,
    /// A choice made in a menu: it closes the menu, then does what was chosen.
    pub pick: fn(M) -> M,
    pub user: String,
    pub signed_in: bool,
}

pub fn frame<'a, M: Clone + 'a>(f: Frame<'a, M>) -> Element<'a, M> {
    let Frame { section, view, leaving, flip, motion, phone, height, toast, go, sync, menu, on_menu, pick, user, signed_in } = f;
    let a = view.chrome;
    let mut layers: Vec<Element<'a, M>> = vec![Backdrop.into()];
    let View { title, lead, tabs, tools, body, drawer, overlay, more: about, solo, .. } = view;

    // A page change is whole: the page left goes out one way as the new one comes in from the other (the next
    // section or page from one side, the previous from the other). Each keeps its place in the stack while it shows,
    // so that what it holds (how far it was scrolled) stays with it on its way out.
    let e = motion.enter.clamp(0.0, 1.0);
    let entering: Element<'a, M> = crate::surface::slide(body, motion.slide * (1.0 - e), true).into();
    let leaving: Element<'a, M> = crate::surface::slide(leaving.filter(|_| e < 1.0).unwrap_or_else(|| Space::new().into()), motion.slide * -e, false).into();
    let body: Element<'a, M> = if flip { stack![entering, leaving] } else { stack![leaving, entering] }.into();

    // The header: the section's name (or what the page puts in its place). On a phone it is only read.
    let bare = phone && lead.is_none() && title.is_empty();
    let lead: Element<'a, M> = lead.unwrap_or_else(|| tx(title, if phone { 24.0 } else { 26.0 }, 600, fade(ink(), a)).into());
    let mut head = row![lead].spacing(8).align_y(Alignment::Center).height(40);

    if solo {
        let (top, bottom, sides) = if !phone { (30.0, 24.0, 40.0) } else if cfg!(target_os = "android") { (40.0, 30.0, 20.0) } else { (12.0, 16.0, 20.0) };
        layers.push(container(body).padding(Padding { top, right: sides, bottom, left: sides }).width(Length::Fill).height(Length::Fill).into());
    } else if phone {
        // Everything to press sits under the thumb, in a row over the capsule: what the page is about (its first
        // tool), its pages, its other tools.
        let mut tools = tools.into_iter();
        let first = tools.next();
        let tools: Vec<Element<'a, M>> = tools.collect();
        let lift = if first.is_some() || !tabs.is_empty() { 54.0 } else { 0.0 };
        let mut thumb = row![].spacing(8).align_y(Alignment::Center).height(44);
        if let Some(first) = first { thumb = thumb.push(first) }
        // Two pages share the row; more of them stand behind the name of the one shown, in a menu that rises.
        let mut pages: Option<Element<'a, M>> = None;
        thumb = if tabs.is_empty() {
            thumb.push(Space::new().width(Length::Fill))
        } else if tabs.len() <= 2 {
            thumb.push(ui::segments_of(tabs, true))
        } else {
            let current = tabs.iter().find(|t| t.2).map(|t| t.0.clone()).unwrap_or_default();
            if menu == Menu::Pages {
                pages = Some(column(tabs.into_iter().map(|(name, m, on)| press(Look::Tab { on }, row![tx(name, 16.0, if on { 600 } else { 500 }, if on { ink() } else { ink2() }), Space::new().width(Length::Fill), icon(icon::CHECK, 16.0, if on { ink() } else { iced::Color::TRANSPARENT })].align_y(Alignment::Center)).width(Length::Fill).height(52).radius(10.0).padding([0, 16]).on_press(pick(m)).into())).spacing(2).into());
            }
            thumb.push(press(Look::Soft, row![tx(current, 14.0, 600, fade(ink(), a)), Space::new().width(Length::Fill), icon(icon::CHEVRON_UP, 15.0, fade(ink3(), a))].align_y(Alignment::Center)).width(Length::Fill).height(44).radius(10.0).padding([0, 16]).on_press(on_menu(if menu == Menu::Pages { Menu::Closed } else { Menu::Pages })))
        };
        for tool in tools { thumb = thumb.push(tool) }
        let (top, bottom) = if cfg!(target_os = "android") { (40.0, 30.0) } else { (12.0, 16.0) };
        let page = if bare { column![body] } else { column![head, body].spacing(14) }.height(Length::Fill);
        layers.push(container(page).padding(Padding { top, right: 20.0, bottom: bottom + 56.0 + 12.0 + lift, left: 20.0 }).width(Length::Fill).height(Length::Fill).into());
        // The navigation floats over the page: a capsule of four icons and a round button for the rest. No labels.
        let cell = |on: bool, g: char, wide: bool, m: M| -> Element<'a, M> {
            container(press(Look::Nav { on }, icon(g, 22.0, fade(if on { ink() } else { ink3() }, a))).width(if wide { 56 } else { 44 }).height(if wide { 42 } else { 44 }).radius(22.0).padding(0).opacity(a).on_press_maybe((a > 0.5).then_some(m))).width(Length::Fill).center_x(Length::Fill).center_y(56).into()
        };
        let capsule = surface(nav_surface(), row(MAIN.iter().map(|&(s, g, _)| cell(section == s, g, true, go(s))))).width(Length::Fill).height(56).opacity(a);
        // The round button opens the choice of the other sections, and stays lit while one of them shows.
        let more = surface(nav_surface(), cell(menu == Menu::Sections || REST.iter().any(|r| r.0 == section), icon::ELLIPSIS, false, on_menu(if menu == Menu::Sections { Menu::Closed } else { Menu::Sections }))).width(56).height(56).opacity(a);
        // The row leaves with the capsule while a solve runs: nothing there takes a touch meant for the pad.
        let mut dock = column![].spacing(10);
        if lift > 0.0 && a > 0.5 { dock = dock.push(container(thumb).padding([0, 4])) }
        layers.push(container(dock.push(row![capsule, more].spacing(10))).padding(Padding { right: 16.0, bottom, left: 16.0, ..Padding::ZERO }).width(Length::Fill).height(Length::Fill).align_y(Alignment::End).into());
        if let Some(d) = drawer { layers.push(bottom_sheet(d, motion.drawer, motion.content)) }
        if menu == Menu::Sections { pages = Some(sections(section, user, signed_in, sync, about.map(|(n, v, m)| (n, v, pick(m))), move |s| pick(go(s)))) }
        if let Some(list) = pages { layers.push(popover(true, list, motion.menu, on_menu(Menu::Closed), 0.0, 0.0)) }
    } else {
        // The section's pages: a segmented control on the title's line.
        if !tabs.is_empty() { head = head.push(Space::new().width(14)).push(ui::segments(tabs)) }
        head = head.push(Space::new().width(Length::Fill)).push(row(tools).spacing(8).align_y(Alignment::Center));
        let side: Element<'a, M> = match drawer {
            Some(d) => side_drawer(d, motion.drawer, motion.content),
            None => Space::new().width(0).into(),
        };
        let main = column![container(head).padding(Padding { top: 30.0, right: 40.0, bottom: 0.0, left: if height >= 700.0 { 28.0 } else { 148.0 } }), container(body).padding(Padding { top: 14.0, right: 40.0, bottom: 24.0, left: 148.0 }).width(Length::Fill).height(Length::Fill)].width(Length::Fill).height(Length::Fill);
        // The header starts at the window's left edge, over the rail (which sits lower, centred) unless the window is
        // too low for both; the body keeps clear of the rail.
        layers.push(container(row![main, side]).width(Length::Fill).height(Length::Fill).into());
        // The navigation: a vertical capsule of seven icons, then two round buttons. Their names come as tooltips.
        let cell = |s: Section, g: char, name: String| -> Element<'a, M> {
            let on = section == s;
            let button = press(Look::Nav { on }, icon(g, 20.0, fade(if on { ink() } else { ink3() }, a))).width(44).height(44).radius(22.0).padding(0).opacity(a).on_press_maybe((a > 0.5).then(|| go(s)));
            container(ui::hint(button, name, tooltip::Position::Right)).width(60).center_x(60).center_y(54).into()
        };
        let profile_tip = sync.map_or_else(|| t("Profile"), |s| format!("{} · {}", t("Profile"), s.1));
        let seven = MAIN.iter().map(|&(s, g, name)| cell(s, g, t(name))).chain(REST[..3].iter().map(|&(s, g, name, _)| cell(s, g, if s == Section::Profile { profile_tip.clone() } else { t(name) })));
        // The same room above the first icon and under the last as at their sides.
        let capsule = surface(nav_surface(), column(seven)).padding([3, 0]).width(60).opacity(a);
        let mut nav = column![capsule].spacing(10);
        for &(s, g, name, _) in &REST[3..] { nav = nav.push(surface(nav_surface(), container(cell(s, g, t(name))).center_y(60)).width(60).height(60).opacity(a)) }
        layers.push(container(nav).height(Length::Fill).center_y(Length::Fill).padding(Padding { left: 24.0, ..Padding::ZERO }).into());
    }
    if let Some((text, action)) = toast && motion.toast > 0.002 { layers.push(toast_layer(text, action, motion.toast, phone)) }
    if let Some(o) = overlay { layers.push(o) }
    stack(layers).into()
}

/// What a phone's round button opens: who is here, then the sections that are not in the capsule, the one shown
/// marked.
fn sections<'a, M: Clone + 'a>(section: Section, user: String, signed_in: bool, sync: Option<(char, String)>, more: Option<(String, String, M)>, go: impl Fn(Section) -> M) -> Element<'a, M> {
    let face: Element<'a, M> = if signed_in { ui::avatar(&user, 44.0) } else { container(icon(icon::USER, 20.0, ink3())).width(44).height(44).center(44).style(|_| container::Style { background: Some(track().into()), border: iced::border::rounded(22), ..Default::default() }).into() };
    let status = sync.map_or_else(|| if signed_in { t("Synchronized") } else { t("Sign in to keep your times everywhere") }, |s| s.1);
    let who = row![face, column![tx(if signed_in { user } else { t("Not signed in") }, 17.0, 600, ink()), ui::small(status)].spacing(2).width(Length::Fill)].spacing(12).align_y(Alignment::Center).padding([4, 16]);
    let mut col = column![who].spacing(2);
    // What the page shown is about (the timer's puzzle), chosen from here.
    if let Some((name, value, m)) = more {
        let words = column![tx(name, 16.0, 500, ink()), tx(value, 13.0, 400, ink3())].spacing(1).width(Length::Fill);
        col = col.push(press(Look::Tab { on: false }, row![icon(icon::LAYERS, 20.0, ink3()), words, icon(icon::CHEVRON_RIGHT, 16.0, ink3())].spacing(14).align_y(Alignment::Center)).width(Length::Fill).height(60).radius(10.0).padding([0, 16]).on_press(m));
    }
    for &(s, g, name, sub) in &REST {
        let on = s == section;
        let words = column![tx(t(name), 16.0, if on { 600 } else { 500 }, ink()), tx(t(sub), 13.0, 400, ink3())].spacing(1).width(Length::Fill);
        col = col.push(press(Look::Tab { on }, row![icon(g, 20.0, if on { ink() } else { ink3() }), words, icon(icon::CHECK, 16.0, if on { ink() } else { iced::Color::TRANSPARENT })].spacing(14).align_y(Alignment::Center)).width(Length::Fill).height(60).radius(10.0).padding([0, 16]).on_press(go(s)));
    }
    col.into()
}

fn drawer_head<'a, M: Clone + 'a>(title: String, sub: Option<String>, back: Option<M>, close: M, f: f32) -> Element<'a, M> {
    let mut r = row![].spacing(10).align_y(Alignment::Center);
    if let Some(b) = back { r = r.push(press(Look::Soft, icon(icon::BACK, 17.0, fade(ink2(), f))).width(40).padding(0).on_press(b)) }
    r = r.push(column![ui::h2(title).color(fade(ink(), f)), tx(sub.unwrap_or_default(), 13.0, 500, fade(ink3(), f))].spacing(4).width(Length::Fill));
    r.push(press(Look::Soft, icon(icon::CLOSE, 17.0, fade(ink2(), f))).width(40).padding(0).on_press(close)).into()
}

const DRAWER: f32 = 360.0;
/// How far a phone's sheet hangs under the screen: its bottom corners are never seen.
const FOOT: f32 = 24.0;

fn side_drawer<'a, M: Clone + 'a>(d: Drawer<'a, M>, open: f32, content: f32) -> Element<'a, M> {
    let w = open.max(0.0);
    if w <= 0.002 { return Space::new().width(0).into() }
    let c = (content * w).clamp(0.0, 1.0);
    let f = c * c;
    let inner = column![drawer_head(d.title, d.sub, d.back, d.close, f), stack![d.body, container(Space::new()).width(Length::Fill).height(Length::Fill).style(move |_| container::Style { background: Some(fade(sunken(), (1.0 - f) * 0.9).into()), ..Default::default() })]].spacing(18).height(Length::Fill);
    let body = float(container(inner).width(DRAWER - 64.0).height(Length::Fill)).translate(move |_, _| Vector::new(48.0 * (1.0 - c), 0.0));
    // A pane floating at the window's right, as the navigation does at its left: no hairline cuts the window.
    let pane = container(body).padding(Padding { top: 22.0, right: 24.0, bottom: 22.0, left: 24.0 }).width(DRAWER - 16.0).height(Length::Fill).clip(true).style(|_| container::Style { background: Some(sunken().into()), border: iced::border::rounded(20), ..Default::default() });
    container(container(pane).padding(Padding { top: 16.0, right: 16.0, bottom: 16.0, left: 0.0 }).width(DRAWER).height(Length::Fill)).width(DRAWER * w).height(Length::Fill).clip(true).into()
}

fn bottom_sheet<'a, M: Clone + 'a>(d: Drawer<'a, M>, open: f32, content: f32) -> Element<'a, M> {
    let o = open.clamp(0.0, 1.2);
    if o <= 0.002 { return Space::new().into() }
    let c = (content * o).clamp(0.0, 1.0);
    let close = d.close.clone();
    let scrim = mouse_area(container(Space::new()).width(Length::Fill).height(Length::Fill).style(move |_| container::Style { background: Some(fade(iced::Color::BLACK, 0.45 * o.min(1.0)).into()), ..Default::default() })).on_press(close);
    let grab = container(Space::new()).width(40).height(4).style(|_| container::Style { background: Some(line2().into()), border: iced::border::rounded(9), ..Default::default() });
    let inner = column![container(grab).width(Length::Fill).center_x(Length::Fill), drawer_head(d.title, d.sub, d.back, d.close, c), d.body].spacing(16).height(Length::Fill);
    let pane = opaque(surface(bottom_surface(), inner).padding(Padding { top: 12.0, right: 20.0, bottom: 28.0 + FOOT, left: 20.0 }).width(Length::Fill).height(Length::Fill));
    // Across the whole screen and against its bottom: only its top corners show, its foot hangs under the screen.
    let placed = column![Space::new().height(Length::FillPortion(1)), container(pane).height(Length::FillPortion(7))];
    let moved = float(placed).translate(move |_, viewport| Vector::new(0.0, FOOT + viewport.height * 0.9 * (1.0 - o)));
    stack![scrim, moved].into()
}

fn toast_layer<'a, M: Clone + 'a>(text: String, action: Option<(String, M)>, t: f32, phone: bool) -> Element<'a, M> {
    let t = t.clamp(0.0, 1.0);
    // The toast is the ground inverted: the ink as its fill, the ground as its text.
    let mut content = row![tx(text, 14.0, 500, fade(sheet(), t))].spacing(18).align_y(Alignment::Center);
    if let Some((name, m)) = action { content = content.push(press(Look::Ghost, tx(name, 14.0, 700, fade(sheet(), t))).height(30).padding([0, 8]).on_press(m)) }
    let body = surface(crate::surface::Material { fill: ink(), radius: 10.0, shadow: 0.3, blur: 24.0 }, content).padding([8, 14]).opacity(t);
    let body = float(opaque(body)).translate(move |_, _| Vector::new(0.0, 12.0 * (1.0 - t)));
    container(body).width(Length::Fill).height(Length::Fill).align_x(if phone { Alignment::Center } else { Alignment::End }).align_y(Alignment::End).padding(Padding { bottom: if phone { 110.0 } else { 32.0 }, right: if phone { 0.0 } else { 32.0 }, ..Padding::ZERO }).into()
}

/// A menu closed by a press outside it: floating at a place of the window, or rising from the bottom of a phone,
/// where the thumb is.
pub fn popover<'a, M: Clone + 'a>(phone: bool, content: impl Into<Element<'a, M>>, m: f32, close: M, top: f32, right: f32) -> Element<'a, M> {
    let m = m.clamp(0.0, 1.0);
    if phone {
        let scrim = mouse_area(container(Space::new()).width(Length::Fill).height(Length::Fill).style(move |_| container::Style { background: Some(fade(iced::Color::BLACK, 0.45 * m).into()), ..Default::default() })).on_press(close);
        let grab = container(Space::new()).width(40).height(4).style(|_| container::Style { background: Some(line2().into()), border: iced::border::rounded(9), ..Default::default() });
        let foot = if cfg!(target_os = "android") { 30.0 } else { 16.0 } + FOOT;
        let panel = surface(bottom_surface(), column![container(grab).width(Length::Fill).center_x(Length::Fill), content.into()].spacing(8)).padding(Padding { top: 12.0, right: 12.0, bottom: foot, left: 12.0 }).width(Length::Fill);
        // It rises from under the screen, whole, and leaves the same way.
        let panel = float(opaque(panel)).translate(move |_, viewport| Vector::new(0.0, FOOT + viewport.height * 0.6 * (1.0 - m)));
        return stack![scrim, container(panel).width(Length::Fill).height(Length::Fill).align_y(Alignment::End)].into();
    }
    let panel = surface(float_surface(), content).padding(6).opacity(m);
    let panel = float(opaque(panel)).scale(0.94 + 0.06 * m).translate(move |_, _| Vector::new(0.0, -10.0 * (1.0 - m)));
    let placed = container(panel).width(Length::Fill).height(Length::Fill).align_x(Alignment::End).padding(Padding { top, right, ..Padding::ZERO });
    stack![mouse_area(Space::new().width(Length::Fill).height(Length::Fill)).on_press(close), placed].into()
}

/// A dialog in the middle of the window, over a veil.
pub fn dialog<'a, M: Clone + 'a>(content: impl Into<Element<'a, M>>, m: f32, close: M, width: f32) -> Element<'a, M> {
    let m = m.clamp(0.0, 1.0);
    let scrim = mouse_area(container(Space::new()).width(Length::Fill).height(Length::Fill).style(move |_| container::Style { background: Some(fade(iced::Color::BLACK, 0.45 * m).into()), ..Default::default() })).on_press(close);
    let panel = surface(dialog_surface(), container(content).max_width(width)).padding(26).opacity(m);
    let panel = float(opaque(panel)).scale(0.95 + 0.05 * m).translate(move |_, _| Vector::new(0.0, 14.0 * (1.0 - m)));
    stack![scrim, container(panel).width(Length::Fill).height(Length::Fill).center(Length::Fill).padding(16)].into()
}

/// The sync's state for the rail: an icon and what it means.
pub fn sync_badge(state: &crate::ctx::SyncState, pending: usize) -> Option<(char, String)> {
    use crate::ctx::SyncState::*;
    Some(match state {
        Local => return None,
        Syncing => (icon::REFRESH, t("Synchronizing…")),
        Synced if pending == 0 => (icon::CLOUD, t("Synchronized")),
        Synced | Offline => (icon::CLOUD_OFF, qbix_core::tf("Offline · {0} changes waiting", &[&pending])),
        SignIn => (icon::ALERT, t("Sign in again to synchronize")),
        Error(e) => (icon::ALERT, e.clone()),
    })
}
