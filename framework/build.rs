fn main() {
    println!("cargo:rerun-if-changed=../c/logic.c");
    println!("cargo:rerun-if-changed=../c/logic.h");
    println!("cargo:rerun-if-changed=build.rs");
    // The web playground builds the framework for
    // wasm32-unknown-unknown, which has no C library headers for the
    // logic core. There `logic.rs` uses a pure-Rust implementation
    // with identical semantics instead (see the cfg there), so the C
    // file is not compiled at all.
    if std::env::var("CARGO_CFG_TARGET_ARCH").as_deref() == Ok("wasm32") {
        return;
    }
    cc::Build::new()
        .file("../c/logic.c")
        .include("../c")
        .warnings(true)
        .compile("owlogic");
}
