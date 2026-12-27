//! The catalogue's pictures of the cases of other puzzles, drawn from their shapes (build.rs embeds them).
use std::collections::HashMap;
use std::sync::OnceLock;
use tiny_skia::{FillRule, LineCap, LineJoin, Paint, PathBuilder, Pixmap, Stroke, Transform};

include!(concat!(env!("OUT_DIR"), "/cases.rs"));

/// What is left to read of a picture.
struct Shapes<'a>(&'a [u8]);
impl Shapes<'_> {
    fn take<const N: usize>(&mut self) -> Option<[u8; N]> {
        let (head, rest) = self.0.split_first_chunk()?;
        self.0 = rest;
        Some(*head)
    }
    fn number(&mut self) -> Option<f32> { self.take().map(f32::from_le_bytes) }
    fn paint(&mut self) -> Option<Paint<'static>> {
        let [r, g, b] = self.take()?;
        let mut paint = Paint { anti_alias: true, ..Paint::default() };
        paint.set_color_rgba8(r, g, b, 255);
        Some(paint)
    }
}

/// A case's picture by its file's name, at its size in pixels.
pub fn picture(name: &str) -> Option<egui::ColorImage> {
    static PLACES: OnceLock<HashMap<&'static str, usize>> = OnceLock::new();
    let (_, group, at) = &CASES[*PLACES.get_or_init(|| CASES.iter().enumerate().map(|(i, case)| (case.0, i)).collect()).get(name)?];
    let group = qbix_core::packed::bytes(&BYTES[GROUPS[*group].clone()]);
    let shapes = &group[at.clone()];
    // Milliseconds of work each: the host's own code does it for an app that is run (`qbix_core::host`), from the shapes it
    // is given.
    #[cfg(target_family = "wasm")]
    if let Some(answer) = qbix_core::host::ask("picture/1", shapes) {
        let mut r = qbix_core::wire::In(&answer);
        return Some(egui::ColorImage::from_rgba_premultiplied([r.u32()? as usize, r.u32()? as usize], r.0));
    }
    let image = draw(Shapes(shapes))?;
    Some(egui::ColorImage::from_rgba_premultiplied([image.width() as usize, image.height() as usize], image.data()))
}

/// The picture of an app's shapes, for it: its width, its height, its pixels.
#[cfg(not(target_family = "wasm"))]
pub fn answer(shapes: &[u8]) -> Option<Vec<u8>> {
    let image = draw(Shapes(shapes))?;
    let mut out = qbix_core::wire::Out::new();
    out.u32(image.width()).u32(image.height()).0.extend_from_slice(image.data());
    Some(out.done())
}

fn draw(mut from: Shapes) -> Option<Pixmap> {
    let (w, h) = (u16::from_le_bytes(from.take()?), u16::from_le_bytes(from.take()?));
    let mut image = Pixmap::new(w.into(), h.into())?;
    let mut transforms = Vec::new();
    for _ in 0..from.take::<1>()?[0] {
        transforms.push(Transform::from_row(from.number()?, from.number()?, from.number()?, from.number()?, from.number()?, from.number()?));
    }
    while let Some([is, transform]) = from.take() {
        let fill = if is & 1 != 0 { Some(from.paint()?) } else { None };
        let stroke = if is & 2 != 0 { Some((from.paint()?, from.number()?)) } else { None };
        let mut path = PathBuilder::new();
        for _ in 0..from.take::<1>()?[0] {
            match from.take()? {
                [0] => path.move_to(from.number()?, from.number()?),
                [1] => path.line_to(from.number()?, from.number()?),
                _ => path.close(),
            }
        }
        let (path, transform) = (path.finish()?, *transforms.get(transform as usize)?);
        if let Some(paint) = fill { image.fill_path(&path, &paint, if is & 4 != 0 { FillRule::EvenOdd } else { FillRule::Winding }, transform, None) }
        if let Some((paint, width)) = stroke {
            let stroke = Stroke { width, line_cap: if is & 8 != 0 { LineCap::Round } else { LineCap::Butt }, line_join: if is & 16 != 0 { LineJoin::Round } else { LineJoin::Miter }, ..Stroke::default() };
            image.stroke_path(&path, &paint, &stroke, transform, None);
        }
    }
    Some(image)
}

#[cfg(test)]
mod tests {
    /// Every case the catalogue gives a picture has one, drawn whole.
    #[test]
    fn every_case_has_its_picture() {
        let mut drawn = 0;
        for case in &qbix_core::catalog::catalog().cases {
            let Some(file) = &case.diagram else { continue };
            let name = file.rsplit('/').next().unwrap().trim_end_matches(".svg");
            let image = super::picture(name).unwrap_or_else(|| panic!("no picture {name}"));
            assert_eq!(image.width().max(image.height()), 480, "{name}");
            assert!(image.pixels().iter().filter(|p| p.a() == 255).count() * 5 > image.pixels().len(), "{name} is nearly empty");
            drawn += 1;
        }
        assert!(drawn > 400, "{drawn} pictures");
    }
}
