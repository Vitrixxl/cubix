//! The app run as WebAssembly beside the one compiled in, neither with a window nor a card: opened on the same empty folder,
//! pressed at the same places, they draw the same triangles. On another processor than this one (a phone's), built for it
//! and run by qemu, it is what says that wasmtime's code for it is right. `QBIX_WASM` may be what the APK carries, compiled
//! already (qbix-compile, a file .so).
//!
//!   guest/build.sh && QBIX_WASM=$PWD/target/app.wasm cargo test --profile quick -p qbix-vm --test frames -- --ignored --nocapture
use egui::epaint::Primitive;
use egui::{ClippedPrimitive, Event, Modifiers, PointerButton, Pos2, RawInput, Rect, TouchDeviceId, TouchId, TouchPhase, ViewportId, pos2, vec2};
use qbix_ui::engine::{Engine, Given};
use std::time::{Duration, Instant};

const SIZE: egui::Vec2 = vec2(392.0, 844.0);

fn touch(at: Pos2, phase: TouchPhase) -> Vec<Event> {
    let mut all = vec![Event::Touch { device_id: TouchDeviceId(0), id: TouchId(0), phase, pos: at, force: None }];
    if phase == TouchPhase::Start { all.push(Event::PointerMoved(at)) }
    all.push(Event::PointerButton { pos: at, button: PointerButton::Primary, pressed: phase == TouchPhase::Start, modifiers: Modifiers::NONE });
    if phase == TouchPhase::End { all.push(Event::PointerGone) }
    all
}

/// Whether both would be seen the same: where each keeps its letters is its own.
fn alike(a: &[ClippedPrimitive], b: &[ClippedPrimitive]) -> bool {
    a.len() == b.len() && a.iter().zip(b).all(|(a, b)| {
        let (Primitive::Mesh(m), Primitive::Mesh(n)) = (&a.primitive, &b.primitive) else { return false };
        a.clip_rect == b.clip_rect && m.indices == n.indices && m.vertices.len() == n.vertices.len() && m.vertices.iter().zip(&n.vertices).all(|(a, b)| (a.pos - b.pos).abs().max_elem() < 0.01 && a.color.to_array().iter().zip(b.color.to_array()).all(|(a, b)| a.abs_diff(b) < 3))
    })
}

#[test]
#[ignore = "needs the app built (guest/build.sh)"]
fn the_app_draws_as_the_one_compiled_in() {
    let wasm = std::env::var("QBIX_WASM").expect("QBIX_WASM=target/app.wasm");
    let folder = std::env::temp_dir().join(format!("qbix-frames-{}", std::process::id()));
    let (own, its) = (folder.join("own"), folder.join("its"));
    for f in [&own, &its] {
        std::fs::create_dir_all(f).unwrap();
        // A server that is not there; the mode is said, for a desktop tells its own to the app compiled in alone.
        std::fs::write(f.join("qbix.json"), r#"{"settings":{"server":"http://127.0.0.1:9","language":"fr","prefs":{"theme.mode":"light"}},"cursor":1}"#).unwrap();
    }
    // SAFETY: before any other thread of the test's starts.
    unsafe { for (k, v) in [("QBIX_DATA_DIR", own.to_str().unwrap()), ("QBIX_SEED", "7"), ("QBIX_INTRO", "9")] { std::env::set_var(k, v) } }
    qbix_core::clock::hold();
    qbix_ui::system::as_android();
    let begun = Instant::now();
    let app = std::fs::read(&wasm).unwrap();
    let compiled = if wasm.ends_with(".so") { app } else { qbix_vm::compile(&app).unwrap() };
    println!("compiled in {:.1} s, {:.1} MB", begun.elapsed().as_secs_f64(), compiled.len() as f64 / 1e6);
    let file = folder.join("app.run");
    std::fs::write(&file, compiled).unwrap();
    // SAFETY: just compiled.
    let mut vm = unsafe { qbix_vm::Vm::open(&file, &its, |_| {}) }.unwrap();
    let mut engine = Engine::new(|_| {});
    // The timer, a solve held and let go of, then each of the pages along the bottom.
    let mut script: Vec<(u32, Pos2, TouchPhase)> = vec![(60, pos2(196.0, 640.0), TouchPhase::Start), (115, pos2(196.0, 640.0), TouchPhase::End), (150, pos2(196.0, 500.0), TouchPhase::Start), (152, pos2(196.0, 500.0), TouchPhase::End)];
    for (i, x) in [113.0, 170.0, 227.0, 283.0].into_iter().enumerate() {
        let at = 220 + i as u32 * 70;
        script.extend([(at, pos2(x, 808.0), TouchPhase::Start), (at + 3, pos2(x, 808.0), TouchPhase::End)]);
    }
    let (mut same, mut seen, mut took, mut stills) = (0, 0, [Duration::ZERO; 2], vec![]);
    for frame in 0..520u32 {
        qbix_core::clock::advance(Duration::from_millis(16));
        let mut raw = RawInput { time: Some(frame as f64 * 0.016), screen_rect: Some(Rect::from_min_size(Pos2::ZERO, SIZE)), max_texture_side: Some(4096), events: script.iter().filter(|s| s.0 == frame).flat_map(|s| touch(s.1, s.2)).collect(), ..Default::default() };
        raw.viewports.entry(ViewportId::ROOT).or_default().native_pixels_per_point = Some(2.0);
        let given = || Given { raw: raw.clone(), came: vec![], seen: true, may_stay: false };
        let begun = Instant::now();
        let mut made = engine.frame(given());
        took[0] += begun.elapsed();
        made.textures.clear();
        let begun = Instant::now();
        let mut f = vm.frame(&given()).unwrap();
        took[1] += begun.elapsed();
        f.drawn.textures.clear();
        let triangles = made.triangles.unwrap();
        seen += 1;
        let is = alike(vm.layer(), &triangles);
        same += is as u32;
        // Each page once still, before the next press.
        if [55, 145, 215, 285, 355, 425, 519].contains(&frame) { stills.push((frame, is, triangles.len())) }
        // What the threads give comes to both.
        std::thread::sleep(Duration::from_millis(if frame % 70 < 4 { 60 } else { 2 }));
    }
    vm.close();
    println!("{same} of {seen} frames the same; compiled in {:.2} ms a frame, as WebAssembly {:.2} ms", took[0].as_secs_f64() * 1000.0 / seen as f64, took[1].as_secs_f64() * 1000.0 / seen as f64);
    drop(engine);
    // Both kept the solve.
    let solves = |f: &std::path::Path| qbix_core::store::Store::open(f).solves.iter().map(|s| s.time_ms).collect::<Vec<_>>();
    let (a, b) = (solves(&own), solves(&its));
    let _ = std::fs::remove_dir_all(&folder);
    assert!(stills.iter().all(|s| s.1), "a page at rest differs: {stills:?}");
    assert!(a.len() == 1 && a == b, "{a:?} {b:?}");
}
