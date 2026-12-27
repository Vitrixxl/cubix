//! A frame of the app run as WebAssembly (native/guest), as it crosses to its host (native/vm) and back: what the window
//! heard goes in, what to draw comes out. Written field by field (`qbix_core::wire`), never as this version of egui lays
//! its own types out: the host may be months older than the app. What the app never uses of egui is left out.
//!
//! The triangles and the letters stay in the app's memory: only where they are is written, and the host copies them from
//! there to the graphics card's hands.
use egui::epaint::textures::{TextureFilter, TextureWrapMode};
use egui::{Event, IMEPurpose, ImeEvent, Modifiers, MouseWheelSource, MouseWheelUnit, PointerButton, Pos2, Rect, TextureId, Theme, TouchPhase};
use qbix_core::wire::{In, Out};

/// The version of what is written here and of what the app asks of its host at the least: a host only runs an app made for
/// this one. To be raised when either changes for good, never for what is only added at the end.
pub const VERSION: u32 = 1;

/// How long ago an event came, when nobody said.
const NEVER: u64 = u64::MAX;

const PHASES: [TouchPhase; 4] = [TouchPhase::Start, TouchPhase::Move, TouchPhase::End, TouchPhase::Cancel];
const BUTTONS: [PointerButton; 5] = [PointerButton::Primary, PointerButton::Secondary, PointerButton::Middle, PointerButton::Extra1, PointerButton::Extra2];
const UNITS: [MouseWheelUnit; 3] = [MouseWheelUnit::Point, MouseWheelUnit::Line, MouseWheelUnit::Page];
const SOURCES: [MouseWheelSource; 4] = [MouseWheelSource::Unknown, MouseWheelSource::Wheel, MouseWheelSource::Trackpad, MouseWheelSource::Momentum];
const PURPOSES: [IMEPurpose; 3] = [IMEPurpose::Normal, IMEPurpose::Password, IMEPurpose::Terminal];
const FILTERS: [TextureFilter; 2] = [TextureFilter::Nearest, TextureFilter::Linear];
const WRAPS: [TextureWrapMode; 3] = [TextureWrapMode::ClampToEdge, TextureWrapMode::Repeat, TextureWrapMode::MirroredRepeat];

/// The place of a value in its list, as it is written.
fn place<T: PartialEq>(all: &[T], v: &T) -> u8 { all.iter().position(|a| a == v).unwrap_or(0) as u8 }

fn pick<T: Copy>(all: &[T], r: &mut In) -> Option<T> { all.get(r.u8()? as usize).copied() }

fn put_rect(o: &mut Out, r: Rect) { o.f32(r.min.x).f32(r.min.y).f32(r.max.x).f32(r.max.y); }

fn rect(r: &mut In) -> Option<Rect> { Some(Rect::from_min_max(point(r)?, point(r)?)) }

fn point(r: &mut In) -> Option<Pos2> { Some(Pos2::new(r.f32()?, r.f32()?)) }

#[cfg(any(test, target_family = "wasm"))]
fn put_texture(o: &mut Out, id: TextureId) { match id { TextureId::Managed(n) => o.u8(0).u64(n), TextureId::User(n) => o.u8(1).u64(n) }; }

#[cfg(any(test, not(target_family = "wasm")))]
fn texture(r: &mut In) -> Option<TextureId> { Some(match r.u8()? { 0 => TextureId::Managed(r.u64()?), _ => TextureId::User(r.u64()?) }) }

#[cfg(any(test, not(target_family = "wasm")))]
fn held(m: Modifiers) -> u8 { [m.alt, m.ctrl, m.shift, m.mac_cmd, m.command].into_iter().enumerate().map(|(i, on)| (on as u8) << i).sum() }

#[cfg(any(test, target_family = "wasm"))]
fn modifiers(bits: u8) -> Modifiers {
    let on = |i: u8| bits >> i & 1 == 1;
    Modifiers { alt: on(0), ctrl: on(1), shift: on(2), mac_cmd: on(3), command: on(4) }
}

#[cfg(any(test, not(target_family = "wasm")))]
pub use host::{Drawn, Layer, drawn, given};
#[cfg(any(test, target_family = "wasm"))]
pub use app::{made, received};

