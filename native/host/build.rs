//! Builds the app (native/ui) to WebAssembly, the one the host ships: in a target folder of its own, so that this
//! cargo does not wait on the one running this script.
use std::path::PathBuf;
use std::process::Command;

fn main() {
    let manifest = PathBuf::from(std::env::var("CARGO_MANIFEST_DIR").unwrap());
    let target = std::env::var_os("CARGO_TARGET_DIR").map(PathBuf::from).unwrap_or_else(|| manifest.join("../target")).join("ui");
    let mut cargo = Command::new(std::env::var("CARGO").unwrap());
    cargo.args(["build", "-p", "qbix-ui", "--release", "--target", "wasm32-unknown-unknown"]).env("CARGO_TARGET_DIR", &target).current_dir(&manifest);
    for (key, _) in std::env::vars_os() {
        let key = key.to_string_lossy();
        if key.starts_with("CARGO_ENCODED_RUSTFLAGS") || key == "RUSTFLAGS" || key.starts_with("CARGO_TARGET_") || key.starts_with("CARGO_BUILD_") || key == "TARGET" {
            cargo.env_remove(&*key);
        }
    }
    assert!(cargo.status().expect("cargo runs").success(), "the app (native/ui) does not build");
    let wasm = target.join("wasm32-unknown-unknown/release/qbix_ui.wasm");
    println!("cargo:rustc-env=QBIX_UI_WASM={}", wasm.display());
    for path in ["../ui", "../../scrambler/src", "../app/assets/fonts"] {
        println!("cargo:rerun-if-changed={path}");
    }
    println!("cargo:rerun-if-env-changed=QBIX_BUILD");
}
