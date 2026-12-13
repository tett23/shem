//! Planar output from the page interpreter (docs/adr/0086).

use super::{PageLayout, Paint, ProofPage, Renderer, Space, proof::SpotAlternate};
use crate::color::{ColorSpace, Device, MAX_PROFILE_BYTES, ProofProfile, Tint};
use crate::error::{Error, Result};
use crate::fixed::{Fixed, div_round};
use crate::pdf::{Dict, Document, Object, Page};
use crate::raster::{FillRule, Path, visit_coverage};
use crate::transparency as alpha;
use std::collections::BTreeMap;
use std::sync::Arc;

/// A plane of 16-bit ink samples in top-to-bottom row order.
#[derive(Debug, PartialEq, Eq)]
pub struct Plane {
    pub name: Vec<u8>,
    pub samples: Vec<u16>,
}

/// The planes of a page, with C, M, Y, K first and the named spots in byte order.
#[derive(Debug, PartialEq, Eq)]
pub struct Planar {
    pub width: usize,
    pub height: usize,
    pub planes: Vec<Plane>,
}

#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(super) enum Plate {
    Process(u8),
    Spot(Vec<u8>),
}

const PROCESS: [&[u8]; 4] = [b"Cyan", b"Magenta", b"Yellow", b"Black"];
const PROCESS_LABELS: [u8; 4] = *b"CMYK";

// All planes together are limited, including the backing plane used for All
// before the first paint of a spot colorant.
const MAX_SAMPLES: usize = 1 << 27;

#[derive(Clone, Debug)]
pub(super) enum Ink {
    Channels {
        values: Vec<(Plate, u16)>,
        alternates: Vec<(Vec<u8>, SpotAlternate)>,
        direct_cmyk: bool,
    },
    All(u16),
}

impl Ink {
    pub(super) fn black() -> Self {
        Self::process([0, 0, 0, 65535], false)
    }

    fn process(values: [u16; 4], direct_cmyk: bool) -> Self {
        let values = (0..4).map(Plate::Process).zip(values).collect();
        Self::Channels {
            values,
            alternates: Vec::new(),
            direct_cmyk,
        }
    }
}

#[derive(Clone, Copy, Default)]
pub(super) struct Overprint {
    pub fill: bool,
    pub stroke: bool,
    pub nonzero: bool,
}

pub(super) struct RipPolicy<'a> {
    pub(super) spots: &'a BTreeMap<Vec<u8>, Arc<Tint>>,
    pub(super) has_finishes: bool,
}

pub(super) struct Separation {
    width: usize,
    height: usize,
    planes: BTreeMap<Plate, Vec<u16>>,
    spots: BTreeMap<Vec<u8>, SpotAlternate>,
    future_spots: Vec<u16>,
    profile: ProofProfile,
    production: Option<BTreeMap<Vec<u8>, Arc<Tint>>>,
    reject_all: bool,
    pub(super) stroke: bool,
}

impl Separation {
    pub(super) fn new(layout: &PageLayout, profile: ProofProfile) -> Result<Self> {
        let pixels = layout
            .width
            .checked_mul(layout.height)
            .ok_or_else(Error::overflow)?;
        let fill = || buffer(pixels, 0);
        if pixels > MAX_SAMPLES / 5 {
            return Err(too_large());
        }
        Ok(Self {
            width: layout.width,
            height: layout.height,
            planes: (0..4)
                .map(|i| Ok((Plate::Process(i), fill()?)))
                .collect::<Result<_>>()?,
            future_spots: fill()?,
            spots: BTreeMap::new(),
            profile,
            production: None,
            reject_all: false,
            stroke: false,
        })
    }

    pub(super) fn configure_rip(&mut self, policy: RipPolicy<'_>) -> Result<()> {
        let count = self
            .planes
            .len()
            .checked_add(policy.spots.len())
            .and_then(|count| count.checked_add(1))
            .ok_or_else(too_large)?;
        let samples = self.future_spots.len();
        if samples > MAX_SAMPLES / count {
            return Err(too_large());
        }
        for name in policy.spots.keys() {
            self.planes
                .insert(Plate::Spot(name.clone()), buffer(samples, 0)?);
        }
        self.production = Some(policy.spots.clone());
        self.reject_all = policy.has_finishes;
        Ok(())
    }

    pub(super) fn finish(self) -> ProofPage {
        let planes = self
            .planes
            .into_iter()
            .map(|(plate, samples)| {
                let name = match plate {
                    Plate::Process(i) => vec![PROCESS_LABELS[usize::from(i)]],
                    Plate::Spot(name) => name,
                };
                Plane { name, samples }
            })
            .collect();
        ProofPage::new(
            Planar {
                width: self.width,
                height: self.height,
                planes,
            },
            self.profile,
            self.spots,
        )
    }

