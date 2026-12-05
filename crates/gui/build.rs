//! Gives the executable its icon.

use std::path::Path;

fn main() {
    let icon = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../assets/icon.res");
    println!("cargo::rerun-if-changed={}", icon.display());
    // The MSVC linker takes a compiled resource file as it is.
    if std::env::var("CARGO_CFG_TARGET_ENV").is_ok_and(|env| env == "msvc") {
        println!("cargo::rustc-link-arg-bins={}", icon.display());
    }
}
