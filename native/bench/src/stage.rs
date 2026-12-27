//! The app on its clock, and what a script does to it.
use crate::film::Film;
use crate::gpu::Gpu;
use crate::twin::{Took, Twin};
use crate::{Options, allocated, fail};
use egui::{Event, Key, Modifiers, PointerButton, Pos2, Rect, Shape, TouchPhase, Vec2, ViewportId, pos2, vec2};
use std::time::{Duration, Instant};

/// A text shown: its words, where they are, what of them is seen.
struct Text {
    words: String,
    rect: Rect,
    seen: Rect,
    /// What is seen of its ink, without the room a font keeps over and under it.
    ink: Rect,
    size: f32,
    /// Cut with an ellipsis.
    elided: bool,
    /// A word cut in two by the end of a line.
    broken: bool,
    faint: bool,
    /// Its rank among what is painted, from the bottom.
    rank: usize,
}

/// What a frame took (ms), and made.
struct Cost {
    ui: f64,
    triangles: f64,
    hand: f64,
    card: f64,
    /// The whole frame of the app run as WebAssembly.
    wasm: Option<Took>,
    /// Of the interface, then of the triangles.
    instructions: [u64; 2],
    allocations: u64,
    allocated: u64,
    vertices: usize,
    shapes: usize,
    sent: usize,
}

pub struct Stage {
    app: qbix_ui::App,
    egui: egui::Context,
    gpu: Gpu,
    o: Options,
    now: f64,
    events: Vec<Event>,
    pointer: Pos2,
    texts: Vec<Text>,
    /// What hides all that is under it: its rank, its place.
    covers: Vec<(usize, Rect)>,
    /// Whether the app asked for another frame at once.
    restless: bool,
    primitives: Vec<egui::ClippedPrimitive>,
    film: Option<Film>,
    timed: Option<(String, Vec<Cost>)>,
    count: crate::count::Instructions,
    twin: Option<Twin>,
}

/// An icon by its name in the app's list.
fn icon(name: &str) -> Option<char> {
    let line = include_str!("../../ui/src/icon.rs").lines().find(|l| l.strip_prefix("pub const ").and_then(|l| l.split(':').next()) == Some(name))?;
    char::from_u32(u32::from_str_radix(line.split("\\u{").nth(1)?.split('}').next()?, 16).ok()?)
}

fn key(name: &str) -> Option<Key> {
    Some(match name {
        "space" => Key::Space,
        "escape" => Key::Escape,
        "enter" => Key::Enter,
        "back" => Key::BrowserBack,
        "backspace" => Key::Backspace,
        "up" => Key::ArrowUp,
        "down" => Key::ArrowDown,
        "left" => Key::ArrowLeft,
        "right" => Key::ArrowRight,
        "tab" => Key::Tab,
        n => Key::from_name(&n.to_uppercase())?,
    })
}

fn gather(shape: &Shape, clip: Rect, by: egui::emath::TSTransform, rank: usize, out: &mut Vec<Text>, covers: &mut Vec<(usize, Rect)>) {
    match shape {
        Shape::Vec(all) => all.iter().for_each(|s| gather(s, clip, by, rank, out, covers)),
        Shape::Rect(r) if r.fill.a() == 255 => covers.push((rank, (by * r.rect).intersect(clip))),
        Shape::Text(t) if !t.galley.text().trim().is_empty() => {
            let rect = by * t.galley.rect.translate(t.pos.to_vec2());
            // A text kept without its colour says it apart.
            let colour = t.override_text_color.or_else(|| t.galley.job.sections.first().map(|s| s.format.color)).filter(|c| *c != egui::Color32::PLACEHOLDER).unwrap_or(t.fallback_color);
            let faint = t.opacity_factor < 0.15 || colour.a() < 24;
            // A word goes on at the line under: neither ends there, at a space or a hyphen.
            let broken = t.galley.rows.windows(2).any(|r| !r[0].ends_with_newline && [r[0].glyphs.last(), r[1].glyphs.first()].iter().all(|g| g.is_some_and(|g| g.chr.is_alphanumeric())));
            let text = Text { words: t.galley.text().to_string(), rect, seen: rect.intersect(clip), ink: (by * t.galley.mesh_bounds.translate(t.pos.to_vec2())).intersect(clip), size: t.galley.job.sections.first().map_or(0.0, |s| s.format.font_id.size) * by.scaling, elided: t.galley.elided, broken, faint, rank };
            // A time is drawn a digit at a time: they are one text.
            if text.words.chars().count() == 1
                && let Some(last) = out.last_mut()
                && last.size == text.size
                && last.seen.y_range() == text.seen.y_range()
                && (text.rect.left() - last.rect.right()).abs() < text.size * 0.2
                && last.words.chars().all(|c| c.is_ascii_digit() || ".:+-".contains(c))
            {
                last.words += &text.words;
                last.rect |= text.rect;
                last.seen |= text.seen;
                last.ink |= text.ink;
                return;
            }
            out.push(text);
        }
        _ => {}
    }
}

