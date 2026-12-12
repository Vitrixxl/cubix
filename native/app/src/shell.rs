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
    /// A phone's list of the sections that are not in its capsule.
    More,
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
}

pub struct Frame<'a, M> {
    pub section: Section,
    pub view: View<'a, M>,
    pub motion: Motion,
    pub phone: bool,
    pub toast: Option<(String, Option<M>)>,
    pub go: fn(Section) -> M,
    pub sync: Option<(char, String)>,
}

pub fn frame<'a, M: Clone + 'a>(f: Frame<'a, M>) -> Element<'a, M> {
    let Frame { section, view, motion, phone, toast, go, sync } = f;
    let a = view.chrome;
    let mut layers: Vec<Element<'a, M>> = vec![Backdrop.into()];
    let View { title, lead, tabs, tools, body, drawer, overlay, .. } = view;

    // The body arrives from below and out of the ground.
    let e = motion.enter.clamp(0.0, 1.0);
    let body: Element<'a, M> = stack![
        float(container(body).width(Length::Fill).height(Length::Fill)).translate(move |_, _| Vector::new(0.0, 6.0 * (1.0 - e))),
        container(Space::new()).width(Length::Fill).height(Length::Fill).style(move |_| container::Style { background: Some(fade(sheet(), (1.0 - e) * 0.92).into()), ..Default::default() }),
    ]
    .into();

    // The header: the section's name (or what the page puts in its place). On a phone it is only read.
    let bare = phone && lead.is_none() && title.is_empty();
    let lead: Element<'a, M> = lead.unwrap_or_else(|| tx(title, if phone { 24.0 } else { 26.0 }, 600, fade(ink(), a)).into());
    let mut head = row![lead].spacing(8).align_y(Alignment::Center).height(40);

    if phone {
        // Everything to press sits under the thumb, in a row over the capsule: what the page is about (its first
        // tool), its pages, its other tools.
        let mut tools = tools.into_iter();
        let first = tools.next();
        let tools: Vec<Element<'a, M>> = tools.collect();
        // Pages whose names fit share the row's width; more of them scroll sideways.
        let room = 352.0 - if first.is_some() { 96.0 } else { 0.0 } - 48.0 * tools.len() as f32;
        let fits = tabs.iter().map(|t| t.0.chars().count() as f32 * 7.6 + 22.0).sum::<f32>() <= room;
        let lift = if first.is_some() || !tabs.is_empty() { 50.0 } else { 0.0 };
        let mut thumb = row![].spacing(8).align_y(Alignment::Center).height(40);
        if let Some(first) = first { thumb = thumb.push(first) }
        thumb = if tabs.is_empty() {
            thumb.push(Space::new().width(Length::Fill))
        } else if fits {
            thumb.push(ui::segments_of(tabs, true))
        } else {
            // ponytail: more pages than fit scroll sideways, the chosen one is not brought into view by itself.
            thumb.push(container(iced::widget::scrollable(ui::segments(tabs)).direction(iced::widget::scrollable::Direction::Horizontal(iced::widget::scrollable::Scrollbar::hidden()))).width(Length::Fill))
        };
        for tool in tools { thumb = thumb.push(tool) }
        let (top, bottom) = if cfg!(target_os = "android") { (40.0, 30.0) } else { (12.0, 16.0) };
        let page = if bare { column![body] } else { column![head, body].spacing(14) }.height(Length::Fill);
        layers.push(container(page).padding(Padding { top, right: 20.0, bottom: bottom + 56.0 + 12.0 + lift, left: 20.0 }).width(Length::Fill).height(Length::Fill).into());
        // The navigation floats over the page: a capsule of four icons and a round button for the rest. No labels.
        let cell = |s: Section, g: char| -> Element<'a, M> {
            let on = section == s || (s == Section::More && REST.iter().any(|r| r.0 == section));
            container(press(Look::Nav { on }, icon(g, 22.0, fade(if on { ink() } else { ink3() }, a))).width(if s == Section::More { 44 } else { 56 }).height(if s == Section::More { 44 } else { 42 }).radius(22.0).padding(0).opacity(a).on_press_maybe((a > 0.5).then(|| go(s)))).width(Length::Fill).center_x(Length::Fill).center_y(56).into()
        };
        let capsule = surface(nav_surface(), row(MAIN.iter().map(|&(s, g, _)| cell(s, g)))).width(Length::Fill).height(56).opacity(a);
        let more = surface(nav_surface(), cell(Section::More, icon::ELLIPSIS)).width(56).height(56).opacity(a);
        // The row leaves with the capsule while a solve runs: nothing there takes a touch meant for the pad.
        let mut dock = column![].spacing(10);
        if lift > 0.0 && a > 0.5 { dock = dock.push(container(thumb).padding([0, 4])) }
        layers.push(container(dock.push(row![capsule, more].spacing(10))).padding(Padding { right: 16.0, bottom, left: 16.0, ..Padding::ZERO }).width(Length::Fill).height(Length::Fill).align_y(Alignment::End).into());
        if let Some(d) = drawer { layers.push(bottom_sheet(d, motion.drawer, motion.content)) }
    } else {
        // The section's pages: a segmented control on the title's line.
        if !tabs.is_empty() { head = head.push(Space::new().width(14)).push(ui::segments(tabs)) }
        head = head.push(Space::new().width(Length::Fill)).push(row(tools).spacing(8).align_y(Alignment::Center));
        let side: Element<'a, M> = match drawer {
            Some(d) => side_drawer(d, motion.drawer, motion.content),
            None => Space::new().width(0).into(),
        };
        let main = column![container(head).padding(Padding { top: 30.0, right: 40.0, bottom: 0.0, left: 40.0 }), container(body).padding(Padding { top: 14.0, right: 40.0, bottom: 24.0, left: 40.0 }).width(Length::Fill).height(Length::Fill)].width(Length::Fill).height(Length::Fill);
        layers.push(container(row![main, side]).padding(Padding { left: 108.0, ..Padding::ZERO }).width(Length::Fill).height(Length::Fill).into());
        // The navigation: a vertical capsule of seven icons, then two round buttons. Their names come as tooltips.
        let cell = |s: Section, g: char, name: String| -> Element<'a, M> {
            let on = section == s;
            let button = press(Look::Nav { on }, icon(g, 20.0, fade(if on { ink() } else { ink3() }, a))).width(44).height(44).radius(22.0).padding(0).opacity(a).on_press_maybe((a > 0.5).then(|| go(s)));
            container(ui::hint(button, name, tooltip::Position::Right)).width(60).center_x(60).center_y(54).into()
        };
        let profile_tip = sync.map_or_else(|| t("Profile"), |s| format!("{} · {}", t("Profile"), s.1));
        let seven = MAIN.iter().map(|&(s, g, name)| cell(s, g, t(name))).chain(REST[..3].iter().map(|&(s, g, name, _)| cell(s, g, if s == Section::Profile { profile_tip.clone() } else { t(name) })));
        let capsule = surface(nav_surface(), column(seven)).width(60).opacity(a);
        let mut nav = column![capsule].spacing(10);
        for &(s, g, name, _) in &REST[3..] { nav = nav.push(surface(nav_surface(), container(cell(s, g, t(name))).center_y(60)).width(60).height(60).opacity(a)) }
        layers.push(container(nav).height(Length::Fill).center_y(Length::Fill).padding(Padding { left: 24.0, ..Padding::ZERO }).into());
    }
    if let Some((text, action)) = toast && motion.toast > 0.002 { layers.push(toast_layer(text, action, motion.toast, phone)) }
    if let Some(o) = overlay { layers.push(o) }
    stack(layers).into()
}

