//! PDF functions of types 0, 2, 3 and 4 (ISO 32000-2 7.10, docs/adr/0065).
//!
//! A [`Function`] maps `m` inputs to `n` outputs in fixed-point numbers.
//! The color spaces use them as tint transforms; the shadings, the soft
//! masks and the transfer functions may use them too.

use crate::error::{Error, Result};
use crate::fixed::{Fixed, div_round, math, round_shift};
use crate::pdf::{Dict, Document, Object, Ref};
use std::collections::BTreeMap;
use std::sync::Arc;

mod bounds;
mod postscript;

/// The most levels of nested functions, the function itself included.
pub const MAX_DEPTH: usize = 8;
/// The most operations of one call of a type 4 function.
pub const MAX_OPERATIONS: usize = 1 << 16;
/// The most samples of a type 0 function.
pub const MAX_SAMPLES: usize = 1 << 24;

/// The error of a function beyond the limits.
pub fn too_complex() -> Error {
    Error::new("function too complex")
}

fn malformed(what: &str) -> Error {
    Error::new(format!("malformed {what} of a function"))
}

/// A PDF function.
#[derive(Debug, PartialEq, Eq)]
pub struct Function {
    domain: Vec<[Fixed; 2]>,
    range: Option<Vec<[Fixed; 2]>>,
    kind: Kind,
    /// The levels of nested functions, this one included.
    height: usize,
}

#[derive(Debug, PartialEq, Eq)]
enum Kind {
    Sampled(Sampled),
    Exponential {
        c0: Vec<Fixed>,
        c1: Vec<Fixed>,
        n: Fixed,
    },
    Stitching {
        functions: Vec<Arc<Function>>,
        bounds: Vec<Fixed>,
        encode: Vec<[Fixed; 2]>,
    },
    Calculator(postscript::Program),
}

/// The table of a type 0 function, kept packed as the stream holds it.
#[derive(Debug, PartialEq, Eq)]
struct Sampled {
    size: Vec<usize>,
    bits: u32,
    encode: Vec<[Fixed; 2]>,
    decode: Vec<[Fixed; 2]>,
    data: Vec<u8>,
}

/// The functions already read, by their object, so that a function that
/// many color spaces share is read once.
#[derive(Default)]
pub struct Cache(BTreeMap<Ref, Arc<Function>>);

impl Function {
    /// Reads a function: a dictionary of type 2 or 3, or a stream of type
    /// 0 or 4.
    pub fn load(doc: &Document, obj: &Object) -> Result<Arc<Function>> {
        Self::load_cached(doc, obj, &mut Cache::default())
    }

    /// [`Function::load`] that reuses and fills a cache.
    pub fn load_cached(doc: &Document, obj: &Object, cache: &mut Cache) -> Result<Arc<Function>> {
        load_at(doc, obj, cache, 1)
    }

    /// The number of inputs.
    pub fn inputs(&self) -> usize {
        self.domain.len()
    }

    /// The number of outputs.
    pub fn outputs(&self) -> usize {
        match &self.kind {
            Kind::Exponential { c0, .. } => c0.len(),
            Kind::Stitching { functions, .. } => functions[0].outputs(),
            Kind::Sampled(_) | Kind::Calculator(_) => self.range.as_ref().map_or(0, Vec::len),
        }
    }

    /// The outputs of the inputs, which are as many as
    /// [`Function::inputs`]. The inputs are clipped to the domain and the
    /// outputs to the range.
    pub fn eval(&self, inputs: &[Fixed]) -> Result<Vec<Fixed>> {
        if inputs.len() != self.inputs() {
            return Err(Error::new(format!(
                "a function of {} inputs called with {}",
                self.inputs(),
                inputs.len()
            )));
        }
        let x: Vec<Fixed> = inputs
            .iter()
            .zip(&self.domain)
            .map(|(&v, &[lo, hi])| v.clamp(lo, hi))
            .collect();
        let y = match &self.kind {
            Kind::Sampled(s) => s.eval(&x, &self.domain, self.outputs())?,
            Kind::Exponential { c0, c1, n } => {
                let p = math::pow(x[0], *n)?;
                c0.iter()
                    .zip(c1)
                    .map(|(&a, &b)| a.checked_add(p.checked_mul(b.checked_sub(a)?)?))
                    .collect::<Result<Vec<_>>>()?
            }
            Kind::Stitching {
                functions,
                bounds,
                encode,
            } => {
                let [d0, d1] = self.domain[0];
                let k = bounds.partition_point(|&b| b <= x[0]);
                let lo = if k == 0 { d0 } else { bounds[k - 1] };
                let hi = bounds.get(k).copied().unwrap_or(d1);
                let [e0, e1] = encode[k];
                functions[k].eval(&[interpolate(x[0], lo, hi, e0, e1)?])?
            }
            Kind::Calculator(program) => program.run(&x, self.outputs())?,
        };
        Ok(match &self.range {
            Some(range) => y
                .into_iter()
                .zip(range)
                .map(|(v, &[lo, hi])| v.clamp(lo, hi))
                .collect(),
            None => y,
        })
    }
}

