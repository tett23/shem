//! Type 1 glyph outlines and local subroutines (ADRs 0051 and 0052).
//! See Adobe Type 1 Font Format, sections 6.2–6.4 and chapter 8.

use std::collections::BTreeMap;

use crate::error::{Error, Result};
use crate::fixed::Fixed;
use crate::font::Segment;

const MAX_STACK: usize = 24;
const MAX_DEPTH: usize = 10;
const MAX_STEPS: usize = 65_536;
const ZERO: Fixed = Fixed::ZERO;

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) struct Metrics {
    pub(super) sidebearing: [Fixed; 2],
    advance: [Fixed; 2],
}

pub(super) struct Seac {
    pub(super) accent_x: Fixed,
    pub(super) offset: [Fixed; 2],
    pub(super) base: u8,
    pub(super) accent: u8,
}

pub(super) struct Glyph {
    pub(super) metrics: Metrics,
    pub(super) segments: Vec<Segment>,
    pub(super) seac: Option<Seac>,
}

pub(super) fn decode(
    code: &[u8],
    subrs: &BTreeMap<usize, Vec<u8>>,
    steps: &mut usize,
) -> Result<Glyph> {
    let mut interpreter = Interpreter {
        stack: Vec::with_capacity(MAX_STACK),
        subrs,
        segments: Vec::new(),
        x: ZERO,
        y: ZERO,
        metrics: None,
        contour_open: false,
        steps,
    };
    let seac = interpreter.run(code, 0)?;
    Ok(Glyph {
        metrics: interpreter.metrics()?,
        segments: interpreter.segments,
        seac,
    })
}

struct Interpreter<'a> {
    stack: Vec<Fixed>,
    subrs: &'a BTreeMap<usize, Vec<u8>>,
    segments: Vec<Segment>,
    x: Fixed,
    y: Fixed,
    metrics: Option<Metrics>,
    contour_open: bool,
    steps: &'a mut usize,
}

fn malformed(reason: &str) -> Error {
    Error::new(format!("malformed Type 1 charstring: {reason}"))
}

fn read<const N: usize>(code: &mut &[u8]) -> Result<[u8; N]> {
    let (bytes, rest) = code
        .split_first_chunk::<N>()
        .ok_or_else(|| malformed("truncated operand or operator"))?;
    *code = rest;
    Ok(*bytes)
}

fn number(first: u8, code: &mut &[u8]) -> Result<Fixed> {
    let first = i32::from(first);
    let value = match first {
        32..=246 => first - 139,
        247..=250 => (first - 247) * 256 + i32::from(read::<1>(code)?[0]) + 108,
        251..=254 => -(first - 251) * 256 - i32::from(read::<1>(code)?[0]) - 108,
        255 => i32::from_be_bytes(read(code)?),
        _ => unreachable!("the operator ranges are handled before reading a number"),
    };
    Ok(Fixed::from_raw(i64::from(value) << 32))
}

