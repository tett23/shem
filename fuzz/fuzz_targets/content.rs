#![no_main]

//! The fuzz target `content` (docs/adr/0081). Its body is in
//! tests/fuzz/targets.rs, which the regression tests also include.

#[allow(dead_code)]
#[path = "../../tests/fuzz/targets.rs"]
mod targets;

libfuzzer_sys::fuzz_target!(|data: &[u8]| {
    let _ = targets::content(data);
});