impl Stage {
    pub fn new(o: Options, twin: Option<Twin>) -> Self {
        qbix_core::clock::hold();
        let begun = Instant::now();
        let app = qbix_ui::App::new();
        let opened = begun.elapsed().as_secs_f64() * 1000.0;
        let gpu = Gpu::new();
        println!("app opened in {opened:.1} ms · {} · {}x{} {}", gpu.name(), o.size.x, o.size.y, if o.touch { "touched" } else { "pointed at" });
        Self { app, egui: egui::Context::default(), gpu, o, now: 0.0, events: vec![], pointer: Pos2::ZERO, texts: vec![], covers: vec![], restless: true, primitives: vec![], film: None, timed: None, count: crate::count::Instructions::new(), twin }
    }

    fn pixels(&self) -> [u32; 2] { [(self.o.size.x * self.o.scale).round() as u32, (self.o.size.y * self.o.scale).round() as u32] }

    fn frame(&mut self) {
        let dt = 1.0 / self.o.fps;
        qbix_core::clock::advance(Duration::from_secs_f32(dt));
        self.now += dt as f64;
        let mut raw = egui::RawInput { time: Some(self.now), predicted_dt: dt, focused: true, max_texture_side: Some(4096), screen_rect: Some(Rect::from_min_size(Pos2::ZERO, self.o.size)), events: std::mem::take(&mut self.events), ..Default::default() };
        raw.viewports.entry(ViewportId::ROOT).or_default().native_pixels_per_point = Some(self.o.scale);
        let heard = self.twin.as_ref().map(|_| raw.clone());
        let (before, ran) = (allocated(), self.count.read());
        let begun = Instant::now();
        let app = &mut self.app;
        let mut full = self.egui.run_ui(raw, |ui| app.ui(ui));
        let ui = begun.elapsed().as_secs_f64() * 1000.0;
        let mut instructions = [self.count.read() - ran, 0];
        self.texts.clear();
        self.covers.clear();
        let shapes = full.shapes.len();
        for (i, s) in full.shapes.iter().enumerate() { gather(&s.shape, s.clip_rect, s.transform_after_tessellation, i, &mut self.texts, &mut self.covers) }
        self.restless = full.viewport_output.get(&ViewportId::ROOT).is_some_and(|v| v.repaint_delay.is_zero());
        let (begun, ran) = (Instant::now(), self.count.read());
        self.primitives = self.egui.tessellate(full.shapes, full.pixels_per_point);
        let triangles = begun.elapsed().as_secs_f64() * 1000.0;
        instructions[1] = self.count.read() - ran;
        let after = allocated();
        let sent = self.gpu.textures(&mut full.textures_delta);
        let wasm = self.twin.as_mut().zip(heard).map(|(t, raw)| t.frame(raw, &self.primitives, &self.count));
        if self.timed.is_some() || self.film.is_some() {
            let [hand, card] = self.gpu.draw(&self.primitives, self.pixels(), self.o.scale);
            let vertices = self.primitives.iter().map(|p| if let egui::epaint::Primitive::Mesh(m) = &p.primitive { m.vertices.len() } else { 0 }).sum();
            if let Some((_, costs)) = &mut self.timed { costs.push(Cost { ui, triangles, hand, card, wasm, instructions, allocations: after.0 - before.0, allocated: after.1 - before.1, vertices, shapes, sent }) }
        }
        if self.film.is_some() {
            let picture = self.gpu.picture();
            if let Some(f) = &mut self.film { f.frame(dt, picture) }
        }
    }