/// What the host does: writes what the window heard, reads what to draw.
#[cfg(any(test, not(target_family = "wasm")))]
mod host {
    use super::*;
    use crate::engine::Given;
    use egui::epaint::textures::{TextureOptions, TexturesDelta};
    use egui::epaint::{ColorImage, ImageData, ImageDelta, Mesh, Primitive, Vertex};
    use egui::output::IMEOutput;
    use egui::{ClippedPrimitive, CursorIcon, OpenUrl, OutputCommand, PlatformOutput, ViewportId};
    use std::sync::Arc;
    use std::time::{Duration, Instant};

    fn put_event(o: &mut Out, e: &Event) -> bool {
        match e {
            Event::Copy => { o.u8(0); }
            Event::Cut => { o.u8(1); }
            Event::Paste(t) => { o.u8(2).text(t); }
            Event::Text(t) => { o.u8(3).text(t); }
            Event::Key { key, physical_key, pressed, repeat, modifiers } => { o.u8(4).text(key.name()).maybe(*physical_key, |o, k| { o.text(k.name()); }).yes(*pressed).yes(*repeat).u8(held(*modifiers)); }
            Event::ModifiersChanged(m) => { o.u8(5).u8(held(*m)); }
            Event::PointerMoved(p) => { o.u8(6).f32(p.x).f32(p.y); }
            Event::MouseMoved(v) => { o.u8(7).f32(v.x).f32(v.y); }
            Event::PointerButton { pos, button, pressed, modifiers } => { o.u8(8).f32(pos.x).f32(pos.y).u8(place(&BUTTONS, button)).yes(*pressed).u8(held(*modifiers)); }
            Event::PointerGone => { o.u8(9); }
            Event::Zoom(z) => { o.u8(10).f32(*z); }
            Event::Ime(ImeEvent::Preedit { text, active_range_chars }) => { o.u8(11).text(text).maybe(active_range_chars.clone(), |o, r| { o.u32(r.start as u32).u32(r.end as u32); }); }
            Event::Ime(ImeEvent::Commit(t)) => { o.u8(12).text(t); }
            Event::Ime(ImeEvent::DeleteSurrounding { before_chars, after_chars }) => { o.u8(13).u32(*before_chars as u32).u32(*after_chars as u32); }
            Event::Touch { device_id, id, phase, pos, force } => { o.u8(14).u64(device_id.0).u64(id.0).u8(place(&PHASES, phase)).f32(pos.x).f32(pos.y).maybe(*force, |o, f| { o.f32(f); }); }
            Event::MouseWheel { unit, delta, phase, source, modifiers } => { o.u8(15).u8(place(&UNITS, unit)).f32(delta.x).f32(delta.y).u8(place(&PHASES, phase)).u8(place(&SOURCES, source)).u8(held(*modifiers)); }
            Event::WindowFocused(on) => { o.u8(16).yes(*on); }
            Event::MiddleClickPaste { pos, text } => { o.u8(17).f32(pos.x).f32(pos.y).text(text); }
            _ => return false,
        }
        true
    }

    /// What the window heard, written.
    pub fn given(g: &Given) -> Vec<u8> {
        let (raw, now) = (&g.raw, Instant::now());
        let (bars, dark, android) = crate::system::told();
        let mut o = Out::new();
        o.yes(g.seen).yes(g.may_stay).maybe(qbix_core::clock::held(), |o, at| { o.u64(at); });
        for b in bars { o.u32(b); }
        o.u8(dark).yes(android);
        o.maybe(raw.viewports.get(&ViewportId::ROOT).and_then(|v| v.native_pixels_per_point), |o, p| { o.f32(p); });
        o.maybe(raw.screen_rect, put_rect).maybe(raw.max_texture_side, |o, n| { o.u32(n as u32); }).maybe(raw.time, |o, t| { o.f64(t); });
        o.f32(raw.predicted_dt).yes(raw.focused).maybe(raw.system_theme, |o, t| { o.yes(t == Theme::Dark); });
        // Those that the app never hears are left out, each of the others with how long ago it came, if that is known.
        let (mut events, mut n) = (Out::new(), 0u32);
        for (i, e) in raw.events.iter().enumerate() {
            let before = events.0.len();
            events.u64(g.came.get(i).map_or(NEVER, |at| now.saturating_duration_since(*at).as_nanos() as u64));
            if put_event(&mut events, e) { n += 1 } else { events.0.truncate(before) }
        }
        o.u32(n).0.extend(events.done());
        o.done()
    }

    /// What to draw of a frame: `engine::Made` as the host has it, who asked for a picture told by their number.
    pub struct Drawn {
        pub pixels_per_point: f32,
        /// Whether the screen stays as it is; the triangles are then those before.
        pub stays: bool,
        pub textures: TexturesDelta,
        pub platform: PlatformOutput,
        pub next: Option<Duration>,
        pub pictures: Vec<u32>,
    }