    fn add_spots(&mut self, ink: &Ink) -> Result<()> {
        if let Ink::Channels {
            values, alternates, ..
        } = ink
        {
            for (name, alternate) in alternates {
                if let Some(production) = &self.production {
                    let declared = production.get(name).ok_or_else(|| {
                        Error::new(format!(
                            "undeclared production plate {}",
                            String::from_utf8_lossy(name)
                        ))
                    })?;
                    if alternate.component != 0 || !declared.same_plate_definition(&alternate.tint)
                    {
                        return Err(Error::new(format!(
                            "conflicting Separation definitions for {}",
                            String::from_utf8_lossy(name)
                        )));
                    }
                }
                self.spots
                    .entry(name.clone())
                    .or_insert_with(|| alternate.clone());
            }
            for (plate, _) in values {
                if !self.planes.contains_key(plate) {
                    let count = self.planes.len() + 2;
                    if self.future_spots.len() > MAX_SAMPLES / count {
                        return Err(too_large());
                    }
                    let mut samples = Vec::new();
                    samples
                        .try_reserve_exact(self.future_spots.len())
                        .map_err(|_| too_large())?;
                    samples.extend_from_slice(&self.future_spots);
                    self.planes.insert(plate.clone(), samples);
                }
            }
        }
        Ok(())
    }

    fn targets(&mut self, ink: &Ink, overprint: bool, nonzero: bool) -> Vec<(&mut [u16], u16)> {
        let color = |plate: &Plate| match ink {
            Ink::All(v) => Some(*v),
            Ink::Channels {
                values,
                direct_cmyk,
                ..
            } => match values.iter().find(|(key, _)| key == plate) {
                Some((_, 0)) if overprint && nonzero && *direct_cmyk => None,
                Some((_, v)) => Some(*v),
                None => (!overprint).then_some(0),
            },
        };
        let mut targets: Vec<_> = self
            .planes
            .iter_mut()
            .filter_map(|(plate, samples)| {
                color(plate).map(|value| (samples.as_mut_slice(), value))
            })
            .collect();
        match ink {
            Ink::All(value) => targets.push((&mut self.future_spots, *value)),
            _ if !overprint => targets.push((&mut self.future_spots, 0)),
            _ => {}
        }
        targets
    }
}

fn too_large() -> Error {
    Error::new("the page separations exceed the sample limit")
}

fn buffer(count: usize, value: u16) -> Result<Vec<u16>> {
    let mut buffer = Vec::new();
    buffer.try_reserve_exact(count).map_err(|_| too_large())?;
    buffer.resize(count, value);
    Ok(buffer)
}

pub(super) fn unsupported(what: &str) -> Error {
    Error::new(format!("unsupported in page separations: {what}"))
}

fn selected_profile(dict: &Dict, doc: &Document) -> Result<Option<Vec<u8>>> {
    let Some(value) = doc.get(dict, "OutputIntents")? else {
        return Ok(None);
    };
    let Some(entries) = value.as_array() else {
        return Err(Error::new("OutputIntents is not an array"));
    };
    let mut chosen = None;
    for entry in entries {
        let Object::Dict(dict) = doc.resolve(entry)? else {
            return Err(Error::new("an output intent is not a dictionary"));
        };
        if doc.get(&dict, "S")?.as_ref().and_then(Object::as_name) == Some(b"GTS_PDFX") {
            if chosen.is_some() {
                return Err(Error::new(
                    "more than one PDF/X output intent at the selected level",
                ));
            }
            chosen = Some(dict);
        }
    }
    let Some(dict) = chosen else {
        return Ok(None);
    };
    match doc.get(&dict, "DestOutputProfile")? {
        Some(Object::Stream(profile)) => doc
            .stream_data_with_limit(&profile, MAX_PROFILE_BYTES)
            .map(Some),
        _ => Err(Error::new(
            "PDF/X output intent has no DestOutputProfile stream",
        )),
    }
}

pub(super) fn profile(
    doc: &Document,
    page: &Page,
    explicit: Option<&[u8]>,
) -> Result<ProofProfile> {
    if let Some(bytes) = explicit {
        return ProofProfile::parse(bytes);
    }
    let chosen = match selected_profile(&doc.page_dictionary(page)?, doc)? {
        Some(profile) => profile,
        None => selected_profile(&doc.catalog()?, doc)?
            .ok_or_else(|| Error::new("no PDF/X output intent for page separations"))?,
    };
    ProofProfile::parse(&chosen)
}

