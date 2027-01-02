//! shem: a deterministic PDF rasterizer.
//!
//! v0.1 reads the subset of PDF that the current Golem writes
//! (docs/adr/0001, docs/adr/0002). The rendering uses integer and
//! fixed-point arithmetic only, so that its output is the same on every
//! machine.

pub mod ccitt;
pub mod cli;
pub mod clip;
pub mod color;
pub mod content;
pub(crate) mod crypto;
pub mod delivery_evidence;
pub mod diff;
pub mod error;
pub mod fixed;
pub mod flate;
pub mod font;
pub mod function;
pub mod image;
pub mod jbig2;
pub mod jpeg;
pub mod jpx;
pub(crate) mod json;
pub mod mq;
pub mod offset;
pub mod optional;
pub mod parallel;
pub mod pdf;
pub mod picture;
pub mod png;
pub mod profile;
pub mod raster;
pub mod render;
pub mod rip;
pub mod rip_input;
pub mod rip_preview;
pub(crate) mod stop;
pub mod text;
pub mod transparency;
pub mod wasm;

/// The encrypted PDFs of the tests (docs/adr/0063), shared by the unit
/// tests of the crate.
#[cfg(test)]
#[path = "../tests/common/pdfcrypt.rs"]
mod pdfcrypt;

#[cfg(test)]
mod tests {
    #[test]
    fn adr0118_i1_debug_checks_enabled() {
        const {
            assert!(
                cfg!(debug_assertions),
                "debug_assertions must remain enabled in [profile.test]"
            );
        }
        let overflowed = std::panic::catch_unwind(|| {
            let max = std::hint::black_box(u8::MAX);
            let one = std::hint::black_box(1u8);
            let _ = max + one;
        });
        assert!(
            overflowed.is_err(),
            "overflow-checks must remain enabled in [profile.test]"
        );
    }
}
