//! The pieces every page is built of: text in the app's sizes, numbers with their label, chips, list rows, fields,
//! empty states and tooltips. A page says what it shows; these say how.
use crate::icon::{self, icon};
use crate::press::{Look, press};
use crate::theme::*;
use iced::widget::{Space, Text, column, container, row, text, text_input, tooltip};
use iced::{Alignment, Color, Element, Length, Padding};

/// Text at `size` and `weight`, in `color`.
pub fn tx<'a>(s: impl text::IntoFragment<'a>, size: f32, weight: u16, color: Color) -> Text<'a> { text(s).size(size).font(crate::theme::text(weight)).color(color) }

/// A page's title.
pub fn h1<'a>(s: impl text::IntoFragment<'a>) -> Text<'a> { tx(s, 26.0, 700, ink()).font(display(700)) }
/// A drawer's or a dialog's title.
pub fn h2<'a>(s: impl text::IntoFragment<'a>) -> Text<'a> { tx(s, 22.0, 700, ink()).font(display(700)) }
/// A block's title in a page.
pub fn h3<'a>(s: impl text::IntoFragment<'a>) -> Text<'a> { tx(s, 16.0, 650, ink()) }
/// Running text.
pub fn body<'a>(s: impl text::IntoFragment<'a>) -> Text<'a> { tx(s, 15.5, 500, ink()) }
/// Text that says less: under a title, beside a number.
pub fn small<'a>(s: impl text::IntoFragment<'a>) -> Text<'a> { tx(s, 13.5, 500, ink3()) }
/// The label over a block.
pub fn label<'a>(s: impl text::IntoFragment<'a>) -> Text<'a> { tx(s, 14.5, 600, ink2()) }

/// A number over what it is.
pub fn stat<'a, M: 'a>(value: String, what: String, size: f32, colour: Color) -> Element<'a, M> {
    column![tx(value, size, 600, colour), tx(what, 13.5 + (size - 22.0).max(0.0) * 0.2, 500, ink3())].spacing(2).align_x(Alignment::Center).into()
}

/// A pill of colour around a short text.
pub fn chip<'a, M: 'a>(s: impl text::IntoFragment<'a>, fg: Color, bg: Color) -> Element<'a, M> {
    container(tx(s, 12.5, 700, fg)).padding([2, 7]).style(move |_| container::Style { background: Some(bg.into()), border: iced::border::rounded(6), ..Default::default() }).into()
}

/// A block sunk in the panel.
pub fn well<'a, M: 'a>(content: impl Into<Element<'a, M>>) -> container::Container<'a, M> {
    container(content).padding(16).style(|_| container::Style { background: Some(sunken().into()), border: iced::border::rounded(16), ..Default::default() })
}

/// A row to press: an icon, a title and what it says, an arrow.
pub fn item<'a, M: Clone + 'a>(glyph: Option<char>, title: String, sub: Option<String>, on: Option<M>) -> Element<'a, M> {
    let mut r = row![].spacing(14).align_y(Alignment::Center);
    if let Some(g) = glyph {
        r = r.push(container(icon(g, 18.0, acc_ink())).width(38).height(38).center(38).style(|_| container::Style { background: Some(acc_tint().into()), border: iced::border::rounded(11), ..Default::default() }));
    }
    let mut words = column![tx(title, 15.5, 600, ink())].spacing(2).width(Length::Fill);
    if let Some(s) = sub { words = words.push(small(s)) }
    r = r.push(words);
    if on.is_some() { r = r.push(icon(icon::CHEVRON_RIGHT, 17.0, ink3())) }
    press(Look::Ghost, r).width(Length::Fill).height(if glyph.is_some() { 60 } else { 52 }).radius(14.0).padding([0, 12]).on_press_maybe(on).into()
}

/// A line of text to type in, in the app's style.
pub fn field<'a, M: Clone + 'a>(placeholder: &str, value: &str, on_input: impl Fn(String) -> M + 'a) -> text_input::TextInput<'a, M> {
    text_input(placeholder, value).on_input(on_input).size(15.0).font(crate::theme::text(500)).padding([10, 14]).style(|_, status| {
        let focused = matches!(status, text_input::Status::Focused { .. });
        let hovered = matches!(status, text_input::Status::Hovered);
        text_input::Style {
            background: raised().into(),
            border: iced::Border { radius: 12.0.into(), width: if focused { 1.5 } else { 1.0 }, color: if focused { acc() } else if hovered { ink4() } else { line2() } },
            icon: ink3(),
            placeholder: ink3(),
            value: ink(),
            selection: fade(acc(), 0.25),
        }
    })
}

/// What a page says when it has nothing to show yet.
pub fn empty<'a, M: 'a>(glyph: char, title: String, sub: String) -> Element<'a, M> {
    column![container(icon(glyph, 26.0, acc_ink())).width(60).height(60).center(60).style(|_| container::Style { background: Some(acc_tint().into()), border: iced::border::rounded(18), ..Default::default() }), tx(title, 18.0, 650, ink()), tx(sub, 14.5, 500, ink3()).align_x(Alignment::Center)]
        .spacing(10)
        .align_x(Alignment::Center)
        .max_width(380)
        .into()
}

/// A tooltip in the app's style.
pub fn hint<'a, M: 'a>(content: impl Into<Element<'a, M>>, tip: String, side: tooltip::Position) -> Element<'a, M> {
    tooltip(content, container(tx(tip, 13.5, 550, sheet())).padding([7, 12]).style(|_| container::Style { background: Some(fade(ink(), 0.92).into()), border: iced::border::rounded(10), ..Default::default() }), side).gap(10).into()
}

/// A small square avatar, the first letter of a name in the ink.
pub fn avatar<'a, M: 'a>(name: &str, size: f32) -> Element<'a, M> {
    let letter = name.chars().next().map(|c| c.to_uppercase().to_string()).unwrap_or_else(|| "?".into());
    container(text(letter).size(size * 0.44).font(display(700)).color(sheet())).width(size).height(size).center(size).style(move |_| container::Style { background: Some(ink().into()), border: iced::border::rounded(size * 0.32), ..Default::default() }).into()
}

/// The page's pages, as tabs: the chosen one in ink, marked by a short bar of the accent under it.
pub fn tabs<'a, M: Clone + 'a>(items: Vec<(String, M, bool)>) -> Element<'a, M> {
    row(items.into_iter().map(|(name, m, on)| {
        let mark = container(Space::new()).width(20).height(3).style(move |_| container::Style { background: Some(if on { acc() } else { Color::TRANSPARENT }.into()), border: iced::border::rounded(2), ..Default::default() });
        let cell = column![Space::new().height(3), tx(name, 14.5, if on { 650 } else { 500 }, if on { ink() } else { ink2() }), mark].spacing(6).align_x(Alignment::Center);
        press(Look::Ghost, cell).height(40).padding([0, 14]).on_press(m).into()
    }))
    .spacing(4)
    .into()
}

