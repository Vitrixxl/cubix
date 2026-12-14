//! The pieces every page is built of: text in the app's sizes, numbers with their label, chips, list rows, fields,
//! empty states and tooltips. A page says what it shows; these say how.
use crate::icon::{self, icon};
use crate::press::{Look, press};
use crate::theme::*;
use iced::widget::{Space, Text, column, container, row, text, text_input, tooltip};
use iced::{Alignment, Color, Element, Length, Padding};

/// Text at `size` and `weight`, in `color`.
pub fn tx<'a>(s: impl text::IntoFragment<'a>, size: f32, weight: u16, color: Color) -> Text<'a> { text(s).size(size).font(crate::theme::text(weight)).color(color) }

/// A drawer's or a dialog's title.
pub fn h2<'a>(s: impl text::IntoFragment<'a>) -> Text<'a> { tx(s, 20.0, 600, ink()) }
/// Running text.
pub fn body<'a>(s: impl text::IntoFragment<'a>) -> Text<'a> { tx(s, 15.0, 400, ink()) }
/// Text that says less: under a title, beside a number.
pub fn small<'a>(s: impl text::IntoFragment<'a>) -> Text<'a> { tx(s, 13.0, 400, ink3()) }
/// The label over a block.
pub fn label<'a>(s: impl text::IntoFragment<'a>) -> Text<'a> { tx(s, 13.0, 600, ink3()) }

/// A number over what it is.
pub fn stat<'a, M: 'a>(value: String, what: String, size: f32, colour: Color) -> Element<'a, M> {
    column![tx(value, size, 600, colour), tx(what, 13.5 + (size - 22.0).max(0.0) * 0.2, 500, ink3())].spacing(2).align_x(Alignment::Center).into()
}

/// A pill of colour around a short text.
pub fn chip<'a, M: 'a>(s: impl text::IntoFragment<'a>, fg: Color, bg: Color) -> Element<'a, M> {
    container(tx(s, 12.5, 700, fg)).padding([2, 7]).style(move |_| container::Style { background: Some(bg.into()), border: iced::border::rounded(6), ..Default::default() }).into()
}

/// A card: the one kind of box, for what a page is about (the case being trained, today's scramble).
pub fn card<'a, M: 'a>(content: impl Into<Element<'a, M>>) -> container::Container<'a, M> {
    container(content).padding(18).style(|_| container::Style { background: Some(sunken().into()), border: iced::Border { radius: 14.0.into(), width: 1.0, color: crate::theme::line() }, ..Default::default() })
}

/// A section of a page: its title in small muted type, what stands at its right, then its content.
pub fn sec<'a, M: 'a>(title: String, right: Option<Element<'a, M>>, body: impl Into<Element<'a, M>>) -> Element<'a, M> {
    let mut head = row![tx(title, 13.0, 600, ink3()), Space::new().width(Length::Fill)].align_y(Alignment::Center);
    if let Some(r) = right { head = head.push(r) }
    column![head, body.into()].spacing(8).width(Length::Fill).into()
}

/// A small muted text at the right of a section's title.
pub fn aside<'a, M: 'a>(s: String) -> Option<Element<'a, M>> { Some(tx(s, 13.0, 500, ink3()).into()) }

/// A line of a list: what leads it, its title and what it says, a value, what stands at its right; a hairline under it.
pub struct Line<'a, M> {
    lead: Option<Element<'a, M>>,
    title: Element<'a, M>,
    sub: Option<String>,
    value: Option<String>,
    right: Option<Element<'a, M>>,
    on: Option<M>,
}

pub fn line<'a, M: 'a>(title: String) -> Line<'a, M> { Line { lead: None, title: tx(title, 15.0, 500, ink()).into(), sub: None, value: None, right: None, on: None } }

/// A line whose title is an algorithm.
pub fn alg_line<'a, M: 'a>(alg: String) -> Line<'a, M> { Line { title: tx(alg, 15.0, 600, ink()).into(), ..line(String::new()) } }