/// `y0 + (x − x0) × (y1 − y0) / (x1 − x0)`, rounded once; `y0` if
/// `x0 = x1`.
pub fn interpolate(x: Fixed, x0: Fixed, x1: Fixed, y0: Fixed, y1: Fixed) -> Result<Fixed> {
    let dx = i128::from(x1.raw()) - i128::from(x0.raw());
    if dx == 0 {
        return Ok(y0);
    }
    let num = (i128::from(x.raw()) - i128::from(x0.raw()))
        .checked_mul(i128::from(y1.raw()) - i128::from(y0.raw()))
        .ok_or_else(Error::overflow)?;
    Fixed::from_wide(i128::from(y0.raw()) + div_round(num, dx))
}

fn load_at(doc: &Document, obj: &Object, cache: &mut Cache, depth: usize) -> Result<Arc<Function>> {
    if depth > MAX_DEPTH {
        return Err(too_complex());
    }
    let reference = match obj {
        Object::Ref(r) => Some(*r),
        _ => None,
    };
    if let Some(f) = reference.and_then(|r| cache.0.get(&r)) {
        return if depth + f.height - 1 > MAX_DEPTH {
            Err(too_complex())
        } else {
            Ok(f.clone())
        };
    }
    let f = Arc::new(read(doc, &doc.resolve(obj)?, cache, depth)?);
    if let Some(r) = reference {
        cache.0.insert(r, f.clone());
    }
    Ok(f)
}

fn numbers(doc: &Document, dict: &Dict, key: &str) -> Result<Option<Vec<Fixed>>> {
    match doc.get(dict, key)? {
        None => Ok(None),
        Some(Object::Array(a)) => a
            .iter()
            .map(|v| doc.number(v))
            .collect::<Result<_>>()
            .map(Some),
        Some(_) => Err(malformed(key)),
    }
}

fn pairs(values: Vec<Fixed>, key: &str) -> Result<Vec<[Fixed; 2]>> {
    let (pairs, rest) = values.as_chunks::<2>();
    if !rest.is_empty() {
        return Err(malformed(key));
    }
    Ok(pairs.to_vec())
}

