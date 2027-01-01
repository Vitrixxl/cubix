//! The cube drawn: in 3D (its cubies in perspective, a layer turning when the player plays a move) and seen from above
//! (a last-layer case, its top and the top row of each side). Stickers are coloured by the face they belong to, in the
//! cases' scheme (yellow on top, blue in front), and greyed where a case's stage does not look.
use crate::theme::Color;
use egui::epaint::{PathShape, PathStroke};
use egui::{Pos2 as Point, Rect, Shape, Stroke};
use qbix_core::cube::Cube;

const fn hex(rgb: u32) -> Color { Color::from_rgb8((rgb >> 16) as u8, (rgb >> 8) as u8, rgb as u8) }

/// The cases' scheme, by the face a sticker started on (U D F B R L): yellow top, blue front, red right. Full colours,
/// that stand out of every mix's ground.
pub const CASE: [Color; 6] = [hex(0xffd95c), hex(0xfff2ee), hex(0x5c93ff), hex(0x3ecf8e), hex(0xf2465f), hex(0xff8d2a)];
/// A scramble's scheme, white on top and green in front, as the WCA holds it.
pub const WCA: [Color; 6] = [CASE[1], CASE[0], CASE[3], CASE[2], CASE[4], CASE[5]];
/// The cube's body: the deep colour, deeper.
pub fn body() -> Color { crate::theme::deep(-0.45) }

/// The pieces a case shows (src/shared/cubeAppearance.ts's masks, the ones the catalogue uses).
#[derive(Clone, Copy, Debug, PartialEq, Hash)]
pub enum Mask {
    Full,
    Oll,
    Pll,
    Cmll,
    F2l,
    /// The first two layers' colours and the top's orientation.
    LastSlot,
}

impl Mask {
    pub fn for_stage(stage: &str) -> Self {
        match stage {
            "OLL" => Mask::Oll,
            "Last slot" => Mask::LastSlot,
            "PLL" | "ZBLL" | "OLLCP" | "COLL" => Mask::Pll,
            "CMLL" => Mask::Cmll,
            "F2L" => Mask::F2l,
            _ => Mask::Full,
        }
    }
    pub fn for_name(name: Option<&str>) -> Self {
        match name {
            Some("OLL") | Some("EO") => Mask::Oll,
            Some("PLL") => Mask::Pll,
            Some("CMLL") => Mask::Cmll,
            Some("F2L") => Mask::F2l,
            _ => Mask::Full,
        }
    }
}

/// Whether a stage's cases read best from above.
pub fn top_view(stage: &str) -> bool { matches!(stage, "OLL" | "PLL" | "ZBLL" | "OLLCP" | "COLL" | "CMLL" | "CLL" | "EG" | "ELL" | "TTLL" | "TCLL" | "PBL") }

/// What a mask needs to know of the piece a sticker is on.
#[derive(Clone, Copy, Default)]
pub struct Piece {
    /// A piece of the last layer: one of its stickers is the top's colour.
    last: bool,
    corner: bool,
    /// A piece of the middle slice: none of its stickers is the right's or the left's colour.
    slice: bool,
    /// What the case is about: a piece out of its place, or of the pair at the front right.
    subject: bool,
}

/// How much of a sticker's colour shows: all of it, some (a piece already done), none (one the stage does not look at,
/// and one it looks at even less): those take the deep colour's own hue, so that only what matters has one.
#[derive(Clone, Copy, PartialEq)]
enum Shows {
    Full,
    Faded,
    Hidden,
    Lost,
}

/// How a sticker of the face `face` shows under `mask`. A piece is hidden for what it is, wherever it sits (as the web
/// app's `stickerColors`): the pair a first-two-layers case inserts keeps its colours in the top layer, and the
/// last-layer pieces filling its slot stay hidden.
fn shows(mask: Mask, piece: Piece, face: u8) -> Shows {
    use Shows::*;
    let oriented = if face == 0 { Full } else { Hidden };
    match mask {
        Mask::Full => Full,
        Mask::Pll => if piece.last { Full } else { Lost },
        Mask::Oll => if piece.last { oriented } else { Lost },
        Mask::LastSlot => if piece.last { oriented } else if piece.subject { Full } else { Faded },
        Mask::F2l => if piece.last { Hidden } else if piece.subject { Full } else { Faded },
        Mask::Cmll => if piece.last { if piece.corner { Full } else { Hidden } } else if piece.slice { Lost } else { Full },
    }
}