impl<'a, M: Clone + 'a> Line<'a, M> {
    pub fn lead(mut self, e: impl Into<Element<'a, M>>) -> Self {
        self.lead = Some(e.into());
        self
    }
    pub fn sub(mut self, s: String) -> Self {
        self.sub = Some(s);
        self
    }
    pub fn value(mut self, s: String) -> Self {
        self.value = Some(s);
        self
    }
    pub fn right(mut self, e: impl Into<Element<'a, M>>) -> Self {
        self.right = Some(e.into());
        self
    }
    pub fn on(mut self, m: Option<M>) -> Self {
        self.on = m;
        self
    }
}

impl<'a, M: Clone + 'a> From<Line<'a, M>> for Element<'a, M> {
    fn from(l: Line<'a, M>) -> Self {
        // A line is at least 50 tall: one line of text gets more room around it than two.
        let pad = if l.sub.is_some() || l.lead.is_some() { 8 } else { 15 };
        let mut r = row![].spacing(12).align_y(Alignment::Center);
        if let Some(e) = l.lead { r = r.push(e) }
        let mut words = column![l.title].spacing(1).width(Length::Fill);
        if let Some(s) = l.sub { words = words.push(tx(s, 13.0, 400, ink3())) }
        r = r.push(words);
        if let Some(v) = l.value { r = r.push(tx(v, 14.0, 400, ink3())) }
        if let Some(e) = l.right { r = r.push(e) }
        let pressable = l.on.is_some();
        if pressable { r = r.push(icon(icon::CHEVRON_RIGHT, 14.0, ink3())) }
        let body: Element<'a, M> = if pressable { press(Look::Ghost, r).width(Length::Fill).height(Length::Shrink).radius(0.0).padding([pad, 0]).on_press_maybe(l.on).into() } else { container(r).width(Length::Fill).padding([pad, 0]).into() };
        column![body, rule()].into()
    }
}

/// Lines under a first hairline.
pub fn rows<'a, M: 'a>(list: Vec<Element<'a, M>>) -> Element<'a, M> { column(std::iter::once(rule()).chain(list)).width(Length::Fill).into() }

/// Numbers three across, each under its label, hairlines between them.
pub fn stats<'a, M: 'a>(list: Vec<(String, String)>) -> Element<'a, M> {
    let mut col = column![].spacing(10).width(Length::Fill);
    let mut list = list.into_iter().peekable();
    while list.peek().is_some() {
        let mut r = row![].height(56);
        for i in 0..3 {
            if i > 0 { r = r.push(container(Space::new()).width(1).height(Length::Fill).style(|_| container::Style { background: Some(crate::theme::line().into()), ..Default::default() })) }
            let cell: Element<'a, M> = match list.next() {
                Some((label, value)) => column![tx(label, 12.0, 400, ink3()), tx(value, 21.0, 600, ink())].spacing(0).into(),
                None => Space::new().into(),
            };
            r = r.push(container(cell).width(Length::Fill).center_y(Length::Fill).padding([0, 14]));
        }
        col = col.push(boxed(r, 1.0));
    }
    col.into()
}

