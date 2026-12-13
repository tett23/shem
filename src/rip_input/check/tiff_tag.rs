use std::fmt::Write;
use std::num::NonZeroU32;

use crate::json::{self, Value as Json};
use crate::rip_input::tiff::{Format, Layout};

/// A selected attribute of a decoded plate TIFF.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TagValue {
    Width(NonZeroU32),
    Height(NonZeroU32),
    Dpi(NonZeroU32),
    BitsPerSample(u16),
    WhiteIsZero,
    BlackIsZero,
}

impl TagValue {
    pub(super) fn from_json(value: &Json) -> Option<Self> {
        let fields = json::fields(value, &["tag", "value"])?;
        let value = &fields["value"];
        let positive = || NonZeroU32::new(value.integer()?);
        Some(match fields["tag"].text()? {
            "width" => Self::Width(positive()?),
            "height" => Self::Height(positive()?),
            "dpi" => Self::Dpi(positive()?),
            "bitsPerSample" => {
                let bits @ (1 | 8 | 16) = value.integer()? else {
                    return None;
                };
                Self::BitsPerSample(bits)
            }
            "photometricInterpretation" => match value.text()? {
                "whiteIsZero" => Self::WhiteIsZero,
                "blackIsZero" => Self::BlackIsZero,
                _ => return None,
            },
            _ => return None,
        })
    }

    pub(super) fn write_json(self, out: &mut String) {
        let (tag, number) = match self {
            Self::Width(value) => ("width", value.get()),
            Self::Height(value) => ("height", value.get()),
            Self::Dpi(value) => ("dpi", value.get()),
            Self::BitsPerSample(value) => ("bitsPerSample", u32::from(value)),
            Self::WhiteIsZero | Self::BlackIsZero => {
                let polarity = if self == Self::WhiteIsZero {
                    "whiteIsZero"
                } else {
                    "blackIsZero"
                };
                write!(
                    out,
                    r#"{{"tag":"photometricInterpretation","value":"{polarity}"}}"#
                )
                .unwrap();
                return;
            }
        };
        write!(out, r#"{{"tag":"{tag}","value":{number}}}"#).unwrap();
    }

    pub(super) fn observe(self, layout: Layout) -> Self {
        let positive = |value| NonZeroU32::new(value).expect("reader verified TIFF layout");
        match self {
            Self::Width(_) => Self::Width(positive(layout.width)),
            Self::Height(_) => Self::Height(positive(layout.height)),
            Self::Dpi(_) => Self::Dpi(positive(layout.dpi)),
            Self::BitsPerSample(_) => Self::BitsPerSample(layout.format.bits()),
            Self::WhiteIsZero | Self::BlackIsZero => match layout.format {
                Format::Screen1 => Self::WhiteIsZero,
                Format::Gray8 | Format::Gray16 => Self::BlackIsZero,
            },
        }
    }
}
