//! A path that is not valid UTF-8 must give a clear error, not a panic.
#![cfg(unix)]

use std::ffi::OsStr;
use std::os::unix::ffi::OsStrExt;
use std::process::Command;

#[test]
fn reports_an_argument_that_is_not_utf8() {
    let output = Command::new(env!("CARGO_BIN_EXE_ow"))
        .arg("run")
        .arg(OsStr::from_bytes(b"bad\xff.ow"))
        .output()
        .expect("could not start ow");

    assert_eq!(output.status.code(), Some(1));
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(
        stderr.contains("not valid UTF-8"),
        "unexpected message: {stderr}"
    );
}