/// A closed box: a hairline on its four sides, on a ground a shade off the page's.
pub fn boxed<'a, M: 'a>(content: impl Into<Element<'a, M>>, a: f32) -> container::Container<'a, M> {
    container(content).width(Length::Fill).clip(true).style(move |_| container::Style { background: Some(fade(sunken(), a).into()), border: iced::Border { radius: 12.0.into(), width: 1.0, color: fade(crate::theme::line(), a) }, ..Default::default() })
}

/// The room inside a pane, around what scrolls in it.
pub const PANE: Padding = Padding { top: 22.0, right: 14.0, bottom: 22.0, left: 24.0 };

/// What stands beside a page's main column on the desktop: a pane of its own, floating on the ground as the
/// navigation does, where a hairline would cut the window in boxes.
pub fn pane<'a, M: 'a>(content: impl Into<Element<'a, M>>) -> container::Container<'a, M> {
    container(content).height(Length::Fill).padding(Padding { right: 6.0, ..Padding::ZERO }).clip(true).style(|_| container::Style { background: Some(sunken().into()), border: iced::border::rounded(20), ..Default::default() })
}

/// A page in two columns on the desktop, the second in a pane; one after the other on a phone.
pub fn cols<'a, M: 'a>(phone: bool, main: impl Into<Element<'a, M>>, side: impl Into<Element<'a, M>>) -> Element<'a, M> {
    if phone { return scroll(column![main.into(), side.into()].spacing(32).padding(Padding { right: 10.0, bottom: 16.0, ..Padding::ZERO })).height(Length::Fill).into() }
    row![scroll(container(main).padding(Padding { top: 10.0, right: 16.0, bottom: 24.0, left: 0.0 })).height(Length::Fill), pane(scroll(container(side).padding(PANE)).height(Length::Fill)).width(400)].spacing(24).height(Length::Fill).into()
}

/// A plain button of the app: 40 tall, or 32 when `small`.
pub fn button<'a, M: Clone + 'a>(look: Look, glyph: Option<char>, label: String, small: bool) -> crate::press::Press<'a, M> {
    let colour = match look {
        Look::Primary => on_acc(),
        Look::Danger => bad(),
        Look::Tonal => acc_ink(),
        _ => ink(),
    };
    let mut r = row![].spacing(7).align_y(Alignment::Center);
    if let Some(g) = glyph { r = r.push(icon(g, 15.0, colour)) }
    press(look, r.push(tx(label, if small { 13.0 } else { 14.0 }, 600, colour))).height(if small { 32 } else { 40 }).padding([0, if small { 12 } else { 16 }])
}

/// A medal: gold, silver, bronze, or not yet won.
pub fn medal<'a, M: 'a>(tier: Option<&str>) -> Element<'a, M> {
    let (bg, fg) = match tier {
        Some("gold") => (Color::from_rgb8(0xe2, 0xb5, 0x4a), Color::from_rgb8(0x2a, 0x1c, 0x00)),
        Some("silver") => (Color::from_rgb8(0xbf, 0xc4, 0xce), Color::from_rgb8(0x1d, 0x22, 0x30)),
        Some("bronze") => (Color::from_rgb8(0xc0, 0x8a, 0x62), Color::from_rgb8(0x2a, 0x14, 0x05)),
        _ => (crate::theme::track(), ink3()),
    };
    container(icon(icon::STAR, 16.0, fg)).width(36).height(36).center(36).style(move |_| container::Style { background: Some(bg.into()), border: iced::border::rounded(18), ..Default::default() }).into()
}

/// A row to press: an icon, a title and what it says, an arrow.
pub fn item<'a, M: Clone + 'a>(glyph: Option<char>, title: String, sub: Option<String>, on: Option<M>) -> Element<'a, M> {
    let mut l = line(title).on(on);
    if let Some(g) = glyph { l = l.lead(container(icon(g, 18.0, acc_ink())).width(36).height(36).center(36).style(|_| container::Style { background: Some(acc_tint().into()), border: iced::border::rounded(9), ..Default::default() })) }
    if let Some(s) = sub { l = l.sub(s) }
    l.into()
}

