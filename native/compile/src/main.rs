//! Compiles the app for a phone's processor, as the phone would: what the APK carries, which so opens at once.
//!
//!   cargo run -p qbix-compile --features cross -- target/app.wasm aarch64-linux-android out.so
fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let [wasm, target, to] = &args[..] else { panic!("qbix-compile app.wasm target out") };
    let compiled = qbix_compile::compile_for(target, &std::fs::read(wasm).expect("the app")).expect("it compiles");
    std::fs::write(to, &compiled).expect("written");
    println!("{to} ({:.1} MB)", compiled.len() as f64 / 1e6);
}
