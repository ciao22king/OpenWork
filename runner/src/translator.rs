use std::path::Path;

#[cfg(not(target_os = "android"))]
use std::ffi::{CStr, CString};
#[cfg(not(target_os = "android"))]
use std::os::raw::c_char;

#[cfg(not(target_os = "android"))]
extern "C" {
    fn TranslateProject(dir: *const c_char) -> *mut c_char;
    fn LastError() -> *mut c_char;
    fn FreeString(value: *mut c_char);
    fn LastSelectedLanguage() -> *mut c_char;
    fn LastIgnoredLanguages() -> *mut c_char;
}

#[cfg(not(target_os = "android"))]
fn take_string(pointer: *mut c_char) -> Option<String> {
    if pointer.is_null() {
        return None;
    }
    let text = unsafe { CStr::from_ptr(pointer).to_string_lossy().into_owned() };
    unsafe { FreeString(pointer) };
    if text.is_empty() {
        None
    } else {
        Some(text)
    }
}

/// Last project translated, used on Android where the translator runs as a
/// separate process and keeps no state between calls.
#[cfg(target_os = "android")]
static LAST_ROOT: std::sync::Mutex<Option<std::path::PathBuf>> = std::sync::Mutex::new(None);

/// Return the language selected by the most recent translation.
pub(super) fn selected_language() -> Option<String> {
    #[cfg(not(target_os = "android"))]
    {
        unsafe { take_string(LastSelectedLanguage()) }
    }
    #[cfg(target_os = "android")]
    {
        let root = LAST_ROOT.lock().ok()?.clone()?;
        run_translator(&root, Some("--selected-language"))
            .ok()
            .map(|text| text.trim().to_owned())
            .filter(|text| !text.is_empty())
    }
}

/// Return the languages that were present but not selected.
pub(super) fn ignored_languages() -> Option<String> {
    #[cfg(not(target_os = "android"))]
    {
        unsafe { take_string(LastIgnoredLanguages()) }
    }
    #[cfg(target_os = "android")]
    {
        let root = LAST_ROOT.lock().ok()?.clone()?;
        run_translator(&root, Some("--ignored-languages"))
            .ok()
            .map(|text| text.trim().to_owned())
            .filter(|text| !text.is_empty())
    }
}

/// Create the `.ow` wrapper for a project by calling the Go translator
/// compiled into this binary as a static C library (or, on Android, as an
/// embedded executable that Go can build there).
pub(super) fn create_wrapper(root: &Path) -> Result<String, String> {
    #[cfg(not(target_os = "android"))]
    {
        let root_str = root.to_string_lossy();
        let dir = CString::new(root_str.as_bytes())
            .map_err(|_| "project path contains a NUL byte".to_owned())?;
        let result = unsafe { TranslateProject(dir.as_ptr()) };
        if result.is_null() {
            let message = unsafe {
                let ptr = LastError();
                if ptr.is_null() {
                    "the Go translator failed".to_owned()
                } else {
                    let text = CStr::from_ptr(ptr).to_string_lossy().into_owned();
                    FreeString(ptr);
                    text
                }
            };
            return Err(message);
        }
        let wrapper = unsafe { CStr::from_ptr(result).to_string_lossy().into_owned() };
        unsafe { FreeString(result) };
        Ok(wrapper)
    }
    #[cfg(target_os = "android")]
    {
        if let Ok(mut last) = LAST_ROOT.lock() {
            *last = Some(root.to_path_buf());
        }
        run_translator(root, None)
    }
}

/// Look for the translator next to this executable. On Android the Launcher
/// packages `ow` and the translator as native libraries so the system lets
/// them run from the read-only native library folder.
#[cfg(target_os = "android")]
fn bundled_translator() -> Option<std::path::PathBuf> {
    let exe = std::env::current_exe().ok()?;
    let folder = exe.parent()?;
    for name in ["libow_translate.so", "ow-translate"] {
        let candidate = folder.join(name);
        if candidate.is_file() {
            return Some(candidate);
        }
    }
    None
}

/// Run the embedded Go translator on Android, where `go build -buildmode=c-archive`
/// is not supported.
#[cfg(target_os = "android")]
fn run_translator(root: &Path, flag: Option<&str>) -> Result<String, String> {
    use std::io::Write;
    use std::process::Command;

    const BINARY: &[u8] = include_bytes!(concat!(env!("OUT_DIR"), "/ow-translate"));

    let program = if let Some(bundled) = bundled_translator() {
        bundled
    } else {
        let folder = std::env::temp_dir().join("openwork-translator");
        std::fs::create_dir_all(&folder)
            .map_err(|error| format!("cannot create translator folder: {error}"))?;
        let program = folder.join(format!("ow-translate-{}", BINARY.len()));
        if !program.exists() {
            let temporary = folder.join(format!("ow-translate-{}.tmp", BINARY.len()));
            let mut file = std::fs::File::create(&temporary)
                .map_err(|error| format!("cannot write translator: {error}"))?;
            file.write_all(BINARY)
                .map_err(|error| format!("cannot write translator: {error}"))?;
            drop(file);
            {
                use std::os::unix::fs::PermissionsExt;
                std::fs::set_permissions(&temporary, std::fs::Permissions::from_mode(0o755))
                    .map_err(|error| format!("cannot make translator executable: {error}"))?;
            }
            std::fs::rename(&temporary, &program)
                .map_err(|error| format!("cannot place translator: {error}"))?;
        }
        program
    };

    let mut command = Command::new(&program);
    if let Some(flag) = flag {
        command.arg(flag);
    }
    let output = command
        .arg(root.as_os_str())
        .output()
        .map_err(|error| format!("cannot start ow-translate: {error}"))?;
    if !output.status.success() {
        let message = String::from_utf8_lossy(&output.stderr).trim().to_owned();
        return Err(if message.is_empty() {
            "the Go translator failed".to_owned()
        } else {
            message
        });
    }
    Ok(String::from_utf8_lossy(&output.stdout).into_owned())
}

#[cfg(test)]
mod tests {
    use super::create_wrapper;
    use std::path::Path;

    #[test]
    fn reports_a_missing_directory() {
        let error = create_wrapper(Path::new("/definitely-missing-openwork-project")).unwrap_err();
        assert!(!error.is_empty());
    }

    #[test]
    fn reports_a_path_with_a_nul_byte() {
        let error = create_wrapper(Path::new("foo\0bar")).unwrap_err();
        assert!(error.contains("NUL"));
    }

    #[test]
    fn translates_a_small_project() {
        let directory = std::env::temp_dir().join("openwork-ffi-translate-test");
        let _ = std::fs::remove_dir_all(&directory);
        std::fs::create_dir_all(&directory).unwrap();
        std::fs::write(directory.join("a.py"), "print('hi')\n").unwrap();
        let wrapper = create_wrapper(&directory).unwrap();
        assert!(wrapper.contains("let project = "));
        assert!(wrapper.contains("print \"  a.py\""));
        let _ = std::fs::remove_dir_all(&directory);
    }
}
