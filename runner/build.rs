use std::env;
use std::path::PathBuf;
use std::process::Command;

fn main() {
    let out_dir = env::var("OUT_DIR").expect("OUT_DIR not set");
    let manifest_dir = env::var("CARGO_MANIFEST_DIR").expect("CARGO_MANIFEST_DIR not set");
    let go_dir = PathBuf::from(&manifest_dir).join("..").join("go");
    let target_os = env::var("CARGO_CFG_TARGET_OS").unwrap_or_default();

    if target_os == "android" {
        // Go on Android cannot build a c-archive. Build a standalone
        // executable and embed it in the runner instead. The CLI sources are
        // pure Go when CGO is disabled, so the NDK C compiler is not needed.
        let arch = env::var("CARGO_CFG_TARGET_ARCH").unwrap_or_default();
        let goarch = match arch.as_str() {
            "aarch64" => "arm64",
            "arm" => "arm",
            "x86_64" => "amd64",
            "x86" => "386",
            "" => "",
            other => panic!("unsupported Android architecture for the translator: {other}"),
        };
        let binary = PathBuf::from(&out_dir).join("ow-translate");
        let mut cmd = Command::new("go");
        cmd.arg("build")
            .arg("-trimpath")
            .arg("-ldflags")
            .arg("-s -w")
            .arg("-o")
            .arg(&binary)
            .arg("./cmd/ow-translate")
            .current_dir(&go_dir)
            .env("GOOS", "android")
            .env("GOARCH", goarch)
            .env("CGO_ENABLED", "0");
        if arch == "arm" {
            cmd.env("GOARM", "7");
        }
        let status = cmd.status().expect("failed to start `go build` for the translator");
        if !status.success() {
            panic!("`go build` failed for the translator");
        }
    } else {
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
        match target_os.as_str() {
            "linux" => {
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
    }

    // Re-run build if Go sources change.
    println!("cargo:rerun-if-changed={}", go_dir.join("go.mod").display());
    println!(
        "cargo:rerun-if-changed={}",
        go_dir.join("translator").display()
    );
    println!("cargo:rerun-if-changed={}", go_dir.join("cmd").display());
}