/// A phone's page behind the round button: who is here, then the sections that are not in the capsule.
pub fn more<'a, M: Clone + 'a>(user: String, signed_in: bool, sync: Option<(char, String)>, go: fn(Section) -> M) -> Element<'a, M> {
    let face: Element<'a, M> = if signed_in { ui::avatar(&user, 56.0) } else { container(icon(icon::USER, 24.0, ink3())).width(56).height(56).center(56).style(|_| container::Style { background: Some(track().into()), border: iced::border::rounded(28), ..Default::default() }).into() };
    let status = sync.map_or_else(|| if signed_in { t("Synchronized") } else { t("Sign in to keep your times everywhere") }, |s| s.1);
    let who = press(Look::Ghost, row![face, column![tx(if signed_in { user } else { t("Not signed in") }, 18.0, 600, ink()), ui::small(status)].spacing(2).width(Length::Fill), icon(icon::CHEVRON_RIGHT, 15.0, ink3())].spacing(14).align_y(Alignment::Center)).width(Length::Fill).height(76).padding(0).on_press(go(Section::Profile));
    let mut col = column![who, ui::rule()];
    for &(s, g, name, sub) in &REST {
        col = col.push(ui::item(Some(g), t(name), Some(t(sub)), Some(go(s))));
    }
    // At the foot of the page, where the thumb is.
    container(ui::scroll(col).height(Length::Shrink)).height(Length::Fill).align_y(Alignment::End).into()
}

fn drawer_head<'a, M: Clone + 'a>(title: String, sub: Option<String>, back: Option<M>, close: M, f: f32) -> Element<'a, M> {
    let mut r = row![].spacing(10).align_y(Alignment::Center);
    if let Some(b) = back { r = r.push(press(Look::Soft, icon(icon::BACK, 17.0, fade(ink2(), f))).width(40).padding(0).on_press(b)) }
    r = r.push(column![ui::h2(title).color(fade(ink(), f)), tx(sub.unwrap_or_default(), 13.0, 500, fade(ink3(), f))].spacing(4).width(Length::Fill));
    r.push(press(Look::Soft, icon(icon::CLOSE, 17.0, fade(ink2(), f))).width(40).padding(0).on_press(close)).into()
}

const DRAWER: f32 = 360.0;