impl Interpreter<'_> {
    fn run(&mut self, mut code: &[u8], depth: usize) -> Result<Option<Seac>> {
        while let Some((&first, rest)) = code.split_first() {
            *self.steps += 1;
            if *self.steps > MAX_STEPS {
                return Err(Error::new(format!(
                    "charstring longer than {MAX_STEPS} steps"
                )));
            }
            code = rest;
            match first {
                32..=255 => {
                    if self.stack.len() == MAX_STACK {
                        return Err(malformed("operand stack exceeds 24 entries"));
                    }
                    self.stack.push(number(first, &mut code)?);
                }
                12 => {
                    let [op] = read(&mut code)?;
                    if op == 6 {
                        if depth != 0 || !code.is_empty() {
                            return Err(malformed("seac must be terminal in a glyph"));
                        }
                        return self.seac().map(Some);
                    }
                    self.escape(op)?;
                }
                13 => {
                    let [sbx, wx] = self.arguments()?;
                    self.set_metrics([sbx, ZERO], [wx, ZERO])?;
                }
                11 if depth != 0 && code.is_empty() => return Ok(None),
                14 if depth == 0 && code.is_empty() => {
                    self.metrics()?;
                    return self.arguments::<0>().map(|[]| None);
                }
                11 | 14 => return Err(malformed("misplaced return or endchar")),
                _ => {
                    self.metrics()?;
                    self.command(first, depth)?;
                }
            }
        }
        Err(malformed(if depth == 0 {
            "missing endchar"
        } else {
            "missing subroutine return"
        }))
    }

    fn arguments<const N: usize>(&mut self) -> Result<[Fixed; N]> {
        let args = self
            .stack
            .as_slice()
            .try_into()
            .map_err(|_| malformed("wrong number of operands"))?;
        self.stack.clear();
        Ok(args)
    }

    fn pop(&mut self) -> Result<Fixed> {
        self.stack
            .pop()
            .ok_or_else(|| malformed("operand stack underflow"))
    }

    fn metrics(&self) -> Result<Metrics> {
        self.metrics
            .ok_or_else(|| malformed("missing initial sidebearing"))
    }

    fn set_metrics(&mut self, sidebearing: [Fixed; 2], advance: [Fixed; 2]) -> Result<()> {
        if self.metrics.is_some() {
            return Err(malformed("repeated sidebearing"));
        }
        self.metrics = Some(Metrics {
            sidebearing,
            advance,
        });
        [self.x, self.y] = sidebearing;
        Ok(())
    }

    fn seac(&mut self) -> Result<Seac> {
        self.metrics()?;
        if !self.segments.is_empty() {
            return Err(malformed("seac must occur before drawing a path"));
        }
        let [accent_x, dx, dy, base, accent] = self.arguments()?;
        let code = |value: Fixed| {
            u8::try_from(value.floor())
                .ok()
                .filter(|_| value.raw() & 0xffff_ffff == 0)
                .ok_or_else(|| malformed("seac code must be an integer from 0 through 255"))
        };
        Ok(Seac {
            accent_x,
            offset: [dx, dy],
            base: code(base)?,
            accent: code(accent)?,
        })
    }

    fn advance(&mut self, dx: Fixed, dy: Fixed) -> Result<(Fixed, Fixed)> {
        self.x = self.x.checked_add(dx)?;
        self.y = self.y.checked_add(dy)?;
        Ok((self.x, self.y))
    }

    fn move_to(&mut self, dx: Fixed, dy: Fixed) -> Result<()> {
        let (x, y) = self.advance(dx, dy)?;
        self.segments.push(Segment::Move(x, y));
        self.contour_open = true;
        Ok(())
    }

    fn require_contour(&self) -> Result<()> {
        if self.contour_open {
            Ok(())
        } else {
            Err(malformed("path command without a preceding moveto"))
        }
    }

    fn line_to(&mut self, dx: Fixed, dy: Fixed) -> Result<()> {
        self.require_contour()?;
        let (x, y) = self.advance(dx, dy)?;
        self.segments.push(Segment::Line(x, y));
        Ok(())
    }

    fn curve_to(&mut self, deltas: [Fixed; 6]) -> Result<()> {
        self.require_contour()?;
        let [dx1, dy1, dx2, dy2, dx3, dy3] = deltas;
        let (x1, y1) = self.advance(dx1, dy1)?;
        let (x2, y2) = self.advance(dx2, dy2)?;
        let (x3, y3) = self.advance(dx3, dy3)?;
        self.segments.push(Segment::Curve([x1, y1, x2, y2, x3, y3]));
        Ok(())
    }

    fn call_subr(&mut self, depth: usize) -> Result<()> {
        if depth >= MAX_DEPTH {
            return Err(malformed("subroutine depth exceeds 10"));
        }
        let index = self.pop()?;
        let subr = usize::try_from(index.floor())
            .ok()
            .filter(|_| index.raw() & 0xffff_ffff == 0)
            .and_then(|index| self.subrs.get(&index))
            .map(Vec::as_slice)
            .ok_or_else(|| malformed("invalid or missing subroutine"))?;
        self.run(subr, depth + 1).map(|_| ())
    }

    fn command(&mut self, op: u8, depth: usize) -> Result<()> {
        match op {
            1 | 3 => self.arguments::<2>().map(|_| ()), // hstem, vstem
            4 => {
                let [dy] = self.arguments()?;
                self.move_to(ZERO, dy)
            }
            5 => {
                let [dx, dy] = self.arguments()?;
                self.line_to(dx, dy)
            }
            6 => {
                let [dx] = self.arguments()?;
                self.line_to(dx, ZERO)
            }
            7 => {
                let [dy] = self.arguments()?;
                self.line_to(ZERO, dy)
            }
            8 => {
                let args = self.arguments()?;
                self.curve_to(args)
            }
            9 => {
                self.arguments::<0>()?;
                self.require_contour()?;
                self.segments.push(Segment::Close);
                // The next relative move starts at the pre-close point.
                self.contour_open = false;
                Ok(())
            }
            10 => self.call_subr(depth),
            21 => {
                let [dx, dy] = self.arguments()?;
                self.move_to(dx, dy)
            }
            22 => {
                let [dx] = self.arguments()?;
                self.move_to(dx, ZERO)
            }
            30 => {
                let [dy1, dx2, dy2, dx3] = self.arguments()?;
                self.curve_to([ZERO, dy1, dx2, dy2, dx3, ZERO])
            }
            31 => {
                let [dx1, dx2, dy2, dy3] = self.arguments()?;
                self.curve_to([dx1, ZERO, dx2, dy2, ZERO, dy3])
            }
            _ => Err(Error::new(format!(
                "unsupported Type 1 charstring operator {op}"
            ))),
        }
    }

    fn escape(&mut self, op: u8) -> Result<()> {
        match op {
            0 => {
                self.metrics()?;
                self.arguments::<0>().map(|[]| ()) // dotsection
            }
            1 | 2 => {
                self.metrics()?;
                self.arguments::<6>().map(|_| ()) // vstem3, hstem3
            }
            7 => {
                let [sbx, sby, wx, wy] = self.arguments()?;
                self.set_metrics([sbx, sby], [wx, wy])
            }
            12 => {
                let divisor = self.pop()?;
                let dividend = self.pop()?;
                self.stack.push(dividend.checked_div(divisor)?);
                Ok(())
            }
            _ => {
                let name = match op {
                    16 => "callothersubr",
                    17 => "pop",
                    33 => "setcurrentpoint",
                    _ => {
                        return Err(Error::new(format!(
                            "unsupported Type 1 charstring operator 12 {op}"
                        )));
                    }
                };
                Err(Error::new(format!(
                    "unsupported Type 1 charstring operator {name}"
                )))
            }
        }
    }
}

#[cfg(test)]
mod tests;
