use std::ffi::{CStr, CString};
use std::os::raw::c_char;

extern "C" {
    fn TranslateProject(dir: *const c_char) -> *mut c_char;
    fn LastError() -> *mut c_char;
    fn FreeString(value: *mut c_char);
    fn LastSelectedLanguage() -> *mut c_char;
    fn LastIgnoredLanguages() -> *mut c_char;
}

/// Return the language selected by the most recent translation.
pub(super) fn selected_language() -> Option<String> {
    unsafe {
        let ptr = LastSelectedLanguage();
        if ptr.is_null() {
            return None;
        }
        let text = CStr::from_ptr(ptr).to_string_lossy().into_owned();
        FreeString(ptr);
        if text.is_empty() {
            None
        } else {
            Some(text)
        }
    }
}

/// Return the languages that were present but not selected.
pub(super) fn ignored_languages() -> Option<String> {
    unsafe {
        let ptr = LastIgnoredLanguages();
        if ptr.is_null() {
            return None;
        }
        let text = CStr::from_ptr(ptr).to_string_lossy().into_owned();
        FreeString(ptr);
        if text.is_empty() {
            None
        } else {
            Some(text)
        }
    }
}

/// Create the `.ow` wrapper for a project by calling the Go translator
/// compiled into this binary as a static C library.
pub(super) fn create_wrapper(root: &std::path::Path) -> Result<String, String> {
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