/// A line of text to type in, in the app's style.
pub fn field<'a, M: Clone + 'a>(placeholder: &str, value: &str, on_input: impl Fn(String) -> M + 'a) -> text_input::TextInput<'a, M> {
    text_input(placeholder, value).on_input(on_input).size(15.0).font(crate::theme::text(400)).padding([10, 12]).style(|_, status| {
        let focused = matches!(status, text_input::Status::Focused { .. });
        text_input::Style { background: sunken().into(), border: iced::Border { radius: 14.0.into(), width: if focused { 1.5 } else { 1.0 }, color: if focused { acc() } else { crate::theme::line() } }, icon: ink3(), placeholder: ink3(), value: ink(), selection: fade(acc(), 0.3) }
    })
}

/// What a page says when it has nothing to show yet: a title and a line, no picture.
pub fn empty<'a, M: 'a>(_glyph: char, title: String, sub: String) -> Element<'a, M> {
    column![tx(title, 17.0, 600, ink()), tx(sub, 14.0, 400, ink3()).align_x(Alignment::Center)].spacing(4).align_x(Alignment::Center).max_width(380).into()
}

/// A tooltip in the app's style.
pub fn hint<'a, M: 'a>(content: impl Into<Element<'a, M>>, tip: String, side: tooltip::Position) -> Element<'a, M> {
    tooltip(content, container(tx(tip, 13.0, 500, sheet())).padding([6, 10]).style(|_| container::Style { background: Some(ink().into()), border: iced::border::rounded(8), ..Default::default() }), side).gap(10).into()
}

/// A round avatar: a name's initials, in one of seven hues chosen by the name.
pub fn avatar<'a, M: 'a>(name: &str, size: f32) -> Element<'a, M> {
    let initials: String = name.split(|c: char| c == ' ' || c == '_').filter_map(|w| w.chars().next()).take(2).flat_map(char::to_uppercase).collect();
    let h = hue(name.bytes().map(usize::from).sum());
    container(tx(if initials.is_empty() { "?".into() } else { initials }, size * 0.36, 600, mix(h, ink(), 0.2))).width(size).height(size).center(size).style(move |_| container::Style { background: Some(mix(sunken(), h, 0.22).into()), border: iced::border::rounded(size / 2.0), ..Default::default() }).into()
}

/// The page's pages, as a segmented control: the chosen one raised on its thumb.
pub fn segments<'a, M: Clone + 'a>(items: Vec<(String, M, bool)>) -> Element<'a, M> { segments_of(items, false) }

/// Segments sharing the width they are given (`fill`), or as wide as their names.
pub fn segments_of<'a, M: Clone + 'a>(items: Vec<(String, M, bool)>, fill: bool) -> Element<'a, M> {
    // The track's room around its segments is part of its height: 44 on a phone, 40 on the desktop.
    let h = if phone() { 36 } else { 32 };
    let t = track(row(items.into_iter().map(|(name, m, on)| press(Look::Tab { on }, tx(name, 14.0, 500, if on { ink() } else { ink3() })).width(if fill { Length::Fill } else { Length::Shrink }).height(h).radius(8.0).padding([0, if fill { 6 } else { 18 }]).on_press(m).into())).spacing(2));
    if fill { t.width(Length::Fill).into() } else { t.into() }
}

static PHONE: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
/// Whether the window is a phone's: the pieces that differ there read it rather than take it from every caller.
pub fn phone() -> bool { PHONE.load(std::sync::atomic::Ordering::Relaxed) }
pub fn set_phone(on: bool) { PHONE.store(on, std::sync::atomic::Ordering::Relaxed) }
/// A tool of the page's bar: a quiet icon on the desktop, a filled square under the thumb on a phone.
pub fn tool_look() -> Look { if phone() { Look::Soft } else { Look::Ghost } }
pub fn tool_size() -> f32 { if phone() { 44.0 } else { 36.0 } }

/// A hairline across.
pub fn rule<'a, M: 'a>() -> Element<'a, M> {
    container(Space::new()).width(Length::Fill).height(1).style(|_| container::Style { background: Some(crate::theme::line().into()), ..Default::default() }).into()
}

