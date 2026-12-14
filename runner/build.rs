use std::env;
use std::path::PathBuf;
use std::process::Command;

fn main() {
    let out_dir = env::var("OUT_DIR").expect("OUT_DIR not set");
    let manifest_dir = env::var("CARGO_MANIFEST_DIR").expect("CARGO_MANIFEST_DIR not set");
    let go_dir = PathBuf::from(&manifest_dir).join("..").join("go");
    let output = PathBuf::from(&out_dir).join("libowtranslate.a");

    let status = Command::new("go")
        .arg("build")
        .arg("-buildmode=c-archive")
        .arg("-o")
        .arg(&output)
        .arg("./cmd/ow-translate")
        .current_dir(&go_dir)
        .status()
        .expect("failed to start `go build` for the translator");
    if !status.success() {
        panic!("`go build -buildmode=c-archive` failed for the translator");
    }

    println!("cargo:rustc-link-search=native={}", out_dir);
    println!("cargo:rustc-link-lib=static=owtranslate");

    // Go runtime dependencies.
    let target_os = env::var("CARGO_CFG_TARGET_OS").unwrap_or_default();
    match target_os.as_str() {
        "linux" => {
            println!("cargo:rustc-link-lib=pthread");
            println!("cargo:rustc-link-lib=dl");
            println!("cargo:rustc-link-lib=m");
        }
        "android" => {
            // Termux on Android links against bionic with the same set of
            // system libraries as Linux.
            println!("cargo:rustc-link-lib=pthread");
            println!("cargo:rustc-link-lib=dl");
            println!("cargo:rustc-link-lib=m");
        }
        "macos" => {
            println!("cargo:rustc-link-lib=pthread");
        }
        "windows" => {
            println!("cargo:rustc-link-lib=ntdll");
            println!("cargo:rustc-link-lib=ws2_32");
            println!("cargo:rustc-link-lib=winmm");
        }
        _ => {}
    }

    // Re-run build if Go sources change.
    println!("cargo:rerun-if-changed={}", go_dir.join("go.mod").display());
    println!(
        "cargo:rerun-if-changed={}",
        go_dir.join("translator").display()
    );
    println!("cargo:rerun-if-changed={}", go_dir.join("cmd").display());
}