    /// The triangles of a frame, their room kept for the next one's.
    pub type Layer = Vec<ClippedPrimitive>;

    fn copied<T: Copy>(from: &[u8], to: &mut Vec<T>) -> Option<()> {
        let n = from.len() / size_of::<T>();
        to.clear();
        to.reserve(n);
        // SAFETY: `from` holds `n` of them, `to` has room for as many; both `u32` and `Vertex` (four floats and a colour)
        // are made of any bytes.
        unsafe {
            std::ptr::copy_nonoverlapping(from.as_ptr(), to.as_mut_ptr().cast::<u8>(), n * size_of::<T>());
            to.set_len(n);
        }
        Some(())
    }

    /// Reads what to draw, its triangles into `layer`; `at` gives the app's memory. None if it is not a frame.
    pub fn drawn<'a>(bytes: &[u8], at: impl Fn(u32, usize) -> Option<&'a [u8]>, layer: &mut Layer) -> Option<Drawn> {
        let mut r = In(bytes);
        let pixels_per_point = r.f32()?;
        let next = r.maybe(In::u64)?.map(Duration::from_nanos);
        let mut platform = PlatformOutput { cursor_icon: *CursorIcon::ALL.get(r.u8()? as usize)?, ..Default::default() };
        for _ in 0..r.u32()? {
            platform.commands.push(match r.u8()? {
                0 => OutputCommand::CopyText(r.text()?.into()),
                1 => OutputCommand::OpenUrl(OpenUrl::new_tab(r.text()?)),
                _ => OutputCommand::TextSelectionSettled(r.text()?.into()),
            });
        }
        platform.ime = r.maybe(|r| Some(IMEOutput { purpose: pick(&PURPOSES, r)?, rect: rect(r)?, cursor_rect: rect(r)?, should_interrupt_composition: r.yes()? }))?;
        let mut pictures = vec![];
        for _ in 0..r.u32()? { pictures.push(r.u32()?) }
        let mut textures = TexturesDelta::default();
        let mut read = || {
            for _ in 0..r.u32()? {
                let id = texture(&mut r)?;
                let options = TextureOptions { magnification: pick(&FILTERS, &mut r)?, minification: pick(&FILTERS, &mut r)?, wrap_mode: pick(&WRAPS, &mut r)?, mipmap_mode: r.maybe(|r| pick(&FILTERS, r))? };
                let pos = r.maybe(|r| Some([r.u32()? as usize, r.u32()? as usize]))?;
                let (w, h, from) = (r.u32()? as usize, r.u32()? as usize, r.u32()?);
                let mut pixels = vec![];
                copied(at(from, w.checked_mul(h)?.checked_mul(4)?)?, &mut pixels)?;
                textures.set.entry(id).or_default().push(ImageDelta { image: ImageData::Color(Arc::new(ColorImage::new([w, h], pixels))), options, pos });
            }
            for _ in 0..r.u32()? { textures.free(texture(&mut r)?) }
            let stays = r.yes()?;
            if stays { return Some(stays) }
            let n = r.u32()? as usize;
            layer.truncate(n);
            for i in 0..n {
                let (clip_rect, texture_id) = (rect(&mut r)?, texture(&mut r)?);
                let (indices, indices_n, vertices, vertices_n) = (r.u32()?, r.u32()? as usize, r.u32()?, r.u32()? as usize);
                if i == layer.len() { layer.push(ClippedPrimitive { clip_rect, primitive: Primitive::Mesh(Mesh::default()) }) }
                let ClippedPrimitive { clip_rect: clip, primitive: Primitive::Mesh(mesh) } = &mut layer[i] else { return None };
                (*clip, mesh.texture_id) = (clip_rect, texture_id);
                copied(at(indices, indices_n.checked_mul(4)?)?, &mut mesh.indices)?;
                copied(at(vertices, vertices_n.checked_mul(size_of::<Vertex>())?)?, &mut mesh.vertices)?;
            }
            Some(stays)
        };
        match read() {
            Some(stays) => Some(Drawn { pixels_per_point, stays, textures, platform, next, pictures }),
            None => {
                textures.clear();
                None
            }
        }
    }
}

