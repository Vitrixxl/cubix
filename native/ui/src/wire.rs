//! What a frame sends the host to draw, in bytes (little-endian): written here, read by the host with `read`.
//!
//! pixels per point (f32), the next repaint in ms (u32, MAX for none), text to copy, an address to open, whether the
//! keyboard is wanted (u8); textures set (u32 count; id u64, has position u8, x y w h u32, nearest u8, RGBA bytes);
//! textures freed (u32 count; id u64); meshes (u32 count; clip rect 4×f32, texture u64, indices, vertices).
use egui::epaint::textures::{TextureFilter, TextureOptions, TexturesDelta};
use egui::epaint::{ClippedPrimitive, ImageData, ImageDelta, Mesh, Primitive, TextureId, Vertex};
use egui::{Color32, ColorImage, FullOutput, OutputCommand, Pos2, Rect};
use std::sync::Arc;
use std::time::Duration;

pub fn write(full: &FullOutput, primitives: &[ClippedPrimitive]) -> Vec<u8> {
    let mut w = Vec::with_capacity(64 << 10);
    let repaint = full.viewport_output.values().map(|v| v.repaint_delay).min().unwrap_or(Duration::MAX);
    w.extend(full.pixels_per_point.to_le_bytes());
    w.extend(u32::try_from(repaint.as_millis()).unwrap_or(u32::MAX).to_le_bytes());
    let (mut copied, mut url) = ("", "");
    for command in &full.platform_output.commands {
        match command {
            OutputCommand::CopyText(text) => copied = text,
            OutputCommand::OpenUrl(open) => url = &open.url,
            _ => {}
        }
    }
    text(&mut w, copied);
    text(&mut w, url);
    w.push(full.platform_output.ime.is_some() as u8);
    let set: Vec<_> = full.textures_delta.set.iter().flat_map(|(id, deltas)| deltas.iter().map(move |d| (id, d))).collect();
    w.extend((set.len() as u32).to_le_bytes());
    for (id, delta) in set {
        let ImageData::Color(image) = &delta.image;
        let [x, y] = delta.pos.unwrap_or([0, 0]);
        w.extend(texture(id).to_le_bytes());
        w.push(delta.pos.is_some() as u8);
        for n in [x, y, image.resolution()[0], image.resolution()[1]] {
            w.extend((n as u32).to_le_bytes());
        }
        w.push((delta.options.magnification == TextureFilter::Nearest) as u8);
        w.extend_from_slice(bytemuck::cast_slice(image.pixels()));
    }
    w.extend((full.textures_delta.free.len() as u32).to_le_bytes());
    for id in &full.textures_delta.free {
        w.extend(texture(id).to_le_bytes());
    }
    let meshes: Vec<(&Rect, &Mesh)> = primitives.iter().filter_map(|p| match &p.primitive { Primitive::Mesh(m) => Some((&p.clip_rect, m)), _ => None }).collect();
    w.extend((meshes.len() as u32).to_le_bytes());
    for (clip, mesh) in meshes {
        for v in [clip.min.x, clip.min.y, clip.max.x, clip.max.y] {
            w.extend(v.to_le_bytes());
        }
        w.extend(texture(&mesh.texture_id).to_le_bytes());
        w.extend((mesh.indices.len() as u32).to_le_bytes());
        w.extend_from_slice(bytemuck::cast_slice(&mesh.indices));
        w.extend((mesh.vertices.len() as u32).to_le_bytes());
        w.extend_from_slice(bytemuck::cast_slice(&mesh.vertices));
    }
    w
}

fn texture(id: &TextureId) -> u64 { match id { TextureId::Managed(n) | TextureId::User(n) => *n } }

fn text(w: &mut Vec<u8>, s: &str) {
    w.extend((s.len() as u32).to_le_bytes());
    w.extend_from_slice(s.as_bytes());
}

/// A frame as the host reads it.
pub struct Frame {
    pub pixels_per_point: f32,
    pub repaint: Option<Duration>,
    pub copied: String,
    pub open_url: String,
    pub keyboard: bool,
    pub textures: TexturesDelta,
    pub primitives: Vec<ClippedPrimitive>,
}

struct Reader<'a>(&'a [u8]);

impl<'a> Reader<'a> {
    fn bytes(&mut self, n: usize) -> Option<&'a [u8]> {
        let (head, rest) = self.0.split_at_checked(n)?;
        self.0 = rest;
        Some(head)
    }
    fn u8(&mut self) -> Option<u8> { Some(self.bytes(1)?[0]) }
    fn u32(&mut self) -> Option<u32> { Some(u32::from_le_bytes(self.bytes(4)?.try_into().ok()?)) }
    fn u64(&mut self) -> Option<u64> { Some(u64::from_le_bytes(self.bytes(8)?.try_into().ok()?)) }
    fn f32(&mut self) -> Option<f32> { Some(f32::from_le_bytes(self.bytes(4)?.try_into().ok()?)) }
    fn text(&mut self) -> Option<String> {
        let n = self.u32()? as usize;
        String::from_utf8(self.bytes(n)?.to_vec()).ok()
    }
    /// `n` values of `T`, copied out (the bytes need not be aligned).
    fn many<T: bytemuck::Pod>(&mut self, n: usize) -> Option<Vec<T>> {
        let bytes = self.bytes(n.checked_mul(size_of::<T>())?)?;
        let mut out = vec![T::zeroed(); n];
        bytemuck::cast_slice_mut::<T, u8>(&mut out).copy_from_slice(bytes);
        Some(out)
    }
}

/// Reads a frame; None if the bytes are not one (a module that writes something else).
pub fn read(bytes: &[u8]) -> Option<Frame> {
    let mut r = Reader(bytes);
    let pixels_per_point = r.f32()?;
    let repaint = match r.u32()? { u32::MAX => None, ms => Some(Duration::from_millis(ms.into())) };
    let (copied, open_url, keyboard) = (r.text()?, r.text()?, r.u8()? != 0);
    let mut textures = TexturesDelta::default();
    for _ in 0..r.u32()? {
        let id = TextureId::Managed(r.u64()?);
        let has_pos = r.u8()? != 0;
        let (x, y, width, height) = (r.u32()? as usize, r.u32()? as usize, r.u32()? as usize, r.u32()? as usize);
        let filter = if r.u8()? != 0 { TextureFilter::Nearest } else { TextureFilter::Linear };
        let pixels = r.many::<Color32>(width.checked_mul(height)?)?;
        let image = ImageData::Color(Arc::new(ColorImage::new([width, height], pixels)));
        let options = TextureOptions { magnification: filter, minification: filter, ..TextureOptions::LINEAR };
        textures.set.entry(id).or_default().push(ImageDelta { image, options, pos: has_pos.then_some([x, y]) });
    }
    for _ in 0..r.u32()? {
        textures.free.insert(TextureId::Managed(r.u64()?));
    }
    let mut primitives = Vec::new();
    for _ in 0..r.u32()? {
        let clip_rect = Rect::from_min_max(Pos2::new(r.f32()?, r.f32()?), Pos2::new(r.f32()?, r.f32()?));
        let texture_id = TextureId::Managed(r.u64()?);
        let n = r.u32()? as usize;
        let indices = r.many::<u32>(n)?;
        let n = r.u32()? as usize;
        let vertices = r.many::<Vertex>(n)?;
        primitives.push(ClippedPrimitive { clip_rect, primitive: Primitive::Mesh(Mesh { indices, vertices, texture_id }) });
    }
    Some(Frame { pixels_per_point, repaint, copied, open_url, keyboard, textures, primitives })
}
