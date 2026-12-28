//! A training under way, on the timer's own board: the setup or the scramble at the top; the cube as large as the room under
//! it lets it be, in the middle of the window where it stands up, else beside the panel, its case and its solution under it;
//! the last tries' tabs over the panel, the last one with it; and on the panel the time, its averages, the line that judges
//! it. Held, all of it leaves but the time, as on the timer. What has no time to stop (a memo, a state planned) has the one
//! it took, as a case recognised.
use super::*;
use crate::board::{self, Asked, Rest, Row, Tool, VERDICT};

/// The least that is left around the cube, and between it and its words.
const ROUND: f32 = 20.0;

/// What a training shows of the try to make, and what it is asked there.
pub(super) struct Shows<'a> {
    /// The moves at the top; what draws the cube in the room it has.
    pub moves: Option<String>,
    pub picture: Option<Picture<'a>>,
    /// What tells one picture from another: a change of it takes the place of the one before.
    pub key: u64,
    /// Under the cube: its name, its solutions, each after what it is; how many lines of them the cube leaves room for.
    pub name: String,
    pub lines: Vec<(String, String)>,
    pub room: usize,
    /// The time that counts by itself, or the one it was; none, the panel tells a try.
    pub time: Option<String>,
    /// The round buttons of its line: its own, then what goes on.
    pub own: Vec<(Tool<'static>, Msg)>,
    pub next: (Tool<'static>, Msg),
    /// What to do, said until there is a try.
    pub hint: String,
}

impl Page {
    /// What is over a training, its top line, and under it: it has no navigation, its panel stands on the window's own foot.
    fn sides(ctx: &Ctx) -> (f32, f32) { if ctx.height < 480.0 { (56.0, 10.0) } else { (80.0, 16.0) } }

    /// The size of the cube the scrambles are of; none for a puzzle that is not one, whose tabs then have the cube's place.
    pub(super) fn cube(ctx: &Ctx) -> Option<usize> { qbix_core::puzzles::puzzle(&ctx.store.settings.context.puzzle).cube_size }

    /// Whether the moves of what is trained are given at the top.
    fn gives_moves(&self, ctx: &Ctx) -> bool {
        match self.acts(ctx) {
            Kind::Recognition => self.waits(ctx),
            Kind::Cases | Kind::Review => Self::setup_shown(ctx),
            _ => true,
        }
    }

    /// With a smart cube, a case to recognise is first set up on it: its time runs once it stands there, until it is solved.
    pub(super) fn smart(&self, ctx: &Ctx) -> bool { self.acts(ctx) == Kind::Recognition && Self::seconds(ctx) == 0 && ctx.smart.cube.is_some() }
    pub(super) fn waits(&self, ctx: &Ctx) -> bool { self.smart(ctx) && !self.armed && !self.revealed }

    /// Whether the time counts from when what is trained shows, rather than from a hold.
    pub(super) fn counts(&self, ctx: &Ctx) -> bool { matches!(self.acts(ctx), Kind::Recognition | Kind::Blind) || self.planned(ctx) }

    /// The page's measures: the timer's, with the tabs over the panel and the cube beside it.
    pub(super) fn board(&self, ctx: &Ctx) -> Rest {
        let average = self.acts(ctx) == Kind::Average;
        let puzzle = if average { ctx.store.settings.context.puzzle.as_str() } else { "333" };
        if board::upright(ctx) { return Rest::standing(ctx, board::is_long(puzzle), None) }
        let (low, pad, grown, room) = (board::low(ctx), block::pad(ctx.height < 480.0), board::grown(ctx), ctx.width - 2.0 * kit::margin());
        let (top, foot) = Self::sides(ctx);
        let over = if self.recap || !self.gives_moves(ctx) { 6.0 } else { board::over(ctx, puzzle) };
        let (aside, tall) = (board::side(ctx), ctx.height - top - foot - pad.y - over - self.lost.get());
        let wide = room - aside - block::gap();
        if average && Self::cube(ctx).is_none() {
            let (of, h) = board::share(tall + pad.y, if low { 46.0 } else { 70.0 * grown }, 2, None);
            return Rest::lying(ctx, tall.max(150.0), wide, Row { beside: true, of, size: vec2(aside, h), round: false });
        }
        if self.recap { return Rest::lying(ctx, tall.max(130.0), wide, Row { beside: false, of: 1, size: egui::Vec2::ZERO, round: false }) }
        let (of, w) = board::share(wide + 2.0 * pad.x, if low { 84.0 } else { 104.0 * grown }, 4, None);
        let tabs = Row { beside: false, of, size: vec2(w, if low { 40.0 } else { 56.0 * grown }), round: false };
        Rest::lying(ctx, (tall - tabs.over()).max(130.0), wide, tabs)
    }

    /// What the system's bars take of the window is not the panel's, in the `room` it has.
    pub(super) fn fit(&self, ctx: &Ctx, room: Rect, l: &Rest) {
        let (top, foot) = Self::sides(ctx);
        self.lost.set(if l.lies { (ctx.height - top - foot - block::pad(ctx.height < 480.0).y - room.height()).max(0.0).round() } else { 0.0 });
    }

    /// The panel under it: whole at rest, what a hold or a count has left of it, one with the tab of the try told.
    pub(super) fn block(&self, ctx: &Ctx) -> Block {
        let l = self.board(ctx);
        let left = self.fill.value.clamp(0.0, 1.0);
        let live = (self.left(ctx).is_some() || !self.fill.settled()).then_some(left);
        // Nothing is one with a panel that a count empties: it goes down under the tabs.
        let there = !self.recap && !(self.counts(ctx) && live.is_some());
        Block { live, tab: there.then(|| self.tabs.tab(&l.tabs, self.chrome())), aside: if l.lies { board::side(ctx) + block::gap() } else { 0.0 }, ..Block::tall(l.high) }
    }

    /// The line over a training, as the timer's: what leaves it, the one before, its name and how far it is, then how it
    /// shows its cases.
    pub(super) fn top_line(&self, ui: &mut Ui, ctx: &Ctx, name: String, ratio: Option<f32>, count: String, out: &mut Vec<Msg>) {
        let (room, a, size) = (ui.available_rect_before_wrap(), self.chrome(), 40.0);
        let line = Rect::from_min_size(room.min - vec2(0.0, if ctx.phone { 0.0 } else { 4.0 }), vec2(room.width(), size));
        ui.advance_cursor_after_rect(line.with_max_y(line.bottom() + if ctx.phone { 0.0 } else if ctx.height < 480.0 { 8.0 } else { 14.0 }));
        ui.spacing_mut().item_spacing.y = 0.0;
        if a < 0.02 { return }
        ui.scope(|ui| {
            ui.multiply_opacity(a);
            // Bare icons, themselves on the page's margins.
            let tool = |ui: &mut Ui, x: f32, glyph: char, colour: Color, on: bool| press(if on { Look::Tonal } else { Look::Ghost }, vec![Bit::Icon(glyph, 19.0, colour)]).padding(0.0, 0.0).id(("training-top", glyph)).show_at(ui, Rect::from_min_size(pos2(x, line.top()), vec2(size, size)));
            let (mut left, mut right) = (line.left() - 11.0, line.right());
            if tool(ui, left, icon::CLOSE, ink2(), false).clicked() { out.push(Msg::Stop) }
            left += size;
            if !self.recap && !self.past.is_empty() {
                if kit::hint(tool(ui, left, icon::BACK, ink2(), false), t("Back to the one before")).clicked() { out.push(Msg::Back) }
                left += size;
            }
            if !self.recap && matches!(self.acts(ctx), Kind::Cases | Kind::Review | Kind::Recognition) {
                right += 11.0 - size;
                if kit::hint(tool(ui, right, icon::SLIDERS, if self.menu_open { acc_ink() } else { ink3() }, self.menu_open), t("Settings")).clicked() { out.push(Msg::Menu(!self.menu_open)) }
                right -= 4.0;
            }
            left += 4.0;
            let count = crate::press::galley(ui, count, 14.0, 500, ink3(), f32::INFINITY);
            let (room, y) = ((right - left - count.size().x - 14.0).max(20.0), line.center().y);
            // A long name is written a little smaller before it is cut.
            let wide = crate::press::width(ui, &name, 17.0, 600);
            let name = crate::press::galley1(ui, name, 17.0 * (room / wide.max(1.0)).clamp(0.82, 1.0), 600, ink(), room);
            let from = left + name.size().x + 18.0;
            ui.painter().galley(pos2(left, y - name.size().y / 2.0), name, egui::Color32::WHITE);
            let end = right - count.size().x;
            ui.painter().galley(pos2(end, y - count.size().y / 2.0), count, egui::Color32::WHITE);
            let Some(ratio) = ratio else { return };
            // On a phone the bar is under them: beside, it would take the name's room.
            let (y, left, right) = if ctx.phone { (line.bottom() - 4.0, left, right) } else { (y, from, end - 18.0) };
            kit::place(ui, Rect::from_min_max(pos2(left, y - 2.0), pos2(right.max(left), y + 2.0)), Align::Min, |ui| kit::short_bar(ui, right - left, ratio, acc()));
        });
    }

    pub(super) fn stage(&self, ui: &mut Ui, ctx: &Ctx, out: &mut Vec<Msg>, mut s: Shows) {
        let room = kit::rest(ui);
        let (l, a, pad) = (self.board(ctx), self.chrome(), block::pad(ctx.height < 480.0));
        self.fit(ctx, room, &l);
        let (began, ended) = if self.counts(ctx) { (false, false) } else { kit::hold(ui, room, "module-pad") };
        if began { out.push(Msg::Press) }
        if ended { out.push(Msg::Release) }
        // The whole window is what is pressed: done, then the next one.
        let tapped = self.counts(ctx) && !self.planned(ctx) && ui.interact(room, egui::Id::unique("recog-pad"), egui::Sense::click()).clicked();
        if tapped { out.push(self.tapped()) }
        let edge = room.bottom() - l.high;
        self.risen.set((block::panel().height() / (l.high + pad.y)).clamp(0.0, 1.0));
        let jump = self.risen.get() < 0.1;
        let under = self.moves_at_top(ui, ctx, room, s.moves.as_deref(), a);

        let tries = self.history(ctx);
        let told = self.told(&tries);
        self.follow_tabs(ui, ctx, &tries, told, &l.tabs);
        // How much of the panel's own tab is out: as much is the one told with it.
        let tab = block::tab();
        let out_of = if l.tabs.beside { tab.width() / l.tabs.size.x } else { tab.height() / l.tabs.size.y }.clamp(0.0, 1.0);
        let counting = s.time.is_some() && self.took.is_none();
        let whose = (self.acts(ctx), self.current.clone());
        if a > 0.01 {
            let shown = swap(ui, "tabs", &whose, 0.0, false, |ui| ui.scope(|ui| self.tabs.draw(ui, block::panel().right(), edge, &l.tabs, "", a, out_of)).inner);
            if let Some(id) = shown { out.push(if counting && !self.planned(ctx) { self.tapped() } else { Msg::Show(id) }) }
        }
        let verdict = Rect::from_min_size(pos2(room.left(), room.bottom() - VERDICT), vec2(l.wide, VERDICT));
        let numbers = self.numbers(ctx, &tries, told);
        // The cube's room: between the moves and the tabs, or beside the panel, down to its foot.
        let over = edge - l.tabs.over();
        let beside = l.lies && !l.tabs.beside;
        let place = if beside { Rect::from_min_max(pos2(room.right() + pad.x - board::side(ctx), over), pos2(room.right() + pad.x, room.bottom() + pad.y)) } else { Rect::from_min_max(pos2(room.left(), under), pos2(room.right(), over)) };
        // Where the window stands up, the averages have the words' place until there are any. In a small one, that is beside
        // the cube: under it there would be no cube left.
        let words = !s.name.is_empty() || !s.lines.is_empty();
        let short = place.height() < 270.0 && (words || !l.lies);
        // The days before have long names.
        let some = if short && self.acts(ctx) == Kind::Average { 2 } else { 3 };
        let averages = (!l.lies && !words && !tries.is_empty()).then(|| {
            let rect = if short { Rect::from_center_size(pos2(room.right() - room.width() * 0.29, place.center().y), vec2(room.width() * 0.58, l.figures)) } else { Rect::from_min_max(pos2(room.left(), over - ROUND - l.figures), pos2(room.right(), over - ROUND)) };
            (rect, &numbers[..some])
        });
        if a > 0.01 && (beside || !l.lies) { ui.scope(|ui| {
            ui.multiply_opacity(a);
            // Beside the panel, down to its foot, past the page's own room.
            ui.set_clip_rect(ui.ctx().viewport_rect());
            self.shown_in(ui, place, beside, short, averages, &whose, &mut s)
        }); }

        let judged = told.map(|i| &tries[i]).filter(|t| !self.counts(ctx) && self.judges(ctx, t)).map(|t| t.id);
        let penalty = judged.and_then(|id| self.penalty(ctx, id));
        // Nothing is judged of what counts by itself, nor before a first try.
        let bare = self.counts(ctx) || tries.is_empty();
        let k = ((self.risen.get() - 0.55) / 0.45).clamp(0.0, 1.0) * a;
        if k > 0.01 && self.timer.phase != Phase::Running { on_block_if(true, || ui.scope(|ui| {
            ui.multiply_opacity(k);
            // Its buttons grow a little past the page's room as they are pressed.
            ui.set_clip_rect(verdict.expand(8.0).with_min_y(edge));
            // What a try is worth has its room before what else there is.
            let own: Vec<Tool> = if !l.lies && penalty.is_some() && room.width() < 340.0 { vec![] } else { s.own.iter().map(|o| o.0).collect() };
            let asked = if l.lies { kit::place(ui, verdict, Align::Min, |ui| board::verdict(ui, bare, penalty, &own, s.next.0, jump)).0 } else { board::judge(ui, verdict, penalty, &own, s.next.0, jump) };
            out.extend(match (asked, judged) {
                (Some(Asked::Next), _) => Some(s.next.1.clone()),
                (Some(Asked::Own(i)), _) => Some(s.own[i].1.clone()),
                (Some(Asked::Delete), Some(id)) => Some(Msg::Delete(id)),
                (Some(Asked::Penalty(p)), Some(id)) => Some(Msg::Penalty(id, p)),
                _ => None,
            });
            if !l.lies { return }
            let (rect, per) = l.averages(verdict, edge);
            // The best comes last.
            let mut four = numbers.clone();
            if self.acts(ctx) != Kind::Average { four.swap(2, 3) }
            swap(ui, "averages", &whose, 0.0, false, |ui| board::figures(ui, rect, &four, per, jump));
        })); }

        // The time: the one that runs or counts, else the one of the try told.
        let phase = self.timer.phase;
        let running = matches!(phase, Phase::Running | Phase::Holding | Phase::Ready);
        let digits = match (s.time, told) {
            _ if running => fmt_time(Some(self.timer.elapsed(self.now) as f64)),
            (Some(time), _) if self.picked.is_none() => time,
            (_, Some(i)) => tries[i].said.clone(),
            _ => "0.00".into(),
        };
        let f = self.focus.value.clamp(0.0, 1.0);
        let still = (!running && !counting).then_some(digits.clone());
        // Digits all as wide stand off the margin by what a thin first one leaves: not where the time is at rest.
        let inset = if counting { digits.get(..1).map_or(0.0, |d| (kit::digits_width_even(ui, d, l.big, 1.0) - kit::digits_width_even(ui, d, l.big, 0.0)) / 2.0) } else { 0.0 };
        let at = swap(ui, "digits", (&still, &whose), 0.0, running || self.cuts(), |ui| l.time(ui, room.with_min_x(room.left() - inset), edge, verdict, &digits, (f, if counting { 1.0 } else { f }, 1.0), running, || mix(mix(ink(), bad(), self.hold.value), ok(), self.ready.value)));
        // What is said of it: how far it is from the one before, or what to do until there is one.
        let (said, colour) = match (phase, told) {
            (Phase::Holding | Phase::Ready | Phase::Running, _) => (kit::pad_hint(ui, phase), ink3 as fn() -> Color),
            _ if counting => (if tries.is_empty() { s.hint.clone() } else { String::new() }, ink3 as fn() -> Color),
            (_, Some(i)) => self.worth(ctx, &tries, i),
            _ => (s.hint.clone(), ink3 as fn() -> Color),
        };
        let ((said, colour), k) = kit::relay(ui.ctx(), egui::Id::unique("training-said"), said.clone(), (said.clone(), colour), matches!(phase, Phase::Running | Phase::Ready) || self.risen.get() < 0.02);
        let tools = 52.0 * (s.own.len() + 1) as f32;
        let most = if phase == Phase::Running || f > 0.3 { room.width() } else if l.lies { l.wide - tools - if bare { 8.0 } else { 308.0 } } else { room.width() - tools - 8.0 - if penalty.is_some() { 180.0 } else { 0.0 } };
        l.say(ui, room, verdict, at, said, f, most, tries.is_empty().then_some(tools + 8.0), || fade(colour(), k));
        // The next one comes by itself, once this has run out.
        if self.acts(ctx) == Kind::Recognition && self.revealed && Self::seconds(ctx) > 0 {
            let left = 1.0 - (self.now - self.answered_at).as_secs_f32() / Self::pause(ctx).as_secs_f32().max(0.01);
            let line = Rect::from_min_size(pos2(room.left(), verdict.top() - 11.0), vec2(l.wide, 4.0));
            lying(ui, |ui| {
                crate::surface::fill(ui.painter(), line, 2.0, track());
                crate::surface::fill(ui.painter(), line.with_max_x(line.left() + (line.width() * left.clamp(0.0, 1.0)).max(4.0)), 2.0, ink());
            });
        }
        // A step's cube is turned by a drag, and the pad has nothing of what is pressed there: a tap on it goes on too. Only
        // one begun once the try was over: the press that stops it lands there as well.
        let id = egui::Id::unique("training-cube-tap");
        let (over_already, mut begun) = ui.data(|d| d.get_temp::<(bool, bool)>(id)).unwrap_or_default();
        let (pressed, clicked, at) = ui.input(|i| (i.pointer.any_pressed(), i.pointer.any_click(), i.pointer.interact_pos()));
        if pressed { begun = over_already && !began && !tapped && at.is_some_and(|p| place.contains(p) && ui.ctx().layer_id_at(p) == Some(ui.layer_id())) }
        if clicked && std::mem::take(&mut begun) { out.push(Msg::Press) }
        ui.data_mut(|d| d.insert_temp(id, (matches!(self.acts(ctx), Kind::Steps | Kind::Average) && self.goes_on(), begun)));
    }

    /// What a press anywhere does where nothing is held for: done, then the next one.
    fn tapped(&self) -> Msg { if self.revealed { Msg::Next } else { Msg::Recognised } }

    fn penalty(&self, ctx: &Ctx, id: i64) -> Option<Penalty> { if self.acts(ctx) == Kind::Average { routine::today(&ctx.store).avg.get(id as usize).map(|x| x.1) } else { ctx.store.get(id).map(|s| s.penalty) } }

    /// The moves at the top of `room`, as the timer's scramble; answers where they end.
    fn moves_at_top(&self, ui: &mut Ui, ctx: &Ctx, room: Rect, moves: Option<&str>, a: f32) -> f32 {
        let from = room.top() + if ctx.phone { 10.0 } else { 6.0 };
        let moves = moves.unwrap_or_default();
        if moves.is_empty() { return from }
        // Where they are of a try, on as many lines as the timer's have over the panel.
        let tall = if board::upright(ctx) { ctx.height * 0.088 } else { board::over(ctx, "333") - 6.0 - block::pad(ctx.height < 480.0).y }.max(20.0);
        let words = kit::moves(ui, moves, board::moves_size(ctx, moves), vec2(room.width(), tall));
        let end = from + words.size().y;
        swap(ui, "scramble", moves, 0.0, false, |ui| ui.painter().galley_with_override_text_color(pos2(room.left(), from), words, fade(ink2(), a).into()));
        end
    }

    /// The cube in `place`, as large as it can be with `ROUND` around it, and its words under it, or beside it in a `short` one;
    /// the `averages` have their place until there are any.
    #[allow(clippy::too_many_arguments)]
    fn shown_in(&self, ui: &mut Ui, place: Rect, beside: bool, short: bool, averages: Option<(Rect, &[(String, String)])>, whose: &(Kind, Option<String>), s: &mut Shows) {
        let room = place.shrink2(vec2(if beside { ROUND } else { 0.0 }, ROUND));
        let wide = if short { room.width() * 0.56 } else { room.width() };
        let (name, one) = if beside && room.width() > 330.0 { (20.0, 26.0) } else if short { (16.0, 18.0) } else { (17.0, 20.0) };
        let mut words = vec![];
        if !s.name.is_empty() { words.push(centred(ui, &s.name, "", name, wide)) }
        for (what, line) in &s.lines { words.push(centred(ui, what, line, one, wide)) }
        let used = words.iter().map(|g| g.size().y + 4.0).sum::<f32>();
        let at = if short {
            let side = room.height().min(room.width() * 0.38);
            Rect::from_min_size(pos2(room.left(), room.center().y - side / 2.0), vec2(side, side))
        } else {
            // What it keeps for them has the room whether they are told or not, but in a low window: the cube does not move as
            // they are. The two in the middle of the room.
            let kept = used.max(if s.room > 0 && place.height() >= 270.0 { name * 1.3 + 4.0 + s.room as f32 * (one * 1.3 + 4.0) } else { 0.0 }).max(if beside { 0.0 } else { 50.0 });
            let side = room.width().min(room.height() - kept - ROUND).max(0.0);
            Rect::from_center_size(pos2(room.center().x, room.top() + (room.height() - ROUND - kept) / 2.0), vec2(side, side))
        };
        // A line more over it, or its words beside it: it goes there.
        let glide = |what: &str, v: f32| {
            let id = egui::Id::unique(("training-cube", what));
            if crate::turn::arrives() || self.chrome() < 0.05 { ui.data_mut(|d| { d.remove::<Spring>(id); }) }
            kit::glide(ui.ctx(), id, v, Some(v), Spring::dialog)
        };
        let at = Rect::from_center_size(pos2(glide("x", at.center().x), glide("y", at.center().y)), egui::Vec2::splat(glide("side", at.width()).max(0.0)));
        if at.width() > 40.0 && let Some(picture) = s.picture.take() {
            // Wider than it is tall, a cube has all of the height.
            let within = Rect::from_center_size(at.center(), vec2(if short { at.width() } else { room.width().min(at.width() * 1.1) }, at.height()));
            swap(ui, "picture", s.key, at.center().y, false, |ui| { kit::place(ui, within, Align::Center, |ui| picture(ui, within.size())); });
        }
        let (x, top) = if short { (room.right() - wide / 2.0, room.center().y - used / 2.0) } else { (room.center().x, at.bottom() + ROUND) };
        swap(ui, "words", (&s.name, &s.lines, averages.is_some().then_some(whose)), at.bottom(), false, |ui| {
            if let Some((rect, numbers)) = averages { return board::figures(ui, rect, numbers, numbers.len(), self.risen.get() < 0.1) }
            let mut y = top;
            for g in words {
                let next = y + g.size().y + 4.0;
                ui.painter().galley(pos2(x, y), g, egui::Color32::WHITE);
                y = next;
            }
        });
    }
}

/// A line of words in the middle of `width`, on as many as it takes, all about as long: `what` it is, fainter, then itself.
fn centred(ui: &Ui, what: &str, line: &str, size: f32, width: f32) -> std::sync::Arc<egui::Galley> {
    let lay = |width: f32| {
        let mut job = egui::text::LayoutJob::default();
        job.halign = Align::Center;
        job.wrap.max_width = width;
        let small = if line.is_empty() { size } else { size * 0.8 };
        let mut add = |text: &str, size: f32, colour: Color| job.append(text, 0.0, egui::TextFormat { font_id: egui::FontId::new(size, crate::theme::text(600)), color: colour.into(), line_height: Some(size * 1.3), valign: Align::Center, ..Default::default() });
        if !what.is_empty() { add(&if line.is_empty() { what.to_string() } else { format!("{what}\u{2002}") }, small, ink3()) }
        if !line.is_empty() { add(line, size, ink()) }
        ui.fonts_mut(|f| f.layout_job(job))
    };
    let whole = lay(width);
    let n = whole.rows.len();
    if n < 2 { return whole }
    let (mut fits, mut not) = (width, width / n as f32);
    while fits - not > 8.0 {
        let half = (fits + not) / 2.0;
        if lay(half).rows.len() == n { fits = half } else { not = half }
    }
    lay(fits)
}