    fn run(&mut self, seconds: f32) { for _ in 0..(seconds * self.o.fps).round().max(1.0) as u32 { self.frame() } }

    /// Frames until the app asks for none, a few in a row: what it waits for from its threads may still come.
    fn settle(&mut self) {
        let mut still = 0;
        // Long enough for notes of the app, five seconds each, one after the other.
        for _ in 0..(20.0 * self.o.fps) as u32 {
            self.frame();
            still = if self.restless { 0 } else { still + 1 };
            if !self.restless { std::thread::sleep(Duration::from_millis(3)) }
            if still > 12 { return }
        }
        let mut by: Vec<String> = self.egui.repaint_causes().iter().map(|c| format!("{}:{}", c.file.rsplit('/').next().unwrap_or(""), c.line)).collect();
        by.sort();
        by.dedup();
        println!("settle: still asking for frames after 20 s, from {}", by.join(", "));
    }

    /// Up to `most` real seconds, until nothing has come for a while.
    fn net(&mut self, most: f32) {
        let (begun, mut quiet) = (Instant::now(), Instant::now());
        while begun.elapsed().as_secs_f32() < most && quiet.elapsed().as_secs_f32() < 0.5 {
            self.frame();
            if self.restless { quiet = Instant::now() }
            std::thread::sleep(Duration::from_millis(5));
        }
    }

    /// Where a script's words point: a place, an icon, a text shown.
    fn place(&self, what: &str) -> Result<Pos2, String> {
        if let Some((x, y)) = what.split_once(',')
            && let (Ok(x), Ok(y)) = (x.trim().parse(), y.trim().parse())
        {
            return Ok(pos2(x, y));
        }
        let (nth, what) = what.split_once(':').and_then(|(n, w)| Some((n.parse::<usize>().ok()?, w))).unwrap_or((1, what));
        let words = match what.strip_prefix('@') { Some(name) => icon(name).ok_or(format!("no icon {name}"))?.to_string(), None => what.to_string() };
        let shown = |t: &&Text| t.seen.is_positive() && t.seen.contains(t.rect.center()) && !t.faint;
        // Said in English, it is looked for as the interface says it too; the whole of a text rather than a part.
        let own = qbix_core::i18n::t(&words);
        let of = |w: &str, whole: bool| self.texts.iter().filter(shown).filter(|t| if whole { t.words.trim() == w } else { t.words.contains(w) }).collect::<Vec<&Text>>();
        let found = [(&words, true), (&own, true), (&words, false), (&own, false)].into_iter().map(|(w, whole)| of(w, whole)).find(|f| f.len() >= nth).unwrap_or_default();
        found.get(nth - 1).map(|t| t.rect.center()).ok_or_else(|| format!("\"{what}\" is not shown (texts: {})", self.texts.iter().filter(shown).map(|t| t.words.as_str()).take(60).collect::<Vec<_>>().join(" | ")))
    }

    fn touch(&mut self, at: Pos2, phase: TouchPhase) {
        self.pointer = at;
        if self.o.touch { self.events.push(Event::Touch { device_id: egui::TouchDeviceId(0), id: egui::TouchId(0), phase, pos: at, force: None }) }
        if phase != TouchPhase::End { self.events.push(Event::PointerMoved(at)) }
        if phase != TouchPhase::Move { self.events.push(Event::PointerButton { pos: at, button: PointerButton::Primary, pressed: phase == TouchPhase::Start, modifiers: Modifiers::NONE }) }
        if phase == TouchPhase::End && self.o.touch { self.events.push(Event::PointerGone) }
    }