fn colour(scheme: &[Color; 6], shows: Shows, face: u8) -> Color {
    let real = scheme[face as usize];
    match shows {
        Shows::Full => real,
        Shows::Faded => crate::theme::mix(crate::theme::deep(0.0), real, 0.5),
        Shows::Hidden => crate::theme::deep(0.26),
        Shows::Lost => crate::theme::deep(0.15),
    }
}

/// The colours a cubie has, a bit each (no piece has one twice), and whether each is where it belongs.
#[derive(Clone, Copy)]
struct Cubie {
    colours: u8,
    solved: bool,
}

/// Where a cubie is in the list of them all (doubled coordinates).
fn place_of(cubie: [i32; 3], n: usize) -> usize { cubie.iter().fold(0, |at, c| at * n + (*c + n as i32 - 1) as usize / 2) }

/// The cube's cubies, by `place_of`.
fn cubies(cube: &Cube) -> Vec<Cubie> {
    let (edge, centres) = (cube.n as i32 - 1, cube.centres());
    let mut seen = vec![Cubie { colours: 0, solved: true }; cube.n.pow(3)];
    for (pos, normal, c) in cube.stickers() {
        let home = qbix_core::cube::FACES.iter().position(|f| f.0 == normal).is_some_and(|i| centres[i] == c);
        let cubie = &mut seen[place_of(cubie_of(pos, normal, edge), cube.n)];
        cubie.colours |= 1 << c;
        cubie.solved &= home;
    }
    seen
}

/// The pieces a case of the first two layers is about: those out of their place, and the pair of the front right. A bit
/// for each piece, numbered by its colours' own bits.
pub fn subject(cube: &Cube) -> u64 {
    const PAIR: u8 = 1 << 2 | 1 << 4;
    cubies(cube).iter().filter(|c| c.colours.count_ones() > 1 && c.colours & 1 == 0 && (!c.solved || c.colours & PAIR == PAIR)).fold(0, |all, c| all | 1 << c.colours)
}

/// What a mask needs to know of a cubie; `about` are the pieces the case is about.
fn piece(c: Cubie, about: u64) -> Piece { Piece { last: c.colours & 1 != 0, corner: c.colours.count_ones() == 3, slice: c.colours & (1 << 4 | 1 << 5) == 0, subject: about & 1 << c.colours != 0 } }

/// The cubie a sticker is on.
fn cubie_of(pos: [i32; 3], normal: [i32; 3], edge: i32) -> [i32; 3] { std::array::from_fn(|i| if normal[i] != 0 { normal[i] * edge } else { pos[i] }) }

/// The view of a 3D cube: how it is turned towards the eye, and a layer part way through a turn.
#[derive(Clone, Debug)]
pub struct View3 {
    pub yaw: f32,
    pub pitch: f32,
    /// The axis, the layers (doubled coordinates) and the angle (radians, counter-clockwise about the axis).
    pub turning: Option<(usize, Vec<i32>, f32)>,
    /// The stickers of the sides turned away that matter to the case, drawn floating beyond them, the cube smaller.
    pub hints: bool,
    /// The room those stickers take kept whether they show or not: where they can be asked for, the cube stays as
    /// large with them as without, whatever the case.
    pub room: bool,
    /// The pieces the case is about (`subject`), when the cube drawn is no longer the case itself.
    pub about: Option<u64>,
}

impl Default for View3 {
    fn default() -> Self { Self { yaw: -std::f32::consts::FRAC_PI_4, pitch: 0.55, turning: None, hints: false, room: false, about: None } }
}

impl View3 {
    pub fn hinted(hints: bool, room: bool) -> Self { Self { hints, room: room || hints, ..Self::default() } }
}