impl Renderer<'_> {
    pub(super) fn color_of(
        &self,
        space: &Space,
        op: &str,
        values: &[Fixed],
    ) -> Result<Option<Paint>> {
        let Some(output) = &self.separation else {
            return space.color(op, values, self.state.rendering);
        };
        let Space::Color(space) = space else {
            return Err(unsupported("pattern paint"));
        };
        if op.eq_ignore_ascii_case("sc")
            && matches!(space, ColorSpace::Separation(_) | ColorSpace::DeviceN(_))
        {
            return Err(Error::new(format!(
                "unsupported {op} with a tint color space"
            )));
        }
        if values.len() != space.components() {
            return Err(Error::new(format!(
                "{op} with {} components for a color space of {}",
                values.len(),
                space.components()
            )));
        }
        let ink = match space {
            ColorSpace::Device(Device::Cmyk) => {
                Ink::process([0, 1, 2, 3].map(|i| alpha::from_fixed(values[i])), true)
            }
            ColorSpace::Device(Device::Gray) => {
                let k = u16::MAX - alpha::from_fixed(values[0]);
                Ink::process([0, 0, 0, k], false)
            }
            ColorSpace::Separation(tint) | ColorSpace::DeviceN(tint) => {
                let device_n = matches!(space, ColorSpace::DeviceN(_));
                if !device_n && tint.names()[0] == b"All" {
                    return Ok(Some(Paint::Ink(Arc::new(Ink::All(alpha::from_fixed(
                        values[0],
                    ))))));
                }
                let mut reserved = BTreeMap::new();
                if device_n
                    && let Some(attributes) = tint.attributes()
                    && let Some(process) = self.doc.get_dict(attributes, "Process")?
                {
                    if self
                        .doc
                        .get(&process, "ColorSpace")?
                        .as_ref()
                        .and_then(Object::as_name)
                        != Some(b"DeviceCMYK")
                    {
                        return Err(unsupported(
                            "a DeviceN Process color space other than DeviceCMYK",
                        ));
                    }
                    let Some(Object::Array(names)) = self.doc.get(&process, "Components")? else {
                        return Err(Error::new("missing DeviceN Process Components"));
                    };
                    if names.len() != 4 {
                        return Err(Error::new("DeviceN Process needs four Components"));
                    }
                    for (i, name) in names.iter().enumerate() {
                        let Object::Name(name) = self.doc.resolve(name)? else {
                            return Err(Error::new("a DeviceN Process component is not a name"));
                        };
                        if reserved.insert(name, i as u8).is_some() {
                            return Err(Error::new("duplicate DeviceN Process component"));
                        }
                    }
                }
                let colorants = tint
                    .attributes()
                    .map(|dict| self.doc.get_dict(dict, "Colorants"))
                    .transpose()?
                    .flatten();
                let mut channels = Vec::new();
                let mut alternates = Vec::new();
                for (component, (name, value)) in tint.names().iter().zip(values).enumerate() {
                    if name == b"None" {
                        continue;
                    }
                    let process = reserved
                        .get(name)
                        .copied()
                        .or_else(|| PROCESS.iter().position(|&key| key == name).map(|i| i as u8));
                    let plate = if let Some(i) = process {
                        Plate::Process(i)
                    } else {
                        let entry = colorants.as_ref().and_then(|entries| entries.get(name));
                        let alternate = if let Some(entry) = entry {
                            match ColorSpace::load_for_proof(
                                self.doc,
                                entry,
                                &mut Default::default(),
                            )? {
                                ColorSpace::Separation(tint) if tint.names()[0] == *name => {
                                    SpotAlternate { tint, component: 0 }
                                }
                                _ => {
                                    return Err(Error::new(
                                        "a DeviceN Colorants entry must be the spot's Separation",
                                    ));
                                }
                            }
                        } else {
                            SpotAlternate {
                                tint: Arc::clone(tint),
                                component,
                            }
                        };
                        alternates.push((name.clone(), alternate));
                        Plate::Spot(name.clone())
                    };
                    channels.push((plate, alpha::from_fixed(*value)));
                }
                if channels.is_empty() {
                    return Ok(None);
                }
                Ink::Channels {
                    values: channels,
                    alternates,
                    direct_cmyk: false,
                }
            }
            _ => {
                let xyz = space.proof_xyz(values, &output.profile)?;
                Ink::process(output.profile.xyz_to_cmyk(xyz)?, false)
            }
        };
        Ok(Some(Paint::Ink(Arc::new(ink))))
    }

    pub(super) fn fill_ink(&mut self, path: &Path, rule: FillRule, ink: &Ink) -> Result<()> {
        if !self.paints() {
            return Ok(());
        }
        let clip = self.state.clip.map(|i| self.clips.get(i));
        let output = self
            .separation
            .as_mut()
            .expect("an ink paint has a planar target");
        output.add_spots(ink)?;
        let (op, opacity) = if output.stroke {
            (self.state.overprint.stroke, self.state.stroke_alpha)
        } else {
            (self.state.overprint.fill, self.state.fill_alpha)
        };
        let width = output.width;
        let height = output.height;
        let forbidden_all = output.reject_all && matches!(ink, Ink::All(_));
        let mut covered_all = false;
        let mut targets = output.targets(ink, op, self.state.overprint.nonzero);
        visit_coverage(path, rule, width, height, &mut self.scratch, |x, y, a| {
            let clip_alpha = match clip {
                Some(clip) => clip.span(y, x, x + 1).map_or(0, |(_, a)| a[0]),
                None => 255,
            };
            if clip_alpha == 0 || opacity == 0 {
                return;
            }
            let a = i128::from(a) * i128::from(clip_alpha) * i128::from(opacity);
            if forbidden_all && a != 0 {
                covered_all = true;
                return;
            }
            let total = 255 * 255 * 65535;
            let i = y * width + x;
            for (samples, target) in &mut targets {
                let next = a * i128::from(*target) + (total - a) * i128::from(samples[i]);
                samples[i] = div_round(next, total) as u16;
            }
        });
        if covered_all {
            return Err(Error::new(
                "Separation All touches the output of a job with finishing plates",
            ));
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests;