/// What the app does: reads what the window heard, writes what to draw.
#[cfg(any(test, target_family = "wasm"))]
mod app {
    use super::*;
    use crate::engine::{Given, Made};
    use egui::epaint::{ImageData, Primitive, Vertex};
    use egui::{CursorIcon, Key, OutputCommand, RawInput, TouchDeviceId, TouchId, Vec2, ViewportId};
    use std::time::{Duration, Instant};

    // What the host copies from here: four floats and a colour.
    const _: () = assert!(size_of::<Vertex>() == 20 && std::mem::offset_of!(Vertex, uv) == 8 && std::mem::offset_of!(Vertex, color) == 16);

    fn event(r: &mut In) -> Option<Event> {
        Some(match r.u8()? {
            0 => Event::Copy,
            1 => Event::Cut,
            2 => Event::Paste(r.text()?.into()),
            3 => Event::Text(r.text()?.into()),
            4 => Event::Key { key: Key::from_name(r.text()?)?, physical_key: r.maybe(|r| r.text().map(Key::from_name))?.flatten(), pressed: r.yes()?, repeat: r.yes()?, modifiers: modifiers(r.u8()?) },
            5 => Event::ModifiersChanged(modifiers(r.u8()?)),
            6 => Event::PointerMoved(point(r)?),
            7 => Event::MouseMoved(Vec2::new(r.f32()?, r.f32()?)),
            8 => Event::PointerButton { pos: point(r)?, button: pick(&BUTTONS, r)?, pressed: r.yes()?, modifiers: modifiers(r.u8()?) },
            9 => Event::PointerGone,
            10 => Event::Zoom(r.f32()?),
            11 => Event::Ime(ImeEvent::Preedit { text: r.text()?.into(), active_range_chars: r.maybe(|r| Some(r.u32()? as usize..r.u32()? as usize))? }),
            12 => Event::Ime(ImeEvent::Commit(r.text()?.into())),
            13 => Event::Ime(ImeEvent::DeleteSurrounding { before_chars: r.u32()? as usize, after_chars: r.u32()? as usize }),
            14 => Event::Touch { device_id: TouchDeviceId(r.u64()?), id: TouchId(r.u64()?), phase: pick(&PHASES, r)?, pos: point(r)?, force: r.maybe(In::f32)? },
            15 => Event::MouseWheel { unit: pick(&UNITS, r)?, delta: Vec2::new(r.f32()?, r.f32()?), phase: pick(&PHASES, r)?, source: pick(&SOURCES, r)?, modifiers: modifiers(r.u8()?) },
            16 => Event::WindowFocused(r.yes()?),
            17 => Event::MiddleClickPaste { pos: point(r)?, text: r.text()?.into() },
            _ => return None,
        })
    }

    /// Reads what the window heard; None if it is not that.
    pub fn received(bytes: &[u8]) -> Option<Given> {
        let mut r = In(bytes);
        let (seen, may_stay) = (r.yes()?, r.yes()?);
        if let Some(at) = r.maybe(In::u64)? { qbix_core::clock::hold_at(at) }
        let bars = [r.u32()?, r.u32()?, r.u32()?, r.u32()?];
        crate::system::hear(bars, r.u8()?, r.yes()?);
        let mut raw = RawInput::default();
        raw.viewports.entry(ViewportId::ROOT).or_default().native_pixels_per_point = r.maybe(In::f32)?;
        raw.screen_rect = r.maybe(rect)?;
        raw.max_texture_side = r.maybe(In::u32)?.map(|n| n as usize);
        raw.time = r.maybe(In::f64)?;
        (raw.predicted_dt, raw.focused) = (r.f32()?, r.yes()?);
        raw.system_theme = r.maybe(In::yes)?.map(|dark| if dark { Theme::Dark } else { Theme::Light });
        let (now, mut came) = (Instant::now(), vec![]);
        for _ in 0..r.u32()? {
            let ago = r.u64()?;
            raw.events.push(event(&mut r)?);
            if ago != NEVER { came.push(now.checked_sub(Duration::from_nanos(ago)).unwrap_or(now)) }
        }
        Some(Given { raw, came, seen, may_stay })
    }

    fn at<T>(v: &[T]) -> u32 { v.as_ptr() as usize as u32 }