fn read(doc: &Document, obj: &Object, cache: &mut Cache, depth: usize) -> Result<Function> {
    let (dict, stream) = match obj {
        Object::Dict(d) => (d, None),
        Object::Stream(s) => (&s.dict, Some(s)),
        other => {
            return Err(Error::new(format!(
                "a function is not a dictionary: {}",
                other.describe()
            )));
        }
    };
    let domain = pairs(
        numbers(doc, dict, "Domain")?.ok_or_else(|| malformed("Domain"))?,
        "Domain",
    )?;
    if domain.is_empty() || domain.iter().any(|[lo, hi]| lo > hi) {
        return Err(malformed("Domain"));
    }
    let range = numbers(doc, dict, "Range")?
        .map(|r| pairs(r, "Range"))
        .transpose()?;
    if range
        .as_ref()
        .is_some_and(|r| r.iter().any(|[lo, hi]| lo > hi))
    {
        return Err(malformed("Range"));
    }
    let kind = doc
        .get(dict, "FunctionType")?
        .ok_or_else(|| Error::new("a function without FunctionType"))?;
    let unsupported = || Error::new(format!("unsupported FunctionType {}", kind.describe()));
    let one_input = || {
        if domain.len() == 1 {
            Ok(())
        } else {
            Err(malformed("Domain"))
        }
    };
    let (kind, height) = match (kind.as_int(), stream) {
        (Some(0), Some(stream)) => {
            let range = range.as_ref().ok_or_else(|| malformed("Range"))?;
            let data = doc.stream_data(stream)?;
            (
                Kind::Sampled(Sampled::read(doc, dict, domain.len(), range, data)?),
                1,
            )
        }
        (Some(2), None) => {
            one_input()?;
            let c0 = numbers(doc, dict, "C0")?.unwrap_or_else(|| vec![Fixed::ZERO]);
            let c1 = numbers(doc, dict, "C1")?.unwrap_or_else(|| vec![Fixed::ONE]);
            if c0.len() != c1.len() || range.as_ref().is_some_and(|r| r.len() != c0.len()) {
                return Err(malformed("C0 or C1"));
            }
            let n = doc.number(
                &doc.get(dict, "N")?
                    .ok_or_else(|| Error::new("a function of type 2 without N"))?,
            )?;
            (Kind::Exponential { c0, c1, n }, 1)
        }
        (Some(3), None) => {
            one_input()?;
            let functions = match doc.get(dict, "Functions")? {
                Some(Object::Array(a)) if !a.is_empty() => a
                    .iter()
                    .map(|f| load_at(doc, f, cache, depth + 1))
                    .collect::<Result<Vec<_>>>()?,
                _ => return Err(malformed("Functions")),
            };
            let bounds = numbers(doc, dict, "Bounds")?.ok_or_else(|| malformed("Bounds"))?;
            let encode = pairs(
                numbers(doc, dict, "Encode")?.ok_or_else(|| malformed("Encode"))?,
                "Encode",
            )?;
            let [d0, d1] = domain[0];
            if bounds.len() + 1 != functions.len()
                || bounds.windows(2).any(|w| w[0] > w[1])
                || bounds.iter().any(|&b| b < d0 || b > d1)
            {
                return Err(malformed("Bounds"));
            }
            if encode.len() != functions.len() {
                return Err(malformed("Encode"));
            }
            let outputs = functions[0].outputs();
            if functions
                .iter()
                .any(|f| f.inputs() != 1 || f.outputs() != outputs)
            {
                return Err(malformed("Functions"));
            }
            let height = 1 + functions.iter().map(|f| f.height).max().unwrap_or(0);
            (
                Kind::Stitching {
                    functions,
                    bounds,
                    encode,
                },
                height,
            )
        }
        (Some(4), Some(stream)) => {
            if range.is_none() {
                return Err(malformed("Range"));
            }
            (
                Kind::Calculator(postscript::Program::parse(&doc.stream_data(stream)?)?),
                1,
            )
        }
        _ => return Err(unsupported()),
    };
    if depth + height - 1 > MAX_DEPTH {
        return Err(too_complex());
    }
    Ok(Function {
        domain,
        range,
        kind,
        height,
    })
}

impl Sampled {
    fn read(
        doc: &Document,
        dict: &Dict,
        inputs: usize,
        range: &[[Fixed; 2]],
        data: Vec<u8>,
    ) -> Result<Sampled> {
        let size = match doc.get(dict, "Size")? {
            Some(Object::Array(a)) if a.len() == inputs => a
                .iter()
                .map(|v| {
                    doc.resolve(v)?
                        .as_int()
                        .and_then(|n| usize::try_from(n).ok())
                        .filter(|&n| n > 0)
                        .ok_or_else(|| malformed("Size"))
                })
                .collect::<Result<Vec<_>>>()?,
            _ => return Err(malformed("Size")),
        };
        let samples = size
            .iter()
            .try_fold(1usize, |acc, &s| {
                acc.checked_mul(s).filter(|&v| v <= MAX_SAMPLES)
            })
            .ok_or_else(too_complex)?;
        let bits = match doc.get(dict, "BitsPerSample")?.and_then(|v| v.as_int()) {
            Some(b @ (1 | 2 | 4 | 8 | 12 | 16 | 24 | 32)) => b as u32,
            _ => return Err(malformed("BitsPerSample")),
        };
        // Order 3 is read as 1: the samples are interpolated linearly.
        if let Some(order) = doc.get(dict, "Order")?
            && !matches!(order.as_int(), Some(1 | 3))
        {
            return Err(malformed("Order"));
        }
        let encode = match numbers(doc, dict, "Encode")? {
            Some(e) => pairs(e, "Encode")?,
            None => size
                .iter()
                .map(|&s| Ok([Fixed::ZERO, Fixed::from_int(s as i64 - 1)?]))
                .collect::<Result<_>>()?,
        };
        let decode = match numbers(doc, dict, "Decode")? {
            Some(d) => pairs(d, "Decode")?,
            None => range.to_vec(),
        };
        if encode.len() != inputs {
            return Err(malformed("Encode"));
        }
        if decode.len() != range.len() {
            return Err(malformed("Decode"));
        }
        let needed = (samples as u128 * range.len() as u128 * u128::from(bits)).div_ceil(8);
        if (data.len() as u128) < needed {
            return Err(Error::new("a sampled function without enough samples"));
        }
        Ok(Sampled {
            size,
            bits,
            encode,
            decode,
            data,
        })
    }