/// How large the cube is drawn where the far sides' stickers may float beside it.
const ROOM: f32 = 0.84;
/// Where they float: how far from the cube's middle (its sides are at 1), and where the foot of the top row's is: as close
/// to the cube's edge, seen from the front, as its own stickers are to each other.
const FAR: f32 = 2.0;
const FAR_FOOT: f32 = 0.46;

/// What a cube reaches of the square it is drawn in, across and down: turned any way across and at the usual angle
/// down, and, with the room of the far sides' stickers kept, those stickers with it.
pub const REACH: egui::Vec2 = egui::vec2(0.9, 0.84);
pub const REACH_ROOM: egui::Vec2 = egui::vec2(0.87, 0.78);

/// Turned about an axis by an angle, given by its sine and cosine.
fn rotate(v: [f32; 3], axis: usize, (s, c): (f32, f32)) -> [f32; 3] {
    let [x, y, z] = v;
    match axis {
        0 => [x, y * c - z * s, y * s + z * c],
        1 => [x * c + z * s, y, -x * s + z * c],
        _ => [x * c - y * s, x * s + y * c, z],
    }
}

/// A face's outline with its sharpest corners cut by a hair: seen almost edge on, a face is a sliver, whose points
/// egui's smoothing would stretch into needles across the screen.
fn blunt(mut points: Vec<Point>) -> Vec<Point> {
    // A round corner squeezed flat is a heap of points: one is enough.
    points.dedup_by(|b, a| a.distance(*b) < 0.2);
    while points.len() > 1 && points[0].distance(points[points.len() - 1]) < 0.2 { points.pop(); }
    let n = points.len();
    if n < 3 { return vec![] }
    // The sides around a corner; sharper than some 70 degrees, it is cut. A cube's seen from the front are far from it.
    let sides = |i: usize| (points[(i + 1) % n] - points[i], points[(i + n - 1) % n] - points[i]);
    let sharp = |(to, from): (egui::Vec2, egui::Vec2)| to.normalized().dot(from.normalized()) > 0.35;
    if !(0..n).any(|i| sharp(sides(i))) { return points }
    let mut out = Vec::with_capacity(n + 4);
    for (i, &p) in points.iter().enumerate() {
        let (to, from) = sides(i);
        if sharp((to, from)) {
            // As far on both sides, so that neither new corner is sharp in its turn.
            let by = (to.length().min(from.length()) * 0.3).min(0.3);
            let cut = |v: egui::Vec2| p + v.normalized() * by;
            out.extend([cut(from), cut(to)]);
        } else {
            out.push(p);
        }
    }
    out
}

/// How far from the cube's own corner a face leaves the edge it has there (in cubies' halves), `across` being how much
/// the face on the other side of that edge is seen (0 to 1) and `other` the third one. All three seen, they meet at the
/// corner itself; the third turned away, the two others meet a hair before it and the outline goes round; alone, the
/// face is round.
fn short_of(across: f32, other: f32) -> f32 { 0.24 * (1.0 - across) + 0.05 * across * (1.0 - other) }