fn side_drawer<'a, M: Clone + 'a>(d: Drawer<'a, M>, open: f32, content: f32) -> Element<'a, M> {
    let w = open.max(0.0);
    if w <= 0.002 { return Space::new().width(0).into() }
    let c = (content * w).clamp(0.0, 1.0);
    let f = c * c;
    let inner = column![drawer_head(d.title, d.sub, d.back, d.close, f), stack![d.body, container(Space::new()).width(Length::Fill).height(Length::Fill).style(move |_| container::Style { background: Some(fade(sheet(), (1.0 - f) * 0.9).into()), ..Default::default() })]].spacing(18).height(Length::Fill);
    let body = float(container(inner).width(DRAWER - 57.0).height(Length::Fill)).translate(move |_, _| Vector::new(20.0 * (1.0 - c), 0.0));
    let rule = container(Space::new()).width(1).height(Length::Fill).style(move |_| container::Style { background: Some(fade(line(), w.min(1.0)).into()), ..Default::default() });
    container(row![rule, container(body).padding(Padding { top: 30.0, right: 28.0, bottom: 24.0, left: 28.0 })].width(DRAWER * w).height(Length::Fill)).clip(true).into()
}

fn bottom_sheet<'a, M: Clone + 'a>(d: Drawer<'a, M>, open: f32, content: f32) -> Element<'a, M> {
    let o = open.clamp(0.0, 1.2);
    if o <= 0.002 { return Space::new().into() }
    let c = (content * o).clamp(0.0, 1.0);
    let close = d.close.clone();
    let scrim = mouse_area(container(Space::new()).width(Length::Fill).height(Length::Fill).style(move |_| container::Style { background: Some(fade(ink(), 0.22 * o.min(1.0)).into()), ..Default::default() })).on_press(close);
    let grab = container(Space::new()).width(40).height(4).style(|_| container::Style { background: Some(line2().into()), border: iced::border::rounded(9), ..Default::default() });
    let inner = column![container(grab).width(Length::Fill).center_x(Length::Fill), drawer_head(d.title, d.sub, d.back, d.close, c), d.body].spacing(16).height(Length::Fill);
    let pane = opaque(surface(bottom_surface(), inner).padding(Padding { top: 12.0, right: 20.0, bottom: 28.0, left: 20.0 }).width(Length::Fill).height(Length::Fill));
    // Inset from the screen's edges, its corners following the screen's, as Apple's sheets at partial height.
    let placed = column![Space::new().height(Length::FillPortion(2)), container(pane).padding(Padding { top: 0.0, right: 6.0, bottom: 6.0, left: 6.0 }).height(Length::FillPortion(6))];
    let moved = float(placed).translate(move |_, viewport| Vector::new(0.0, viewport.height * 0.8 * (1.0 - o)));
    stack![scrim, moved].into()
}

fn toast_layer<'a, M: Clone + 'a>(text: String, action: Option<M>, t: f32, phone: bool) -> Element<'a, M> {
    let t = t.clamp(0.0, 1.0);
    // The toast is the ground inverted: the ink as its fill, the ground as its text.
    let mut content = row![tx(text, 14.0, 500, fade(sheet(), t))].spacing(18).align_y(Alignment::Center);
    if let Some(m) = action { content = content.push(press(Look::Ghost, tx(qbix_core::t("Undo"), 14.0, 700, fade(sheet(), t))).height(30).padding([0, 8]).on_press(m)) }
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
        let panel = surface(bottom_surface(), column![container(grab).width(Length::Fill).center_x(Length::Fill), content.into()].spacing(8)).padding(Padding { top: 12.0, right: 12.0, bottom: 20.0, left: 12.0 }).width(Length::Fill).opacity(m);
        let panel = float(opaque(panel)).translate(move |_, _| Vector::new(0.0, 40.0 * (1.0 - m)));
        return stack![scrim, container(panel).width(Length::Fill).height(Length::Fill).align_y(Alignment::End).padding(6)].into();
    }
    let panel = surface(float_surface(), content).padding(6).opacity(m);
    let panel = float(opaque(panel)).scale(0.94 + 0.06 * m).translate(move |_, _| Vector::new(0.0, -10.0 * (1.0 - m)));
    let placed = container(panel).width(Length::Fill).height(Length::Fill).align_x(Alignment::End).padding(Padding { top, right, ..Padding::ZERO });
    stack![mouse_area(Space::new().width(Length::Fill).height(Length::Fill)).on_press(close), placed].into()
}

/// A dialog in the middle of the window, over a veil.
pub fn dialog<'a, M: Clone + 'a>(content: impl Into<Element<'a, M>>, m: f32, close: M, width: f32) -> Element<'a, M> {
    let m = m.clamp(0.0, 1.0);
    let scrim = mouse_area(container(Space::new()).width(Length::Fill).height(Length::Fill).style(move |_| container::Style { background: Some(fade(ink(), 0.20 * m).into()), ..Default::default() })).on_press(close);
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
