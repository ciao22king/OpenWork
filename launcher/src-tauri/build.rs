fn main() {
    println!("cargo:rustc-check-cfg=cfg(openwork_fdroid)");
    println!("cargo:rerun-if-env-changed=OW_FDROID");
    let fdroid = std::env::var("OW_FDROID")
        .map(|value| value == "1" || value.eq_ignore_ascii_case("true"))
        .unwrap_or(false);
    if fdroid {
        println!("cargo:rustc-cfg=openwork_fdroid");
    }
    tauri_build::build()
}