    /// What to draw of a frame, written: where its triangles and its pictures are, which have to stay there until the next.
    /// Those who asked for a picture of the window are the numbers from `asked` on.
    pub fn made(m: &Made, asked: u32) -> Vec<u8> {
        let mut o = Out::new();
        o.f32(m.pixels_per_point).maybe(m.next, |o, d| { o.u64(d.as_nanos().min(u64::MAX as u128) as u64); }).u8(place(&CursorIcon::ALL, &m.platform.cursor_icon));
        let said: Vec<(u8, &str)> = m.platform.commands.iter().filter_map(|c| match c {
            OutputCommand::CopyText(t) => Some((0, t.as_str())),
            OutputCommand::OpenUrl(u) => Some((1, u.url.as_str())),
            OutputCommand::TextSelectionSettled(t) => Some((2, t.as_str())),
            OutputCommand::CopyImage(_) => None,
        }).collect();
        o.u32(said.len() as u32);
        for (what, text) in said { o.u8(what).text(text); }
        o.maybe(m.platform.ime, |o, i| {
            put_rect(o.u8(place(&PURPOSES, &i.purpose)), i.rect);
            put_rect(o, i.cursor_rect);
            o.yes(i.should_interrupt_composition);
        });
        o.u32(m.pictures.len() as u32);
        for i in 0..m.pictures.len() as u32 { o.u32(asked + i); }
        o.u32(m.textures.set.values().map(|d| d.len() as u32).sum());
        for (id, delta) in m.textures.set.iter().flat_map(|(id, all)| all.iter().map(move |d| (id, d))) {
            let ImageData::Color(image) = &delta.image;
            put_texture(&mut o, *id);
            o.u8(place(&FILTERS, &delta.options.magnification)).u8(place(&FILTERS, &delta.options.minification)).u8(place(&WRAPS, &delta.options.wrap_mode)).maybe(delta.options.mipmap_mode, |o, f| { o.u8(place(&FILTERS, &f)); });
            o.maybe(delta.pos, |o, [x, y]| { o.u32(x as u32).u32(y as u32); });
            o.u32(image.width() as u32).u32(image.height() as u32).u32(at(image.pixels()));
        }
        o.u32(m.textures.free.len() as u32);
        for id in &m.textures.free { put_texture(&mut o, *id) }
        o.yes(m.triangles.is_none());
        if let Some(all) = &m.triangles {
            let meshes = || all.iter().filter_map(|p| if let Primitive::Mesh(mesh) = &p.primitive { Some((p.clip_rect, mesh)) } else { None });
            o.u32(meshes().count() as u32);
            for (clip, mesh) in meshes() {
                put_rect(&mut o, clip);
                put_texture(&mut o, mesh.texture_id);
                o.u32(at(&mesh.indices)).u32(mesh.indices.len() as u32).u32(at(&mesh.vertices)).u32(mesh.vertices.len() as u32);
            }
        }
        o.done()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::engine::{Given, Made};
    use egui::epaint::textures::TextureOptions;
    use egui::epaint::{ClippedPrimitive, ColorImage, ImageData, ImageDelta, Mesh, Primitive};
    use egui::{Key, RawInput, TouchDeviceId, TouchId, pos2, vec2};
    use std::time::{Duration, Instant};

    #[test]
    fn what_the_window_heard_reaches_the_app() {
        let now = Instant::now();
        let m = Modifiers { ctrl: true, command: true, ..Default::default() };
        let events = vec![
            Event::Key { key: Key::Space, physical_key: Some(Key::Space), pressed: true, repeat: false, modifiers: m },
            Event::Key { key: Key::BrowserBack, physical_key: None, pressed: false, repeat: true, modifiers: Modifiers::NONE },
            Event::Text("é".into()),
            Event::Touch { device_id: TouchDeviceId(3), id: TouchId(9), phase: TouchPhase::Cancel, pos: pos2(1.0, 2.0), force: Some(0.5) },
            Event::PointerButton { pos: pos2(3.0, 4.0), button: PointerButton::Secondary, pressed: true, modifiers: m },
            Event::MouseWheel { unit: MouseWheelUnit::Line, delta: vec2(0.0, -3.0), phase: TouchPhase::Move, source: MouseWheelSource::Trackpad, modifiers: m },
            Event::Ime(ImeEvent::Preedit { text: "ka".into(), active_range_chars: Some(0..2) }),
            Event::Ime(ImeEvent::Commit("か".into())),
            Event::WindowFocused(false),
            Event::PointerGone,
        ];
        let mut raw = RawInput { screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(392.0, 844.0))), time: Some(1.25), max_texture_side: Some(4096), system_theme: Some(Theme::Dark), focused: false, events: events.clone(), ..Default::default() };
        // One that the app never hears, among the others: each keeps its own time.
        raw.events.insert(1, Event::Rotate(1.0));
        raw.viewports.entry(egui::ViewportId::ROOT).or_default().native_pixels_per_point = Some(2.75);
        let came = (0..raw.events.len()).map(|i| now - Duration::from_millis(i as u64 * 10)).collect();
        let read = received(&given(&Given { raw: raw.clone(), came, seen: true, may_stay: false })).unwrap();
        assert_eq!(read.raw.events, events);
        assert_eq!((read.raw.screen_rect, read.raw.time, read.raw.max_texture_side, read.raw.system_theme, read.raw.focused), (raw.screen_rect, raw.time, raw.max_texture_side, raw.system_theme, false));
        assert_eq!(read.raw.viewports[&egui::ViewportId::ROOT].native_pixels_per_point, Some(2.75));
        assert_eq!((read.seen, read.may_stay, read.came.len()), (true, false, events.len()));
        let gap = read.came[0].duration_since(read.came[1]);
        assert!(gap.abs_diff(Duration::from_millis(20)) < Duration::from_millis(1), "{gap:?}");
        assert!(received(&[1, 0, 0]).is_none());
    }

    #[test]
    fn every_key_has_a_name_that_finds_it() { for k in Key::ALL { assert_eq!(Key::from_name(k.name()), Some(*k)) } }

    /// The memory is this process's own, its addresses cut to the 32 bits an app has: found again from a base near them.
    #[test]
    fn what_to_draw_reaches_the_host() {
        let mut mesh = Mesh::default();
        mesh.colored_vertex(pos2(1.0, 2.0), egui::Color32::RED);
        mesh.colored_vertex(pos2(3.0, 4.0), egui::Color32::BLUE);
        mesh.colored_vertex(pos2(5.0, 6.0), egui::Color32::GREEN);
        mesh.add_triangle(0, 1, 2);
        mesh.texture_id = TextureId::User(4);
        let clip = Rect::from_min_max(pos2(0.0, 1.0), pos2(9.0, 8.0));
        let mut m = Made { pixels_per_point: 2.0, triangles: Some(vec![ClippedPrimitive { clip_rect: clip, primitive: Primitive::Mesh(mesh.clone()) }]), textures: Default::default(), platform: Default::default(), next: Some(Duration::from_millis(7)), pictures: vec![egui::ScreenshotCallback::new(|_| {})] };
        m.platform.cursor_icon = egui::CursorIcon::Text;
        m.platform.commands = vec![egui::OutputCommand::CopyText("R U R'".into()), egui::OutputCommand::OpenUrl(egui::OpenUrl::new_tab("https://a.b"))];
        let image = ColorImage::new([2, 1], vec![egui::Color32::RED, egui::Color32::TRANSPARENT]);
        m.textures.push(TextureId::Managed(0), ImageDelta::partial([5, 6], image.clone(), TextureOptions::NEAREST));
        m.textures.free(TextureId::Managed(8));
        let bytes = made(&m, 40);
        let ImageData::Color(kept) = &m.textures.set[&TextureId::Managed(0)][0].image;
        let Primitive::Mesh(own) = &m.triangles.as_ref().unwrap()[0].primitive else { unreachable!() };
        let known = [kept.pixels().as_ptr() as usize, own.indices.as_ptr() as usize, own.vertices.as_ptr() as usize];
        // SAFETY: only the three places written are asked for, each alive and as long as it is read.
        let at = |p: u32, n: usize| known.iter().find(|k| **k as u32 == p).map(|k| unsafe { std::slice::from_raw_parts(*k as *const u8, n) });
        let mut layer = vec![];
        let mut d = drawn(&bytes, at, &mut layer).unwrap();
        assert_eq!((d.pixels_per_point, d.stays, d.next, &d.pictures[..]), (2.0, false, m.next, &[40][..]));
        assert_eq!((d.platform.cursor_icon, &d.platform.commands), (m.platform.cursor_icon, &m.platform.commands));
        let Primitive::Mesh(read) = &layer[0].primitive else { unreachable!() };
        assert_eq!((layer.len(), layer[0].clip_rect, read), (1, clip, &mesh));
        assert_eq!(d.textures, m.textures);
        // A frame cut short is none, one that stays leaves the triangles.
        assert!(drawn(&bytes[..bytes.len() - 1], at, &mut vec![]).is_none());
        d.textures.clear();
        m.textures.clear();
        m.triangles = None;
        assert!(drawn(&made(&m, 0), at, &mut layer).unwrap().stays && layer.len() == 1);
    }
}
