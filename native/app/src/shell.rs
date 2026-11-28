//! The frame every page sits in. On the desktop: the rail on the left, the sheet in the middle, the drawer on the
//! right. On a phone: the sheet, the tab bar under it, the drawer rising from the bottom. Places never change: the
//! title at the top left, the puzzle at the top right, the main action at the bottom in the middle.
use crate::surface::{Backdrop, surface};
use crate::icon::{self, icon};
use crate::page::{Drawer, View};
use crate::press::{Look, press};
use crate::theme::*;
use crate::ui::{self, tx};
use iced::widget::{Space, column, container, float, mouse_area, opaque, row, scrollable, stack, tooltip};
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

pub const MAIN: [(Section, char, &str); 5] = [(Section::Timer, icon::TIMER, "Timer"), (Section::Training, icon::TARGET, "Training"), (Section::Algs, icon::GRID, "Algs"), (Section::Challenges, icon::SWORDS, "Challenges"), (Section::Social, icon::USERS, "Social")];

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
    pub user: String,
    pub signed_in: bool,
    pub toast: Option<(String, Option<M>)>,
    pub go: fn(Section) -> M,
    pub sync: Option<(char, String)>,
}

pub fn frame<'a, M: Clone + 'a>(f: Frame<'a, M>) -> Element<'a, M> {
    let Frame { section, view, motion, phone, user, signed_in, toast, go, sync } = f;
    let a = view.chrome;
    let mut layers: Vec<Element<'a, M>> = vec![Backdrop.into()];
    let View { title, tabs, tools, body, drawer, overlay, .. } = view;

    // The body arrives from below and out of the panel's white.
    let e = motion.enter.clamp(0.0, 1.0);
    let body: Element<'a, M> = stack![
        float(container(body).width(Length::Fill).height(Length::Fill)).translate(move |_, _| Vector::new(0.0, 16.0 * (1.0 - e))),
        container(Space::new()).width(Length::Fill).height(Length::Fill).style(move |_| container::Style { background: Some(fade(sheet(), (1.0 - e) * 0.92).into()), ..Default::default() }),
    ]
    .into();

    // The ground holds the rail and the bar over the page; the page lies on a white panel.
    let tools_row = row(tools).spacing(8).align_y(Alignment::Center);
    let tabs_list: Option<Element<'a, M>> = (!tabs.is_empty()).then(|| ui::tabs(tabs));

    if phone {
        // The rail's tools live behind the profile on a phone: its header reaches them.
        let mut tools_row = tools_row;
        if matches!(section, Section::Profile | Section::Settings | Section::Help | Section::Devices) {
            for (g, s) in [(icon::BLUETOOTH, Section::Devices), (icon::HELP, Section::Help), (icon::SETTINGS, Section::Settings)] {
                let on = section == s;
                tools_row = tools_row.push(press(if on { Look::Tonal } else { Look::Soft }, icon(g, 18.0, if on { acc_ink() } else { ink2() })).width(40).height(40).padding(0).on_press(go(s)));
            }
        }
        let me = {
            let on = section == Section::Profile;
            let inner: Element<'a, M> = if signed_in { ui::avatar(&user, 34.0) } else { icon(icon::USER, 18.0, if on { acc_ink() } else { ink2() }).into() };
            press(if signed_in { Look::Ghost } else if on { Look::Tonal } else { Look::Soft }, inner).width(40).height(40).padding(0).opacity(a).on_press(go(Section::Profile))
        };
        let mut head = column![row![tx(title, 26.0, 700, fade(ink(), a)).font(display(700)), Space::new().width(Length::Fill), tools_row, me].spacing(8).align_y(Alignment::Center).height(48)].spacing(4);
        if let Some(list) = tabs_list { head = head.push(container(scrollable(list).direction(scrollable::Direction::Horizontal(scrollable::Scrollbar::hidden()))).padding(Padding { left: -6.0, ..Padding::ZERO })) }
        let (top, bottom) = if cfg!(target_os = "android") { (34.0, 20.0) } else { (8.0, 8.0) };
        let bar_h = 60.0 + bottom;
        let page = column![head, surface(panel_surface(), body).padding(14).width(Length::Fill).height(Length::Fill)].spacing(10).height(Length::Fill);
        layers.push(container(page).padding(Padding { top: top + 4.0, right: 14.0, bottom: bar_h + 10.0, left: 14.0 }).width(Length::Fill).height(Length::Fill).into());
        // The tab bar along the bottom: the current section's icon in the accent, a short bar of it above.
        let bar = row(MAIN.iter().map(|&(s, g, name)| {
            let on = section == s;
            let mark = container(Space::new()).width(28).height(3).style(move |_| container::Style { background: Some(if on { acc() } else { iced::Color::TRANSPARENT }.into()), border: iced::border::rounded(2), ..Default::default() });
            let cell = column![mark, Space::new().height(Length::Fill), icon(g, 22.0, fade(if on { acc() } else { ink3() }, a)), tx(t(name), 11.5, if on { 650 } else { 500 }, fade(if on { ink() } else { ink3() }, a)), Space::new().height(Length::Fill)].spacing(4).align_x(Alignment::Center);
            press(Look::Nav { on: false }, cell).width(Length::Fill).height(56).padding(0).radius(0.0).on_press(go(s)).into()
        }));
        let bar = surface(bar_surface(), container(bar).padding(Padding { top: 0.0, right: 8.0, bottom, left: 8.0 })).width(Length::Fill).height(bar_h);
        layers.push(container(bar).width(Length::Fill).height(Length::Fill).align_y(Alignment::End).into());
        if let Some(d) = drawer { layers.push(bottom_sheet(d, motion.drawer, motion.content)) }
    } else {
        let lead: Element<'a, M> = match tabs_list {
            Some(list) => list,
            None => tx(title, 22.0, 700, fade(ink(), a)).font(display(700)).into(),
        };
        let head = row![lead, Space::new().width(Length::Fill), tools_row].spacing(18).align_y(Alignment::Center).height(44);
        let side: Element<'a, M> = match drawer {
            Some(d) => side_drawer(d, motion.drawer, motion.content),
            None => Space::new().width(0).into(),
        };
        let sheet = surface(panel_surface(), body).padding(Padding { top: 22.0, right: 24.0, bottom: 18.0, left: 24.0 }).width(Length::Fill).height(Length::Fill);
        let main = column![head, row![sheet, side].height(Length::Fill)].spacing(12).width(Length::Fill).height(Length::Fill);
        let rail = rail(section, a, &user, signed_in, go, sync);
        layers.push(row![rail, container(main).padding(Padding { top: 12.0, right: 12.0, bottom: 12.0, left: 0.0 })].into());
    }
    if let Some((text, action)) = toast && motion.toast > 0.002 { layers.push(toast_layer(text, action, motion.toast, phone)) }
    if let Some(o) = overlay { layers.push(o) }
    stack(layers).into()
}