/// `cube` in 3D, filling `rect`, back to front, as the web app paints it (src/shared/cubeScene.ts): flat colours on a dark
/// body, the stickers reaching the cube's edges and a hairline apart from their neighbours, their free corners
/// rounded, the cube's own corners softened, seen from five cube widths away.
pub fn shapes(rect: Rect, cube: &Cube, scheme: &[Color; 6], mask: Mask, view: &View3) -> Vec<Shape> {
    let size = rect.size();
    let n = cube.n as i32;
    // Doubled coordinates to the unit cube: half size 1, a cubie's half `unit`.
    let unit = 1.0 / n as f32;
    let (yaw, pitch) = (view.yaw.sin_cos(), view.pitch.sin_cos());
    let eye = |p: [f32; 3]| rotate(rotate(p, 1, yaw), 0, pitch);
    let scale = size.x.min(size.y) * 0.2564 * if view.room { ROOM } else { 1.0 };
    let centre = rect.center();
    let project = |p: [f32; 3]| {
        let k = 10.0 / (10.0 - p[2]);
        Point::new(centre.x + p[0] * scale * k, centre.y - p[1] * scale * k)
    };
    let turning = view.turning.as_ref().map(|(axis, layers, angle)| (*axis, layers, angle.sin_cos()));
    let turn = |p: [f32; 3], cubie: [i32; 3]| match &turning {
        Some((axis, layers, angle)) if layers.contains(&cubie[*axis]) => rotate(p, *axis, *angle),
        _ => p,
    };
    // Whether the eye, 10 away, is in front of a face: near the cube's sides, perspective hides one a little before
    // it is square to the screen. How much it is: some 10 squarely, 0 edge on.
    let facing = |normal: [f32; 3], centre: [f32; 3], cubie: [i32; 3]| {
        let (n, c) = (eye(turn(normal, cubie)), eye(turn(centre, cubie)));
        n[2] * 10.0 - (n[0] * c[0] + n[1] * c[1] + n[2] * c[2])
    };
    let faces_eye = |normal: [f32; 3], centre: [f32; 3], cubie: [i32; 3]| facing(normal, centre, cubie) > 0.01;
    // How much the faces beside a cubie's one are seen (+u, -u, +v, -v): all of it but for those almost edge on, which
    // come in little by little as the cube turns.
    let beside = |cubie: [i32; 3], u: usize, v: usize| [(u, 1.0), (u, -1.0), (v, 1.0), (v, -1.0)].map(|(k, sign)| {
        let (mut normal, mut centre) = ([0.0; 3], cubie.map(|c| c as f32 * unit));
        normal[k] = sign;
        centre[k] += sign * unit;
        (facing(normal, centre, cubie) / 1.5).clamp(0.0, 1.0)
    });
    struct Face {
        depth: f32,
        points: Vec<Point>,
        fill: Color,
        line: bool,
    }
    let mut shapes: Vec<Face> = vec![];
    /// How round a corner of the cube itself is: as the faces around it are seen.
    const OWN: f32 = -1.0;
    const CORNERS: [(f32, f32); 4] = [(1.0, 1.0), (-1.0, 1.0), (-1.0, -1.0), (1.0, -1.0)];
    // The round of each corner, from one side to the next.
    let arcs: [[(f32, f32); 7]; 4] = std::array::from_fn(|i| std::array::from_fn(|k| (std::f32::consts::FRAC_PI_2 * i as f32 + std::f32::consts::FRAC_PI_2 * k as f32 / 6.0).sin_cos()));
    // A point of a face's plane, on the screen.
    let at = |cubie: [i32; 3], centre: [f32; 3], u: usize, v: usize, du: f32, dv: f32| {
        let mut p = centre;
        p[u] += du;
        p[v] += dv;
        project(eye(turn(p, cubie)))
    };
    // A face's outline: how far it reaches on each side of its two axes (+u, -u, +v, -v) and how round each corner is;
    // the cube's own are `short_of` it.
    let outline = |cubie: [i32; 3], centre: [f32; 3], u: usize, v: usize, reach: [f32; 4], round: [f32; 4]| -> Vec<Point> {
        let mut pts = Vec::with_capacity(28);
        for (i, (cu, cv)) in CORNERS.iter().enumerate() {
            let (hu, hv, r) = (reach[if *cu > 0.0 { 0 } else { 1 }], reach[if *cv > 0.0 { 2 } else { 3 }], round[i]);
            if r == OWN {
                let seen = beside(cubie, u, v);
                let (a, b) = (seen[if *cu > 0.0 { 0 } else { 1 }], seen[if *cv > 0.0 { 2 } else { 3 }]);
                // Along each axis: where the outline leaves its edge, and what bends it.
                let (du, dv) = (short_of(b, a) * unit, short_of(a, b) * unit);
                let (bu, bv) = (0.06 * a * (1.0 - b) * unit, 0.06 * b * (1.0 - a) * unit);
                let bend = |t: f32| {
                    // From the edge along v to the one along u.
                    let (p, q, r) = ((1.0 - t).powi(2), 2.0 * t * (1.0 - t), t * t);
                    at(cubie, centre, u, v, cu * (hu - q * bu - r * du), cv * (hv - q * bv - p * dv))
                };
                if du + dv < 1e-4 { pts.push(bend(0.0)) } else { pts.extend((0..=6).map(|k| bend(if i % 2 == 0 { k as f32 / 6.0 } else { 1.0 - k as f32 / 6.0 }))) }
                continue;
            }
            if r <= 0.0 {
                pts.push(at(cubie, centre, u, v, cu * hu, cv * hv));
                continue;
            }
            pts.extend(arcs[i].map(|(sin, cos)| at(cubie, centre, u, v, cu * (hu - r) + r * cos, cv * (hv - r) + r * sin)));
        }
        pts
    };
    let edge = n - 1;
    // The cubies of the surface, each a dark body: only the cube's own corners are softened.
    for x in (-edge..=edge).step_by(2) {
        for y in (-edge..=edge).step_by(2) {
            for z in (-edge..=edge).step_by(2) {
                let c = [x, y, z];
                if !c.iter().any(|v| v.abs() == edge) { continue }
                let cf = c.map(|v| v as f32 * unit);
                for axis in 0..3 {
                    for sign in [-1i32, 1] {
                        let mut normal = [0.0; 3];
                        normal[axis] = sign as f32;
                        let mut centre = cf;
                        centre[axis] += sign as f32 * unit;
                        if !faces_eye(normal, centre, c) { continue }
                        let (u, v) = ((axis + 1) % 3, (axis + 2) % 3);
                        let tip = c[axis] == sign * edge;
                        let round = CORNERS.map(|(cu, cv)| if tip && c[u] == cu as i32 * edge && c[v] == cv as i32 * edge { OWN } else { 0.0 });
                        shapes.push(Face { depth: eye(turn(centre, c))[2], points: outline(c, centre, u, v, [unit; 4], round), fill: body(), line: false });
                    }
                }
            }
        }
    }
    let about = view.about.unwrap_or_else(|| if matches!(mask, Mask::F2l | Mask::LastSlot) { subject(cube) } else { 0 });
    let cubies = cubies(cube);
    for (pos, normal, colour_of) in cube.stickers() {
        let axis = normal.iter().position(|v| *v != 0).unwrap();
        let cubie = cubie_of(pos, normal, edge);
        let own = cubies[place_of(cubie, cube.n)];
        let piece = piece(own, about);
        if !faces_eye(normal.map(|v| v as f32), pos.map(|v| v as f32 * unit), cubie) {
            // A sticker turned away: drawn beyond its side, smaller, when it tells something of the case (a piece
            // the mask shows, of the last layer or out of its place); never the bottom's.
            let how = shows(mask, piece, colour_of);
            if !view.hints || normal[1] == -1 || matches!(how, Shows::Hidden | Shows::Lost) || (!piece.last && own.solved) { continue }
            let fill = colour(scheme, how, colour_of);
            const SHRINK: f32 = 0.9;
            // No taller than the room over the cube: a 2×2's are a little smaller.
            let half = (unit * 0.86 * SHRINK).min(0.335);
            let mut centre = pos.map(|v| v as f32 * unit * SHRINK);
            // The rows go down from the top one, which stands right over the cube's edge.
            centre[1] = FAR_FOOT + half - (edge - pos[1]) as f32 * unit * SHRINK;
            centre[axis] = normal[axis] as f32 * FAR;
            let (u, v) = ((axis + 1) % 3, (axis + 2) % 3);
            let far = [99; 3];
            shapes.push(Face { depth: eye(centre)[2], points: outline(far, centre, u, v, [half; 4], [unit * 0.2; 4]), fill, line: false });
            continue;
        }
        let centre = pos.map(|v| v as f32 * unit);
        let (u, v) = ((axis + 1) % 3, (axis + 2) % 3);
        let depth = eye(turn(centre, cubie))[2] + 0.004;
        // A side on the cube's edge reaches it; the others stop short of the neighbour.
        let out = [pos[u] == edge, pos[u] == -edge, pos[v] == edge, pos[v] == -edge];
        let reach = out.map(|o| if o { unit } else { unit * 0.9 });
        let corner_piece = (out[0] || out[1]) && (out[2] || out[3]);
        let round = CORNERS.map(|(cu, cv)| match (out[if cu > 0.0 { 0 } else { 1 }], out[if cv > 0.0 { 2 } else { 3 }]) {
            (true, true) => OWN,
            (false, false) => unit * if corner_piece { 0.24 } else { 0.52 },
            _ => 0.0,
        });
        shapes.push(Face { depth, points: outline(cubie, centre, u, v, reach, round), fill: colour(scheme, shows(mask, piece, colour_of), colour_of), line: false });
        // A hairline of the body along the cube's edges, where two faces' stickers meet.
        let seen = beside(cubie, u, v);
        for (side, &on) in out.iter().enumerate() {
            if !on { continue }
            let s = if side % 2 == 0 { unit } else { -unit };
            // As far as the sticker goes along it.
            let ends = [1, 0].map(|back| {
                let other = if side < 2 { 2 } else { 0 } + back;
                let e = (unit - if out[other] { short_of(seen[side], seen[other]) * unit } else { 0.0 }) * if back == 1 { -1.0 } else { 1.0 };
                if side < 2 { at(cubie, centre, u, v, s, e) } else { at(cubie, centre, u, v, e, s) }
            });
            shapes.push(Face { depth: depth + 0.001, points: ends.to_vec(), fill: body(), line: true });
        }
    }
    shapes.sort_by(|a, b| a.depth.total_cmp(&b.depth));
    // With the far sides' stickers floating beside it, the cube stays in the middle of the room, as large as without
    // them; only stickers that would leave the room make it smaller.
    if view.hints {
        let reach = shapes.iter().flat_map(|f| f.points.iter()).fold(egui::Vec2::splat(1.0), |r, p| r.max((*p - centre).abs()));
        let fit = ((size.x / 2.0 / reach.x).min(size.y / 2.0 / reach.y) * 0.98).min(1.0);
        if fit < 1.0 {
            for f in &mut shapes {
                for p in &mut f.points { *p = centre + (*p - centre) * fit }
            }
        }
    }
    shapes.into_iter().map(|q| if q.line { Shape::line_segment([q.points[0], q.points[1]], Stroke::new(1.0, q.fill)) } else { Shape::Path(PathShape { points: blunt(q.points), closed: true, fill: q.fill.into(), stroke: PathStroke::NONE }) }).collect()
}

