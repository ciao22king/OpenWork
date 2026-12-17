use std::env;
use std::path::PathBuf;
use std::process::Command;

fn android_clang(target: &str, arch: &str) -> Option<String> {
    let underscored_target = target.replace('-', "_");
    let upper_target = underscored_target.to_uppercase();
    let names = [
        format!("CC_{target}"),
        format!("CC_{underscored_target}"),
        format!("CC_{upper_target}"),
        format!("CC_{arch}_linux_android"),
        format!("CC_{}", arch.to_uppercase() + "_LINUX_ANDROID"),
        "CC".to_string(),
    ];
    for name in names {
        if let Ok(value) = env::var(&name) {
            if !value.trim().is_empty() {
                return Some(value);
            }
        }
    }

    let wrapper = match arch {
        "aarch64" => "aarch64-linux-android24-clang",
        "arm" => "armv7a-linux-androideabi24-clang",
        "x86_64" => "x86_64-linux-android24-clang",
        "x86" => "i686-linux-android24-clang",
        _ => return None,
    };
    let host = if cfg!(target_os = "macos") {
        "darwin-x86_64"
    } else if cfg!(target_os = "windows") {
        "windows-x86_64"
    } else {
        "linux-x86_64"
    };
    for key in ["NDK_HOME", "ANDROID_NDK_HOME", "ANDROID_NDK_ROOT"] {
        if let Ok(ndk) = env::var(key) {
            let candidate = PathBuf::from(ndk)
                .join("toolchains")
                .join("llvm")
                .join("prebuilt")
                .join(host)
                .join("bin")
                .join(wrapper);
            if candidate.is_file() {
                return Some(candidate.to_string_lossy().into_owned());
            }
        }
    }
    None
}

fn main() {
    let out_dir = env::var("OUT_DIR").expect("OUT_DIR not set");
    let manifest_dir = env::var("CARGO_MANIFEST_DIR").expect("CARGO_MANIFEST_DIR not set");
    let go_dir = PathBuf::from(&manifest_dir).join("..").join("go");
    let target_os = env::var("CARGO_CFG_TARGET_OS").unwrap_or_default();

    if target_os == "android" {
        // Go on Android cannot build a c-archive. Build a standalone
        // executable and embed it in the runner instead. The 32-bit Android
        // targets need cgo for PIE linking, so use the NDK C compiler for
        // every ABI. NDK r28+ also aligns the executable for 16 KB pages.
        let arch = env::var("CARGO_CFG_TARGET_ARCH").unwrap_or_default();
        let target = env::var("TARGET").unwrap_or_default();
        let goarch = match arch.as_str() {
            "aarch64" => "arm64",
            "arm" => "arm",
            "x86_64" => "amd64",
            "x86" => "386",
            "" => "",
            other => panic!("unsupported Android architecture for the translator: {other}"),
        };
        let compiler = android_clang(&target, &arch)
            .unwrap_or_else(|| panic!("no Android C compiler configured for {target}"));
        let binary = PathBuf::from(&out_dir).join("ow-translate");
        let mut cmd = Command::new("go");
        cmd.arg("build")
            .arg("-trimpath")
            .arg("-ldflags=-s -w")
            .arg("-o")
            .arg(&binary)
            .arg("./cmd/ow-translate")
            .current_dir(&go_dir)
            .env("GOOS", "android")
            .env("GOARCH", goarch)
            .env("CGO_ENABLED", "1")
            .env("CC", &compiler);
        if arch == "arm" {
            cmd.env("GOARM", "7");
        }
        let status = cmd
            .status()
            .expect("failed to start `go build` for the translator");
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
