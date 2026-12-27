//! Embeds the catalogue's pictures of the cases of other puzzles (assets/cases/*.svg) as the shapes they are made of, which
//! src/pictures.rs draws: a hundredth of what the same pictures weigh in pixels, in an app downloaded over a phone's line.
use std::io::Write;
use usvg::{FillRule, LineCap, LineJoin, Node, Paint, Transform, tiny_skia_path::PathSegment};

/// The longest side of a picture, in pixels.
const SIDE: f32 = 480.0;

/// A picture's shapes, as src/pictures.rs reads them: its size, its transforms, then each shape, in its own coordinates.
#[derive(Default)]
struct Picture {
    transforms: Vec<[f32; 6]>,
    shapes: Vec<u8>,
}
impl Picture {
    fn shape(&mut self, path: &usvg::Path, t: Transform) {
        let t = [t.sx, t.ky, t.kx, t.sy, t.tx, t.ty];
        let place = self.transforms.iter().position(|x| *x == t).unwrap_or_else(|| {
            self.transforms.push(t);
            self.transforms.len() - 1
        });
        let rgb = |paint: &Paint| match paint { Paint::Color(c) => [c.red, c.green, c.blue], _ => panic!("a case's picture has plain colours only") };
        let (fill, stroke) = (path.fill(), path.stroke());
        let flag = |on: bool, bit: u8| if on { bit } else { 0 };
        let round = stroke.map_or(0, |s| flag(s.linecap() == LineCap::Round, 8) | flag(s.linejoin() == LineJoin::Round, 16));
        self.shapes.extend([flag(fill.is_some(), 1) | flag(stroke.is_some(), 2) | flag(fill.is_some_and(|f| f.rule() == FillRule::EvenOdd), 4) | round, u8::try_from(place).unwrap()]);
        if let Some(f) = fill { self.shapes.extend(rgb(f.paint())) }
        if let Some(s) = stroke {
            self.shapes.extend(rgb(s.paint()));
            self.shapes.extend(s.width().get().to_le_bytes());
        }
        self.shapes.push(u8::try_from(path.data().segments().count()).unwrap());
        for segment in path.data().segments() {
            let (verb, point) = match segment {
                PathSegment::MoveTo(p) => (0, Some(p)),
                PathSegment::LineTo(p) => (1, Some(p)),
                PathSegment::Close => (2, None),
                _ => panic!("a case's picture has straight lines only"),
            };
            self.shapes.push(verb);
            if let Some(p) = point { self.shapes.extend([p.x, p.y].iter().flat_map(|v| v.to_le_bytes())) }
        }
    }
    /// `t`: where the group's own transform puts it, from the picture's corner (usvg's `abs_transform` moves a `use` twice).
    fn group(&mut self, group: &usvg::Group, t: Transform) {
        let t = t.pre_concat(group.transform());
        for node in group.children() {
            match node {
                Node::Group(g) => self.group(g, t),
                Node::Path(p) => self.shape(p, t),
                _ => panic!("a case's picture has shapes only"),
            }
        }
    }
}

fn main() {
    // `radio`: the platforms whose Bluetooth the app speaks to (src/ble.rs), a desktop's.
    println!("cargo::rustc-check-cfg=cfg(radio)");
    let of = |what: &str| std::env::var(what).unwrap_or_default();
    if of("CARGO_CFG_TARGET_OS") != "android" && of("CARGO_CFG_TARGET_FAMILY") != "wasm" { println!("cargo::rustc-cfg=radio") }
    // Asked as it runs: a deployment's checkout, gone after it, shares what is compiled here.
    let dir = std::path::Path::new(&std::env::var("CARGO_MANIFEST_DIR").unwrap()).join("../../assets/cases");
    println!("cargo:rerun-if-changed={}", dir.display());
    println!("cargo:rerun-if-changed=build.rs");
    let mut files: Vec<_> = std::fs::read_dir(&dir).unwrap().map(|e| e.unwrap().path()).filter(|p| p.extension().is_some_and(|x| x == "svg")).collect();
    files.sort();
    let out = std::path::PathBuf::from(std::env::var("OUT_DIR").unwrap());
    let (mut bytes, mut table) = (Vec::new(), std::fs::File::create(out.join("cases.rs")).unwrap());
    writeln!(table, "static BYTES: &[u8] = include_bytes!({:?});\nstatic CASES: &[(&str, std::ops::Range<usize>)] = &[", out.join("cases.bin")).unwrap();
    for file in files {
        let tree = usvg::Tree::from_data(&std::fs::read(&file).unwrap(), &usvg::Options::default()).unwrap_or_else(|e| panic!("{}: {e}", file.display()));
        let (w, h) = (tree.size().width(), tree.size().height());
        let (scale, start, mut picture) = (SIDE / w.max(h), bytes.len(), Picture::default());
        picture.group(tree.root(), Transform::from_scale(scale, scale));
        bytes.extend([w, h].iter().flat_map(|v| ((v * scale).round() as u16).to_le_bytes()));
        bytes.push(u8::try_from(picture.transforms.len()).unwrap());
        bytes.extend(picture.transforms.iter().flatten().flat_map(|v| v.to_le_bytes()));
        bytes.extend(picture.shapes);
        writeln!(table, "    ({:?}, {start}..{}),", file.file_stem().unwrap().to_str().unwrap(), bytes.len()).unwrap();
    }
    writeln!(table, "];").unwrap();
    std::fs::write(out.join("cases.bin"), bytes).unwrap();
}
