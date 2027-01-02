//! The page behind a sheet or a dock that has grown, out of focus: what it drew is drawn again by the processor as a
//! picture of a few thousand pixels, softened, and laid over it. That is done once, as the sheet opens: each frame after
//! it is one rectangle more or less seen.
use crate::theme::{Color, fade, ground};
use egui::epaint::{ColorImage, Primitive, Vertex};
use egui::{Color32, Id, Pos2, Rect, TextureHandle, TextureId, TextureOptions, Ui, pos2, vec2};

/// Pixels of the picture to a point of the window, and how far each is spread, three times over.
const SCALE: f32 = 0.3;
const SPREAD: usize = 3;

#[derive(Clone)]
struct Behind {
    /// The frame it was last shown in: not the one before, and what is behind is another thing.
    at: u64,
    window: Rect,
    picture: TextureHandle,
}

/// Lays what was drawn so far over itself, out of focus and under a veil, `m` of the way there.
pub fn behind(ui: &Ui, window: Rect, id: Id, m: f32, veil: f32) {
    let (ctx, key) = (ui.ctx().clone(), id.with("behind"));
    let now = ctx.cumulative_frame_nr();
    let kept = ui.data(|d| d.get_temp::<Behind>(key)).filter(|b| b.at + 1 >= now && b.window == window);
    let picture = kept.map_or_else(|| ctx.load_texture("behind", drawn(ui, window), TextureOptions::LINEAR), |b| b.picture);
    ui.data_mut(|d| d.insert_temp(key, Behind { at: now, window, picture: picture.clone() }));
    ui.painter().image(picture.id(), window, Rect::from_min_max(Pos2::ZERO, pos2(1.0, 1.0)), Color32::WHITE.gamma_multiply(m));
    crate::surface::fill(ui.painter(), window, 0.0, fade(Color::BLACK, veil * m));
}

/// The layer as it is drawn so far, in few pixels and softened.
fn drawn(ui: &Ui, window: Rect) -> ColorImage {
    let (ctx, layer) = (ui.ctx(), ui.layer_id());
    let shapes = ctx.graphics(|g| g.get(layer).map(|l| l.all_entries().cloned().collect::<Vec<_>>())).unwrap_or_default();
    let meshes = ctx.tessellate(shapes, ctx.pixels_per_point());
    let letters = ui.fonts_mut(|f| f.image());
    let size = (window.size() * SCALE).ceil().max(vec2(1.0, 1.0));
    let mut all = Canvas { w: size.x as usize, h: size.y as usize, pixels: vec![] };
    let under: Color32 = ground().into();
    all.pixels = vec![[under.r() as f32, under.g() as f32, under.b() as f32]; all.w * all.h];
    for p in &meshes {
        let Primitive::Mesh(mesh) = &p.primitive else { continue };
        let clip = Rect::from_min_max(to(p.clip_rect.min, window), to(p.clip_rect.max, window));
        for t in mesh.indices.chunks_exact(3) {
            let corners = [0, 1, 2].map(|i| &mesh.vertices[t[i] as usize]);
            all.triangle(corners, clip, window, (mesh.texture_id == TextureId::default()).then_some(&letters));
        }
    }
    for _ in 0..3 { all.soften() }
    let pixels = all.pixels.iter().map(|p| Color32::from_rgb(p[0] as u8, p[1] as u8, p[2] as u8)).collect();
    ColorImage::new([all.w, all.h], pixels)
}

/// A place of the window in the picture.
fn to(p: Pos2, window: Rect) -> Pos2 { ((p - window.min) * SCALE).to_pos2() }

struct Canvas {
    w: usize,
    h: usize,
    pixels: Vec<[f32; 3]>,
}

impl Canvas {
    /// Fills a triangle of a mesh, its colours premultiplied; `letters`, what its texture is, when it is theirs. Another
    /// picture (a case's stickers) is taken for its colour.
    fn triangle(&mut self, v: [&Vertex; 3], clip: Rect, window: Rect, letters: Option<&ColorImage>) {
        let [a, b, c] = v.map(|v| to(v.pos, window));
        let area = (b.x - a.x) * (c.y - a.y) - (b.y - a.y) * (c.x - a.x);
        if area.abs() < 1e-5 { return }
        let (left, right) = (a.x.min(b.x).min(c.x).max(clip.left()).max(0.0), a.x.max(b.x).max(c.x).min(clip.right()).min(self.w as f32));
        let (top, bottom) = (a.y.min(b.y).min(c.y).max(clip.top()).max(0.0), a.y.max(b.y).max(c.y).min(clip.bottom()).min(self.h as f32));
        let colours = v.map(|v| v.color.to_array().map(f32::from));
        let plain = v[0].uv == v[1].uv && v[1].uv == v[2].uv;
        for y in (top - 0.5).ceil().max(0.0) as usize..(bottom - 0.5).ceil().max(0.0) as usize {
            for x in (left - 0.5).ceil().max(0.0) as usize..(right - 0.5).ceil().max(0.0) as usize {
                let p = pos2(x as f32 + 0.5, y as f32 + 0.5);
                let k1 = ((p.x - a.x) * (c.y - a.y) - (p.y - a.y) * (c.x - a.x)) / area;
                let k2 = ((b.x - a.x) * (p.y - a.y) - (b.y - a.y) * (p.x - a.x)) / area;
                let k0 = 1.0 - k1 - k2;
                if k0 < 0.0 || k1 < 0.0 || k2 < 0.0 { continue }
                let there = match letters {
                    Some(image) if !plain => {
                        let uv = (v[0].uv.to_vec2() * k0 + v[1].uv.to_vec2() * k1 + v[2].uv.to_vec2() * k2) * vec2(image.width() as f32, image.height() as f32);
                        image[((uv.x as usize).min(image.width() - 1), (uv.y as usize).min(image.height() - 1))].a() as f32 / 255.0
                    }
                    _ => 1.0,
                };
                let at = |i: usize| (colours[0][i] * k0 + colours[1][i] * k1 + colours[2][i] * k2) * there;
                let left = 1.0 - at(3) / 255.0;
                let pixel = &mut self.pixels[y * self.w + x];
                for (i, c) in pixel.iter_mut().enumerate() { *c = (at(i) + *c * left).min(255.0) }
            }
        }
    }

    /// Spreads each pixel over its neighbours, across then down; at the sides, the last one goes on.
    fn soften(&mut self) {
        let (w, h) = (self.w, self.h);
        let spread = |from: &[[f32; 3]], at: &dyn Fn(usize, usize) -> usize, lines: usize, along: usize| {
            let mut out = vec![[0.0; 3]; from.len()];
            for line in 0..lines {
                for i in 0..along {
                    let mut sum = [0.0; 3];
                    for j in 0..=2 * SPREAD {
                        let p = from[at(line, (i + j).saturating_sub(SPREAD).min(along - 1))];
                        for (s, c) in sum.iter_mut().zip(p) { *s += c }
                    }
                    out[at(line, i)] = sum.map(|s| s / (2 * SPREAD + 1) as f32);
                }
            }
            out
        };
        self.pixels = spread(&self.pixels, &|y, x| y * w + x, h, w);
        self.pixels = spread(&self.pixels, &|x, y| y * w + x, w, h);
    }
}