/// A last-layer case from above: the top face and, around it, the top row of each side.
pub fn top_shapes(rect: Rect, cube: &Cube, scheme: &[Color; 6], mask: Mask) -> Vec<Shape> {
    let mut shapes = vec![];
    let size = rect.size();
    let n = cube.n;
    let net = cube.net();
    let side = size.x.min(size.y);
    // The grid takes n cells, each strip a third of a cell, with a small gap.
    let cell = side / (n as f32 + 0.9);
    let strip = cell * 0.36;
    let gap = cell * 0.09;
    let origin = Point::new(rect.left() + (size.x - cell * n as f32) / 2.0, rect.top() + (size.y - cell * n as f32) / 2.0);
    let m = n as i32 - 1;
    let ni = n as i32;
    // Seen from above, a case shows its last layer alone: each sticker's piece is where it sits.
    let tone = |face_colour: u8, pos: [i32; 3]| colour(scheme, shows(mask, Piece { last: true, corner: pos[0].abs() >= m && pos[2].abs() >= m, ..Default::default() }, face_colour), face_colour);
    // By day the stickers lie on the cube's body: yellow and white would be lost on the pale ground.
    if !crate::theme::is_dark() { shapes.push(Shape::rect_filled(Rect::from_center_size(rect.center(), egui::Vec2::splat(cell * n as f32 + 2.0 * strip + 3.0 * gap)), cell * 0.5, body())) }
    let mut sticker = |x: f32, y: f32, w: f32, h: f32, c: Color| {
        let r = (w.min(h) * 0.22).min(5.0);
        shapes.push(Shape::rect_filled(Rect::from_min_size(Point::new(x + gap / 2.0, y + gap / 2.0), egui::vec2(w - gap, h - gap)), r, c));
    };
    for row in 0..n {
        for col in 0..n {
            let c = net[0][row * n + col];
            let pos = [(col as i32) * 2 - m, ni, (row as i32) * 2 - m];
            sticker(origin.x + col as f32 * cell, origin.y + row as f32 * cell, cell, cell, tone(c, pos));
        }
    }
    let total = cell * n as f32;
    for i in 0..n {
        let f = i as f32 * cell;
        // Back (B's top row seen from above runs right to left), left, right, front.
        let b = net[4][n - 1 - i];
        sticker(origin.x + f, origin.y - strip - gap * 0.2, cell, strip, tone(b, [0, m, -m]));
        let l = net[1][i];
        sticker(origin.x - strip - gap * 0.2, origin.y + f, strip, cell, tone(l, [-m, m, 0]));
        let r = net[3][n - 1 - i];
        sticker(origin.x + total + gap * 0.2, origin.y + f, strip, cell, tone(r, [m, m, 0]));
        let fr = net[2][i];
        sticker(origin.x + f, origin.y + total + gap * 0.2, cell, strip, tone(fr, [0, m, m]));
    }
    shapes
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn no_needles_at_any_angle() {
        let cube = Cube::solved(3);
        let rect = Rect::from_min_size(Point::ZERO, egui::vec2(400.0, 400.0));
        // As the screen draws them, smoothed: nothing painted further than a hair from the faces' own points.
        for yaw in 0..360 {
            for pitch in -13..=13 {
                // A little off the round angles too, where the sides are the thinnest.
                for off in [0.0, 0.0021, -0.0107] {
                    let view = View3 { yaw: (yaw as f32).to_radians() + off, pitch: pitch as f32 * 0.1, ..View3::default() };
                    for shape in shapes(rect, &cube, &WCA, Mask::Full, &view) {
                        let Shape::Path(path) = &shape else { continue };
                        let around = Rect::from_points(&path.points).expand(1.5);
                        let mut mesh = egui::Mesh::default();
                        egui::epaint::Tessellator::new(1.0, Default::default(), [1, 1], vec![]).tessellate_shape(shape.clone(), &mut mesh);
                        for v in &mesh.vertices { assert!(around.contains(v.pos), "yaw {yaw}+{off} pitch {pitch}: {:?} out of {around:?}", v.pos) }
                    }
                }
            }
        }
    }

    /// The three stickers of the corner in front meet at one point, on whichever cube: no hole of the body between them.
    #[test]
    fn a_corner_s_stickers_meet() {
        for n in 2..=5 {
            let shapes = shapes(Rect::from_min_size(Point::ZERO, egui::vec2(600.0, 600.0)), &Cube::solved(n), &CASE, Mask::Full, &View3::default());
            let of = |c: Color| shapes.iter().filter_map(|s| if let Shape::Path(p) = s && p.fill == c.into() { Some(p.points.clone()) } else { None }).flatten().collect::<Vec<_>>();
            let near = |a: &[Point], p: Point| a.iter().any(|q| q.distance(p) < 0.1);
            let (top, front, right) = (of(CASE[0]), of(CASE[2]), of(CASE[4]));
            assert!(top.iter().any(|p| near(&front, *p) && near(&right, *p)), "{n}x{n}");
        }
    }

    /// What `diagram` counts on to draw a case larger than its room: nothing drawn leaves `REACH_ROOM`.
    #[test]
    fn a_case_keeps_to_its_reach() {
        let rect = Rect::from_center_size(Point::ZERO, egui::vec2(1000.0, 1000.0));
        let within = Rect::from_center_size(Point::ZERO, REACH_ROOM * 1000.0);
        let mut all = Rect::NOTHING;
        for c in qbix_core::catalog::catalog().cases.iter().filter(|c| c.size().is_some_and(|n| n <= 3)) {
            let mut cube = Cube::solved(c.size().unwrap());
            cube.apply(&qbix_core::alg::expand(&c.setup));
            for s in shapes(rect, &cube.facing_front(), &CASE, Mask::for_stage(&c.stage), &View3::hinted(true, true)) {
                let b = s.visual_bounding_rect();
                assert!(!b.is_positive() || within.contains_rect(b), "{}: {b:?}", c.id);
                if b.is_positive() { all = all.union(b) }
            }
        }
        // And it is no larger than it has to be: the cube is drawn as large as they let it.
        assert!(all.width() > within.width() - 40.0 && all.height() > within.height() - 40.0, "{all:?}");
    }
}