    fn key(&mut self, name: &str, pressed: bool) -> Result<(), String> {
        let (modifiers, name) = name.strip_prefix("ctrl+").map_or((Modifiers::NONE, name), |n| (Modifiers::COMMAND | Modifiers::CTRL, n));
        self.events.push(Event::Key { key: key(name).ok_or(format!("no key {name}"))?, physical_key: None, pressed, repeat: false, modifiers });
        Ok(())
    }

    /// The window as it is, at the scale asked.
    fn shot(&mut self) -> image::RgbaImage {
        self.gpu.draw(&self.primitives, self.pixels(), self.o.scale);
        self.gpu.picture()
    }

    pub fn play(&mut self, script: &str) -> Result<(), String> {
        self.settle();
        for step in script.split([';', '\n']).map(str::trim).filter(|s| !s.is_empty() && !s.starts_with('#')) {
            self.step(step).map_err(|e| format!("{step}: {e}"))?;
        }
        if let Some(t) = &self.twin { println!("{}", t.said()) }
        Ok(())
    }

    fn step(&mut self, step: &str) -> Result<(), String> {
        let (what, rest) = step.split_once(' ').unwrap_or((step, ""));
        let rest = rest.trim();
        let number = |s: &str, or: f32| s.parse().unwrap_or(or);
        match what {
            "settle" => self.settle(),
            "wait" => self.run(number(rest, 0.5)),
            "net" => self.net(number(rest, 2.0)),
            "tap" => {
                let at = self.place(rest)?;
                if !self.o.touch {
                    self.events.push(Event::PointerMoved(at));
                    self.frame();
                }
                self.touch(at, TouchPhase::Start);
                self.run(0.07);
                self.touch(at, TouchPhase::End);
                self.frame();
            }
            "down" => {
                let at = self.place(rest)?;
                self.touch(at, TouchPhase::Start);
                self.frame();
            }
            "up" => {
                self.touch(self.pointer, TouchPhase::End);
                self.frame();
            }
            "move" => {
                let at = self.place(rest)?;
                self.pointer = at;
                self.events.push(Event::PointerMoved(at));
                self.frame();
            }
            "gone" => {
                self.events.push(Event::PointerGone);
                self.frame();
            }
            "drag" => {
                let words: Vec<&str> = rest.split_whitespace().collect();
                let [from, to, time] = words[..] else { return Err("drag X Y seconds".into()) };
                let (from, to, n) = (self.place(from)?, self.place(to)?, (number(time, 0.25) * self.o.fps).round().max(1.0) as u32);
                self.touch(from, TouchPhase::Start);
                self.frame();
                for i in 1..=n {
                    self.touch(from + (to - from) * (i as f32 / n as f32), TouchPhase::Move);
                    self.frame();
                }
                self.touch(to, TouchPhase::End);
                self.frame();
            }
            "seek" => {
                let (at, text) = rest.split_once(' ').ok_or("seek X TEXT")?;
                for _ in 0..80 {
                    if self.place(text).is_ok() { break }
                    self.step(&format!("wheel {at} -60"))?;
                    self.settle();
                }
                self.place(text)?;
            }
            "wheel" => {
                let (at, by) = rest.rsplit_once(' ').ok_or("wheel X points")?;
                let (at, by) = (self.place(at)?, number(by, -240.0));
                self.events.push(Event::PointerMoved(at));
                self.frame();
                for i in 0..12 {
                    let phase = match i { 0 => TouchPhase::Start, 11 => TouchPhase::End, _ => TouchPhase::Move };
                    self.events.push(Event::MouseWheel { unit: egui::MouseWheelUnit::Point, delta: vec2(0.0, if i == 11 { 0.0 } else { by / 11.0 }), modifiers: Modifiers::NONE, phase, source: egui::MouseWheelSource::Unknown });
                    self.frame();
                }
            }
            "key" => {
                self.key(rest, true)?;
                self.run(0.05);
                self.key(rest, false)?;
                self.frame();
            }
            "hold" | "free" => {
                self.key(rest, what == "hold")?;
                self.frame();
            }
            "taken" => {
                // As egui-winit says it: the button is never let go of.
                self.events.push(Event::Touch { device_id: egui::TouchDeviceId(0), id: egui::TouchId(0), phase: TouchPhase::Cancel, pos: self.pointer, force: None });
                self.events.push(Event::PointerGone);
                self.frame();
            }
            "away" => {
                self.events.push(Event::WindowFocused(false));
                self.frame();
            }
            "type" => {
                self.events.push(Event::Text(rest.into()));
                self.frame();
            }
            "size" => {
                self.o.size = crate::pair(rest).unwrap_or(Vec2::new(1440.0, 900.0));
                self.frame();
            }
            "scale" => {
                self.o.scale = number(rest, 1.0);
                self.frame();
            }
            "blur" => {
                self.events.push(Event::WindowFocused(false));
                self.frame();
            }
            "shot" => {
                let path = self.o.out.join(format!("{rest}.png"));
                self.shot().save(&path).map_err(|e| e.to_string())?;
                println!("shot {}", path.display());
                let (size, scale) = (self.pixels(), self.o.scale);
                let own = self.gpu.picture();
                if let Some(t) = &mut self.twin {
                    let (path, picture) = (self.o.out.join(format!("{rest}-wasm.png")), t.picture(size, scale));
                    picture.save(&path).map_err(|e| e.to_string())?;
                    // A letter kept elsewhere in its picture may be told apart by a rounding.
                    let far = own.pixels().zip(picture.pixels()).filter(|(a, b)| a.0.iter().zip(b.0).any(|(a, b)| a.abs_diff(b) > 3)).count();
                    println!("shot {}: {far} pixels of {} are not the other's", path.display(), size[0] * size[1]);
                }
            }
            "film" => {
                let (name, every) = rest.split_once(' ').unwrap_or((rest, "0.05"));
                let mut film = Film::new(name.into(), number(every, 0.05));
                film.frame(0.0, self.shot());
                self.film = Some(film);
            }
            "cut" => {
                let film = self.film.take().ok_or("no film")?;
                let path = self.o.out.join(format!("{}.png", film.name));
                let (sheet, said) = film.cut();
                sheet.save(&path).map_err(|e| e.to_string())?;
                println!("film {}\n{said}", path.display());
            }
            "keep" => {
                std::fs::create_dir_all(rest).map_err(|e| e.to_string())?;
                self.app.flush().map_err(|e| e.to_string())?;
                let (from, to) = (qbix_core::store::default_dir(), std::path::Path::new(rest));
                std::fs::copy(from.join("qbix.json"), to.join("qbix.json")).map_err(|e| e.to_string())?;
                let _ = std::fs::copy(from.join("letters"), to.join("letters"));
                println!("kept {rest}");
            }
            "texts" => { self.read(None); }
            "check" => {
                if self.read(Some(rest)) { self.step(&format!("shot {rest}"))? }
            }
            "find" => println!("found {rest} at {:?}", self.place(rest)?),
            "time" => self.timed = Some((rest.into(), vec![])),
            "end" => {
                let (name, costs) = self.timed.take().ok_or("nothing timed")?;
                report(&name, &costs);
            }
            "memory" => {
                let of = |what: &str| std::fs::read_to_string("/proc/self/status").ok()?.lines().find(|l| l.starts_with(what))?.split_whitespace().nth(1)?.parse::<f64>().ok();
                println!("memory: {:.1} MB, {:.1} at most", of("RssAnon").unwrap_or(0.0) / 1024.0, of("VmHWM").unwrap_or(0.0) / 1024.0);
            }
            "idle" => {
                let n = (number(rest, 3.0) * self.o.fps) as u32;
                let mut asked = 0;
                for _ in 0..n {
                    self.frame();
                    asked += self.restless as u32;
                }
                println!("idle: {asked} frames asked for out of {n}");
            }
            _ => fail(&format!("no step \"{what}\"")),
        }
        Ok(())
    }