    /// The `i`-th value of the table.
    fn sample(&self, i: usize) -> u64 {
        let bit = i * self.bits as usize;
        let window = (0..5).fold(0u64, |acc, k| {
            (acc << 8) | u64::from(self.data.get(bit / 8 + k).copied().unwrap_or(0))
        });
        let shift = 40 - (bit % 8) as u32 - self.bits;
        (window >> shift) & ((1u64 << self.bits) - 1)
    }

    fn eval(&self, x: &[Fixed], domain: &[[Fixed; 2]], outputs: usize) -> Result<Vec<Fixed>> {
        // In each dimension, the index of the sample below the encoded
        // input and the fraction past it.
        let positions = x
            .iter()
            .zip(domain)
            .zip(&self.encode)
            .zip(&self.size)
            .map(|(((&v, &[d0, d1]), &[e0, e1]), &size)| {
                position(interpolate(v, d0, d1, e0, e1)?, size)
            })
            .collect::<Result<Vec<_>>>()?;
        let strides: Vec<usize> = self
            .size
            .iter()
            .scan(outputs, |stride, &s| {
                let current = *stride;
                *stride *= s;
                Some(current)
            })
            .collect();
        (0..outputs)
            .map(|j| {
                let s = self.interpolate(&positions, &strides, 0, j);
                self.decoded(s, j)
            })
            .collect()
    }

    /// `s × (d1 − d0)` of the `Decode` of output `j`, if it fits.
    fn product(&self, s: i128, j: usize) -> Option<i128> {
        let [d0, d1] = self.decode[j];
        s.checked_mul(i128::from(d1.raw()) - i128::from(d0.raw()))
    }

    /// The value `s` of the table, in units of 2^-32 of a sample, in the
    /// `Decode` of output `j`.
    fn decoded(&self, s: i128, j: usize) -> Result<Fixed> {
        let [d0, d1] = self.decode[j];
        let max = (1i128 << self.bits) - 1;
        // d0 + s × (d1 − d0) / max, rounded once when the product fits, else
        // after the quotient s / max.
        let offset = match self.product(s, j) {
            Some(p) => div_round(p, max << 32),
            None => {
                let t = Fixed::from_wide(div_round(s, max))?;
                i128::from(t.checked_mul(d1.checked_sub(d0)?)?.raw())
            }
        };
        Fixed::from_wide(i128::from(d0.raw()) + offset)
    }

    /// The table interpolated in the dimensions from `d`, at the offset
    /// `base`, in units of 2^-32 of a sample.
    fn interpolate(
        &self,
        positions: &[(usize, i64)],
        strides: &[usize],
        d: usize,
        base: usize,
    ) -> i128 {
        let Some(&(index, fraction)) = positions.get(d) else {
            return i128::from(self.sample(base)) << 32;
        };
        let at = base + index * strides[d];
        let v0 = self.interpolate(positions, strides, d + 1, at);
        if fraction == 0 {
            return v0;
        }
        let v1 = self.interpolate(positions, strides, d + 1, at + strides[d]);
        v0 + round_shift((v1 - v0) * i128::from(fraction), 32)
    }
}

/// The index of the sample below the encoded input `e`, clipped to the
/// table, and the fraction past it in units of 2^-32.
fn position(e: Fixed, size: usize) -> Result<(usize, i64)> {
    let e = e.clamp(Fixed::ZERO, Fixed::from_int(size as i64 - 1)?);
    let index = e.floor() as usize;
    if index + 1 >= size {
        return Ok((size - 1, 0));
    }
    Ok((index, e.raw() & 0xffff_ffff))
}

#[cfg(test)]
mod tests;
