//! WebAssembly exports for the OpenWork playground page.
//!
//! Hand-written C ABI, no wasm-bindgen: the page allocates buffers
//! with `ow_alloc`, writes the source (and the `input()` lines) into
//! linear memory, calls `ow_run`, and reads back a length-prefixed
//! UTF-8 result. The result starts with `OK\n` followed by everything
//! the program printed, or `ERR\n` followed by the error (with line
//! number) and whatever was printed before it.
//!
//! The playground runtime is deliberately reduced: no filesystem, no
//! network (`http_*` is a clear error), no notifications, no kv/db,
//! no secrets. `input()` reads from the page's input field, and
//! `random()` is seeded by the page so each run differs.

#![allow(unsafe_code)]

use std::io::Cursor;

use openwork_framework::{compile, Runtime};

/// Allocate `len` bytes the page can write into. Pair with `ow_free`.
#[no_mangle]
pub extern "C" fn ow_alloc(len: usize) -> *mut u8 {
    let mut buffer = Vec::<u8>::with_capacity(len.max(1));
    let pointer = buffer.as_mut_ptr();
    std::mem::forget(buffer);
    pointer
}

/// Free a buffer from `ow_alloc` (same length) or a result buffer
/// from `ow_run` (length + 4 for the prefix).
#[no_mangle]
pub extern "C" fn ow_free(pointer: *mut u8, len: usize) {
    if pointer.is_null() {
        return;
    }
    unsafe {
        drop(Vec::from_raw_parts(pointer, 0, len.max(1)));
    }
}

/// Run one `.ow` program. Returns a packed `(pointer << 32) | length`
/// to a buffer holding a little-endian u32 payload length followed by
/// the payload. Free it with `ow_free(pointer, length)`.
#[no_mangle]
pub extern "C" fn ow_run(
    source_pointer: *const u8,
    source_len: usize,
    input_pointer: *const u8,
    input_len: usize,
    seed_low: u32,
    seed_high: u32,
) -> u64 {
    let source = unsafe { read_text(source_pointer, source_len) };
    let input = unsafe { read_text(input_pointer, input_len) };
    let seed = (u64::from(seed_high) << 32) | u64::from(seed_low);
    let payload = run_program(&source, &input, seed);
    let mut buffer = Vec::with_capacity(payload.len() + 4);
    buffer.extend_from_slice(&(payload.len() as u32).to_le_bytes());
    buffer.extend_from_slice(payload.as_bytes());
    let length = buffer.len() as u64;
    let pointer = buffer.as_mut_ptr() as u64;
    std::mem::forget(buffer);
    (pointer << 32) | length
}

unsafe fn read_text(pointer: *const u8, len: usize) -> String {
    if pointer.is_null() || len == 0 {
        return String::new();
    }
    let bytes = unsafe { std::slice::from_raw_parts(pointer, len) };
    String::from_utf8_lossy(bytes).into_owned()
}

fn run_program(source: &str, input: &str, seed: u64) -> String {
    let program = match compile(source) {
        Ok(program) => program,
        Err(error) => return format!("ERR\n{}\n", format_error(&error)),
    };
    let mut output: Vec<u8> = Vec::new();
    let result = Runtime::default()
        .with_input(Box::new(Cursor::new(input.to_owned().into_bytes())))
        .with_random_seed(seed)
        .execute(&program, &[], &mut output);
    let printed = String::from_utf8_lossy(&output).into_owned();
    match result {
        Ok(()) => format!("OK\n{printed}"),
        Err(error) => format!("ERR\n{printed}{}\n", format_error(&error)),
    }
}

fn format_error(error: &openwork_framework::Error) -> String {
    if error.line > 0 {
        format!("error at line {}: {}", error.line, error.message)
    } else {
        format!("error: {}", error.message)
    }
}