    /// The texts shown, and what is wrong with them; or, for a check, those with something wrong alone. Whether some have.
    fn read(&self, check: Option<&str>) -> bool {
        let window = Rect::from_min_size(Pos2::ZERO, self.o.size);
        let hidden = |r: Rect, from: usize, to: usize| self.covers.iter().any(|c| c.0 > from && c.0 < to && c.1.contains_rect(r));
        let shown: Vec<&Text> = self.texts.iter().filter(|t| t.seen.is_positive() && !t.faint && t.seen.intersects(window) && !hidden(t.seen, t.rank, usize::MAX)).collect();
        let mut any = false;
        for (i, t) in shown.iter().enumerate() {
            let mut wrong = vec![];
            if t.elided { wrong.push("cut with an ellipsis".to_string()) }
            if t.broken { wrong.push("a word cut in two".to_string()) }
            if t.seen.width() < t.rect.width() - 1.5 { wrong.push(format!("{:.0} of its {:.0} points across seen", t.seen.width(), t.rect.width())) }
            if t.rect.left() < -0.5 || t.rect.right() > window.right() + 0.5 { wrong.push("out of the window".into()) }
            if t.size < 11.0 { wrong.push("very small".into()) }
            for u in &shown[..i] {
                let both = t.ink.intersect(u.ink);
                if both.is_positive() && t.words != u.words && both.area() > 0.1 * t.ink.area().min(u.ink.area()) && !hidden(both, u.rank, t.rank) { wrong.push(format!("over \"{}\"", u.words.chars().take(30).collect::<String>())) }
            }
            any |= !wrong.is_empty();
            if check.is_some() && wrong.is_empty() { continue }
            let words: String = t.words.chars().map(|c| if ('\u{e000}'..='\u{f8ff}').contains(&c) { '◈' } else if c == '\n' { ' ' } else { c }).take(90).collect();
            println!("{}{:5.0},{:<5.0} {:4.0}x{:<4.0} {:4.1}  {words}{}", check.map_or_else(String::new, |n| format!("{n}: ")), t.rect.left(), t.rect.top(), t.rect.width(), t.rect.height(), t.size, if wrong.is_empty() { String::new() } else { format!("   ⚠ {}", wrong.join(", ")) });
        }
        any
    }
}

