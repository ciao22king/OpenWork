//! A reader that closes the pipe early, as in `ow check app.ow | head`, must
//! end the command quietly instead of panicking with exit code 101.

use std::io::Write;
use std::process::{Command, Stdio};

fn status_with_closed_stdout(args: &[&str]) -> i32 {
    let mut child = Command::new(env!("CARGO_BIN_EXE_ow"))
        .args(args)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .expect("could not start ow");
    // Close the read end at once. The command writes to a closed pipe.
    drop(child.stdout.take());
    child
        .wait()
        .expect("could not wait for ow")
        .code()
        .unwrap_or(-1)
}

fn sample_app(name: &str) -> std::path::PathBuf {
    let path = std::env::temp_dir().join(format!("openwork-pipe-{}-{name}.ow", std::process::id()));
    let mut file = std::fs::File::create(&path).unwrap();
    writeln!(file, "print \"hello\"").unwrap();
    path
}

#[test]
fn prints_quietly_when_the_reader_closes_the_pipe() {
    assert_eq!(status_with_closed_stdout(&["--help"]), 0);
    assert_eq!(status_with_closed_stdout(&["--version"]), 0);

    let app = sample_app("check");
    let status = status_with_closed_stdout(&["check", app.to_str().unwrap()]);
    let _ = std::fs::remove_file(&app);
    assert_eq!(status, 0);

    let app = sample_app("run");
    let status = status_with_closed_stdout(&["run", app.to_str().unwrap()]);
    let _ = std::fs::remove_file(&app);
    assert_eq!(status, 0);
}