/// The app's mark: a 3×3 face, its top right sticker in the accent.
pub fn logo<'a, M: 'a>(cell: f32, a: f32) -> Element<'a, M> {
    let gap = cell * 0.3;
    column((0..3).map(|r| row((0..3).map(|c| container(Space::new()).width(cell).height(cell).style(move |_| container::Style { background: Some(fade(if r == 0 && c == 2 { acc() } else { ink() }, a).into()), border: iced::border::rounded(cell * 0.3), ..Default::default() }).into())).spacing(gap).into())).spacing(gap).into()
}

fn rail<'a, M: Clone + 'a>(section: Section, a: f32, user: &str, signed_in: bool, go: fn(Section) -> M, sync: Option<(char, String)>) -> Element<'a, M> {
    // A section: its icon and name; the current one on a panel of its own, a bar of the accent beside it.
    let nav = |s: Section, g: char, name: &str| -> Element<'a, M> {
        let on = section == s;
        let mark = container(Space::new()).width(3).height(18).style(move |_| container::Style { background: Some(if on { fade(acc(), a) } else { iced::Color::TRANSPARENT }.into()), border: iced::border::rounded(2), ..Default::default() });
        let cell = row![icon(g, 18.0, fade(if on { acc() } else { ink3() }, a)), tx(t(name), 14.5, if on { 650 } else { 500 }, fade(if on { ink() } else { ink2() }, a))].spacing(12).width(Length::Fill).align_y(Alignment::Center);
        row![mark, press(Look::Nav { on }, cell).width(Length::Fill).height(40).padding([0, 12]).opacity(a).on_press(go(s))].spacing(10).align_y(Alignment::Center).into()
    };
    let brand = row![logo(6.0, a), tx("Qbix", 21.0, 700, fade(ink(), a)).font(display(700))].spacing(10).align_y(Alignment::Center);
    let mut col = column![container(brand).height(48).padding(Padding { left: 17.0, ..Padding::ZERO }).center_y(48), Space::new().height(14)].spacing(4);
    for &(s, g, name) in &MAIN { col = col.push(nav(s, g, name)) }
    col = col.push(Space::new().height(Length::Fill));
    col = col.push(nav(Section::Devices, icon::BLUETOOTH, "Devices"));
    col = col.push(nav(Section::Help, icon::HELP, "Help"));
    col = col.push(nav(Section::Settings, icon::SETTINGS, "Settings"));
    // Who is signed in, under a line: the profile.
    let on = section == Section::Profile;
    let face: Element<'a, M> = if signed_in { ui::avatar(user, 34.0) } else { container(icon(icon::USER, 17.0, ink2())).width(34).height(34).center(34).style(|_| container::Style { background: Some(crate::theme::track().into()), border: iced::border::rounded(11), ..Default::default() }).into() };
    let (status, tip) = match sync {
        Some((g, tip)) => (row![icon(g, 13.0, ink3()), ui::small(tip.clone())].spacing(5).align_y(Alignment::Center), Some(tip)),
        None => (row![ui::small(if signed_in { t("Profile") } else { t("Sign in") })], None),
    };
    let who = row![face, column![tx(if signed_in { user.to_string() } else { t("Profile") }, 13.5, 650, fade(ink(), a)), status].spacing(2).width(Length::Fill)].spacing(10).width(Length::Fill).align_y(Alignment::Center);
    let who: Element<'a, M> = press(Look::Nav { on }, who).width(Length::Fill).height(52).padding([0, 8]).opacity(a).on_press(go(Section::Profile)).into();
    let who = match tip {
        Some(tip) => ui::hint(who, tip, tooltip::Position::Top),
        None => who,
    };
    let rule = container(Space::new()).width(Length::Fill).height(1).style(|_| container::Style { background: Some(line().into()), ..Default::default() });
    col = col.push(Space::new().height(10));
    col = col.push(container(rule).padding(Padding { left: 13.0, ..Padding::ZERO }));
    col = col.push(container(who).padding(Padding { left: 13.0, top: 6.0, ..Padding::ZERO }));
    container(col).width(232).height(Length::Fill).padding(Padding { top: 12.0, right: 14.0, bottom: 12.0, left: 10.0 }).into()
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
    let body = float(container(inner).width(DRAWER - 40.0).height(Length::Fill)).translate(move |_, _| Vector::new(28.0 * (1.0 - c), 0.0));
    let pane = surface(panel_surface(), body).padding(20).width(DRAWER * w).height(Length::Fill).opacity(w.min(1.0));
    container(pane).padding(Padding { left: 12.0 * w, ..Padding::ZERO }).clip(true).into()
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
    let mut content = row![tx(text, 15.5, 550, fade(ink(), t))].spacing(18).align_y(Alignment::Center);
    let has_action = action.is_some();
    if let Some(m) = action { content = content.push(press(Look::Tonal, row![icon(icon::UNDO, 16.0, fade(acc_ink(), t)), tx(qbix_core::t("Undo"), 15.0, 650, fade(acc_ink(), t))].spacing(6).align_y(Alignment::Center)).height(36).padding([0, 14]).on_press(m)) }
    let body = surface(float_surface(), content).padding(Padding { top: 8.0, right: if has_action { 8.0 } else { 22.0 }, bottom: 8.0, left: 22.0 }).opacity(t);
    let body = float(opaque(body)).translate(move |_, _| Vector::new(0.0, 18.0 * (1.0 - t))).scale(0.96 + 0.04 * t);
    container(body).width(Length::Fill).height(Length::Fill).align_x(Alignment::Center).align_y(Alignment::End).padding(Padding { bottom: if phone { 110.0 } else { 120.0 }, ..Padding::ZERO }).into()
}

/// A menu floating at a place of the window, closed by a press outside it.
pub fn popover<'a, M: Clone + 'a>(content: impl Into<Element<'a, M>>, m: f32, close: M, top: f32, right: f32) -> Element<'a, M> {
    let m = m.clamp(0.0, 1.0);
    let panel = surface(float_surface(), content).padding(10).opacity(m);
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