fn report(name: &str, costs: &[Cost]) {
    if costs.is_empty() { return println!("time {name}: no frame") }
    let of = |f: &dyn Fn(&Cost) -> f64| {
        let mut v: Vec<f64> = costs.iter().map(f).collect();
        v.sort_by(f64::total_cmp);
        let at = |k: f64| v[((v.len() - 1) as f64 * k).round() as usize];
        format!("{:9.2} {:9.2} {:9.2}", at(0.5), at(0.95), at(1.0))
    };
    println!("time {name}: {} frames\n                          median       95 %      worst", costs.len());
    println!("  interface (ms)      {}", of(&|c| c.ui));
    println!("  triangles (ms)      {}", of(&|c| c.triangles));
    println!("  handed over (ms)    {}", of(&|c| c.hand));
    println!("  card (ms)           {}", of(&|c| c.card));
    if costs.iter().all(|c| c.wasm.is_some()) {
        println!("  as wasm, all (ms)   {}", of(&|c| c.wasm.as_ref().map_or(0.0, |w| w.ms)));
        println!("  compiled in, all    {}", of(&|c| c.ui + c.triangles));
        println!("  as wasm, instr. (k) {}", of(&|c| c.wasm.as_ref().map_or(0.0, |w| w.instructions as f64 / 1000.0)));
        println!("  compiled in, instr. {}", of(&|c| (c.instructions[0] + c.instructions[1]) as f64 / 1000.0));
    }
    println!("  instructions (k)    {}", of(&|c| c.instructions[0] as f64 / 1000.0));
    println!("  … for triangles     {}", of(&|c| c.instructions[1] as f64 / 1000.0));
    println!("  allocations         {}", of(&|c| c.allocations as f64));
    println!("  allocated (kB)      {}", of(&|c| c.allocated as f64 / 1024.0));
    println!("  vertices            {}", of(&|c| c.vertices as f64));
    println!("  shapes              {}", of(&|c| c.shapes as f64));
    println!("  textures sent (kB)  {}", of(&|c| c.sent as f64 / 1024.0));
}