/// The track a set of segments sits in.
pub fn track<'a, M: 'a>(content: impl Into<Element<'a, M>>) -> container::Container<'a, M> {
    container(content).padding(4).style(|_| container::Style { background: Some(crate::theme::track().into()), border: iced::border::rounded(15), ..Default::default() })
}

/// Space that takes what is left.
pub fn fill<'a, M: 'a>() -> Element<'a, M> { Space::new().width(Length::Fill).height(Length::Fill).into() }


/// A key on the keyboard.
pub fn kbd<'a, M: 'a>(k: String) -> Element<'a, M> {
    container(tx(k, 12.5, 600, ink())).padding([4, 9]).style(|_| container::Style { background: Some(raised().into()), border: iced::Border { radius: 7.0.into(), width: 1.0, color: line2() }, shadow: iced::Shadow { color: fade(shade(), if is_dark() { 0.45 } else { 0.10 }), offset: iced::Vector::new(0.0, 1.0), blur_radius: 2.0 }, ..Default::default() }).into()
}

/// A horizontal bar filled to `ratio`.
pub fn bar<'a, M: 'a>(ratio: f32, colour: Color, height: f32) -> Element<'a, M> {
    let r = ratio.clamp(0.0, 1.0);
    container(row![container(Space::new()).width(Length::FillPortion((r * 1000.0) as u16 + 1)).height(height).style(move |_| container::Style { background: Some(colour.into()), border: iced::border::rounded(height), ..Default::default() }), Space::new().width(Length::FillPortion(((1.0 - r) * 1000.0) as u16 + 1))])
        .width(Length::Fill)
        .style(move |_| container::Style { background: Some(crate::theme::track().into()), border: iced::border::rounded(height), ..Default::default() })
        .into()
}

pub fn padding_top(top: f32) -> Padding { Padding { top, ..Padding::ZERO } }

/// A vertical scroll in the app's style: a slim bar that shows only on its rail.
pub fn scroll<'a, M: 'a>(content: impl Into<Element<'a, M>>) -> iced::widget::Scrollable<'a, M> {
    iced::widget::scrollable(content).width(Length::Fill).direction(iced::widget::scrollable::Direction::Vertical(iced::widget::scrollable::Scrollbar::new().width(5).scroller_width(5).margin(2))).style(|_, status| {
        use iced::widget::scrollable::{Rail, Scroller, Status, Style};
        let active = matches!(status, Status::Hovered { .. } | Status::Dragged { .. });
        let rail = Rail { background: None, border: iced::Border::default(), scroller: Scroller { background: fade(ink(), if active { 0.28 } else { 0.12 }).into(), border: iced::border::rounded(4) } };
        Style { container: container::Style::default(), vertical_rail: rail, horizontal_rail: rail, gap: None, auto_scroll: iced::widget::scrollable::AutoScroll { background: fade(sheet(), 0.9).into(), border: iced::border::rounded(99), shadow: iced::Shadow::default(), icon: ink2() } }
    })
}

/// Filters that wrap onto the next line: outlined, the chosen one tinted with the accent.
pub fn pills<'a, M: Clone + 'a>(mut items: Vec<(String, M, bool)>) -> Element<'a, M> {
    let pill = |(name, m, on): (String, M, bool)| press(Look::Chip { on }, tx(name, 14.0, 500, if on { ink() } else { ink3() })).height(if phone() { 38 } else { 32 }).radius(8.0).padding([0, 11]).on_press(m);
    if !phone() { return row(items.into_iter().map(|i| pill(i).into())).spacing(6).wrap().vertical_spacing(6).into() }
    // On a phone the choices share full rows, as many rows as their names need: none is left alone on a line by a wrap.
    let rows = items.iter().map(|i| i.0.chars().count() + 4).sum::<usize>().div_ceil(36).max(1);
    let per = items.len().div_ceil(rows).max(1);
    let mut col = column![].spacing(6).width(Length::Fill);
    while !items.is_empty() {
        let n = per.min(items.len());
        col = col.push(row(items.drain(..n).map(|i| pill(i).width(Length::Fill).into())).spacing(6));
    }
    col.into()
}