/// The track a set of segments sits in.
pub fn track<'a, M: 'a>(content: impl Into<Element<'a, M>>) -> container::Container<'a, M> {
    container(content).padding(3).style(|_| container::Style { background: Some(crate::theme::track().into()), border: iced::border::rounded(12), ..Default::default() })
}

/// Space that takes what is left.
pub fn fill<'a, M: 'a>() -> Element<'a, M> { Space::new().width(Length::Fill).height(Length::Fill).into() }

pub fn gap<'a, M: 'a>(h: f32) -> Element<'a, M> { Space::new().height(h).into() }

/// A key on the keyboard.
pub fn kbd<'a, M: 'a>(k: String) -> Element<'a, M> {
    container(tx(k, 12.5, 600, ink())).padding([4, 9]).style(|_| container::Style { background: Some(raised().into()), border: iced::Border { radius: 7.0.into(), width: 1.0, color: line2() }, shadow: iced::Shadow { color: fade(shade(), if is_dark() { 0.45 } else { 0.10 }), offset: iced::Vector::new(0.0, 1.0), blur_radius: 2.0 }, ..Default::default() }).into()
}

/// A horizontal bar filled to `ratio`.
pub fn bar<'a, M: 'a>(ratio: f32, colour: Color, height: f32) -> Element<'a, M> {
    let r = ratio.clamp(0.0, 1.0);
    container(row![container(Space::new()).width(Length::FillPortion((r * 1000.0) as u16 + 1)).height(height).style(move |_| container::Style { background: Some(colour.into()), border: iced::border::rounded(height), ..Default::default() }), Space::new().width(Length::FillPortion(((1.0 - r) * 1000.0) as u16 + 1))])
        .width(Length::Fill)
        .style(move |_| container::Style { background: Some(line2().into()), border: iced::border::rounded(height), ..Default::default() })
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
pub fn pills<'a, M: Clone + 'a>(items: Vec<(String, M, bool)>) -> Element<'a, M> {
    row(items.into_iter().map(|(name, m, on)| press(Look::Chip { on }, tx(name, 13.5, if on { 600 } else { 500 }, if on { acc_ink() } else { ink2() })).height(32).radius(10.0).padding([0, 12]).on_press(m).into())).spacing(6).wrap().vertical_spacing(6).into()
}
