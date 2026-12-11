fn main() {
    println!("cargo:rerun-if-changed=../c/logic.c");
    println!("cargo:rerun-if-changed=../c/logic.h");
    println!("cargo:rerun-if-changed=build.rs");
    cc::Build::new()
        .file("../c/logic.c")
        .include("../c")
        .warnings(true)
        .compile("owlogic");
}
