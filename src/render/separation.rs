//! Planar output from the page interpreter (docs/adr/0086).

use super::shading::Shading;
use super::{PageLayout, Paint, ProofPage, Renderer, Space, proof::SpotAlternate};
use crate::clip::Clip;
use crate::color::{ColorSpace, Device, MAX_PROFILE_BYTES, ProofProfile, Tint};
use crate::error::{Error, Result};
use crate::fixed::{Fixed, Matrix, div_round};
use crate::pdf::{Dict, Document, Object, Stream};
use crate::picture::{self, ContoneImage};
use crate::raster::{FillRule, Path, visit_coverage, visit_rows};
use crate::transparency as alpha;
use std::collections::{BTreeMap, BTreeSet};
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

#[derive(Clone, Copy, Default)]
struct ProcessPixel {
    ink: [u16; 4],
    alpha: u16,
}

/// A bounded isolated CMYK surface with straight ink amounts and shared alpha.
struct ProcessLayer {
    x0: usize,
    y0: usize,
    width: usize,
    height: usize,
    pixels: Vec<ProcessPixel>,
}

impl ProcessLayer {
    fn compose_at(&mut self, x: usize, y: usize, ink: [u16; 4], opacity: u16) {
        if opacity == 0
            || x < self.x0
            || y < self.y0
            || x - self.x0 >= self.width
            || y - self.y0 >= self.height
        {
            return;
        }
        let pixel = &mut self.pixels[(y - self.y0) * self.width + x - self.x0];
        (pixel.ink, pixel.alpha) = alpha::composite_normal(pixel.ink, pixel.alpha, ink, opacity);
    }
}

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

/// The plates that the components of a color space paint.
enum Colorants {
    /// Each plate with the index of its component. A component of `None`
    /// has no plate.
    Channels {
        plates: Vec<(Plate, usize)>,
        alternates: Vec<(Vec<u8>, SpotAlternate)>,
    },
    /// The one component paints every plate.
    All,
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
    /// The plates that may not knock out the others (docs/adr/0145).
    pub(super) unprinted: &'a BTreeSet<Vec<u8>>,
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
    unprinted: BTreeSet<Vec<u8>>,
    process_layers: Vec<ProcessLayer>,
    used_process_group: bool,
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
            unprinted: BTreeSet::new(),
            process_layers: Vec::new(),
            used_process_group: false,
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
        self.unprinted = policy.unprinted.clone();
        Ok(())
    }

    /// Whether the planes are for the plates of a RIP job.
    pub(super) fn in_production(&self) -> bool {
        self.production.is_some()
    }

    pub(super) fn in_process_group(&self) -> bool {
        !self.process_layers.is_empty()
    }

    pub(super) fn begin_process_group(
        &mut self,
        (x0, y0, x1, y1): (usize, usize, usize, usize),
    ) -> Result<()> {
        if self.planes.len() != 4 || self.reject_all {
            return Err(unsupported(
                "an isolated CMYK group with non-process plates",
            ));
        }
        let (width, height) = (x1.saturating_sub(x0), y1.saturating_sub(y0));
        let count = width.checked_mul(height).ok_or_else(too_large)?;
        let active_pixels: usize = self
            .process_layers
            .iter()
            .map(|layer| layer.pixels.len())
            .sum();
        if self.future_spots.len() + active_pixels + count > MAX_SAMPLES / 5 {
            return Err(too_large());
        }
        let mut pixels = Vec::new();
        pixels.try_reserve_exact(count).map_err(|_| too_large())?;
        pixels.resize(count, ProcessPixel::default());
        self.process_layers.push(ProcessLayer {
            x0,
            y0,
            width,
            height,
            pixels,
        });
        self.used_process_group = true;
        Ok(())
    }

    pub(super) fn end_process_group(&mut self, opacity: Option<u16>) {
        let layer = self.process_layers.pop().expect("the isolated CMYK layer");
        let Some(opacity) = opacity else { return };
        for (i, pixel) in layer.pixels.into_iter().enumerate() {
            let source_alpha = alpha::mul(pixel.alpha, opacity);
            if source_alpha == 0 {
                continue;
            }
            let (x, y) = (layer.x0 + i % layer.width, layer.y0 + i / layer.width);
            if let Some(parent) = self.process_layers.last_mut() {
                parent.compose_at(x, y, pixel.ink, source_alpha);
            } else {
                let index = y * self.width + x;
                for (plane, ink) in self.planes.values_mut().zip(pixel.ink) {
                    blend(
                        &mut plane[index],
                        ink,
                        i128::from(source_alpha),
                        i128::from(alpha::ONE),
                    );
                }
            }
        }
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

    fn add_spots<T>(
        &mut self,
        values: &[(Plate, T)],
        alternates: &[(Vec<u8>, SpotAlternate)],
    ) -> Result<()> {
        if self.used_process_group && !alternates.is_empty() {
            return Err(unsupported(
                "an isolated CMYK group with non-process plates",
            ));
        }
        for (name, alternate) in alternates {
            if let Some(production) = &self.production {
                let declared = production.get(name).ok_or_else(|| {
                    Error::new(format!(
                        "undeclared production plate {}",
                        String::from_utf8_lossy(name)
                    ))
                })?;
                if alternate.component != 0 || !declared.same_plate_definition(&alternate.tint) {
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
        Ok(())
    }

    /// The error of an operation on these plates, or on all of them for
    /// `None`, if it may not touch the output of the job.
    fn forbidden<'a>(
        &self,
        plates: Option<impl Iterator<Item = &'a Plate>>,
        overprint: bool,
    ) -> Option<Error> {
        let Some(mut plates) = plates else {
            return self.reject_all.then(all_on_finishes);
        };
        if overprint {
            return None;
        }
        plates.find_map(|plate| match plate {
            Plate::Spot(name) if self.unprinted.contains(name) => Some(Error::new(format!(
                "plate {} is not printed and knocks out the other plates; it must overprint",
                String::from_utf8_lossy(name)
            ))),
            _ => None,
        })
    }

    fn targets(&mut self, ink: &Ink, overprint: bool, nonzero: bool) -> Vec<(&mut [u16], u16)> {
        let rest = match ink {
            Ink::All(value) => Some(*value),
            _ => (!overprint).then_some(0),
        };
        self.select(rest, |plate| match ink {
            Ink::All(v) => Some(*v),
            Ink::Channels {
                values,
                direct_cmyk,
                ..
            } => match values.iter().find(|(key, _)| key == plate) {
                Some((_, 0)) if overprint && nonzero && *direct_cmyk => None,
                Some((_, v)) => Some(*v),
                None => rest,
            },
        })
    }

    /// The planes that a painting operation changes, each with what
    /// `target` gives for its plate; `rest` is that of the plates that have
    /// not appeared yet.
    fn select<T>(
        &mut self,
        rest: Option<T>,
        target: impl Fn(&Plate) -> Option<T>,
    ) -> Vec<(&mut [u16], T)> {
        let mut targets: Vec<_> = self
            .planes
            .iter_mut()
            .filter_map(|(plate, samples)| {
                target(plate).map(|value| (samples.as_mut_slice(), value))
            })
            .collect();
        targets.extend(rest.map(|value| (self.future_spots.as_mut_slice(), value)));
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

pub(super) fn check_page_group(doc: &Document, page: &Dict) -> Result<()> {
    let Some(group) = doc.get_dict(page, "Group")? else {
        return Ok(());
    };
    if doc.get(&group, "S")?.as_ref().and_then(Object::as_name) != Some(b"Transparency") {
        return Ok(());
    }
    let compatible = match doc.get(&group, "CS")? {
        None => true,
        Some(color) => matches!(
            ColorSpace::load_for_proof(doc, &color, &mut Default::default())?,
            ColorSpace::Device(Device::Cmyk)
        ),
    };
    if !compatible || doc.get(&group, "K")? == Some(Object::Bool(true)) {
        return Err(unsupported(
            "a page group with a non-CMYK color space or knockout",
        ));
    }
    Ok(())
}

pub(crate) fn catalog_output_profile(doc: &Document) -> Result<Vec<u8>> {
    selected_profile(&doc.catalog()?, doc)?
        .ok_or_else(|| Error::new("no PDF/X output intent for page separations"))
}

pub(super) fn profile(
    doc: &Document,
    page: &Dict,
    explicit: Option<&[u8]>,
) -> Result<ProofProfile> {
    if let Some(bytes) = explicit {
        return ProofProfile::parse(bytes);
    }
    let chosen = match selected_profile(page, doc)? {
        Some(profile) => profile,
        None => catalog_output_profile(doc)?,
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
                match self.tint_colorants(tint, device_n)? {
                    None => return Ok(None),
                    Some(Colorants::All) => Ink::All(alpha::from_fixed(values[0])),
                    Some(Colorants::Channels { plates, alternates }) => Ink::Channels {
                        values: plates
                            .into_iter()
                            .map(|(plate, i)| (plate, alpha::from_fixed(values[i])))
                            .collect(),
                        alternates,
                        direct_cmyk: false,
                    },
                }
            }
            _ => {
                let xyz = space.proof_xyz(values, &output.profile)?;
                Ink::process(output.profile.xyz_to_cmyk(xyz)?, false)
            }
        };
        Ok(Some(Paint::Ink(Arc::new(ink))))
    }

    /// The plates of a Separation or a DeviceN space: none if every
    /// colorant is `None`.
    fn tint_colorants(&self, tint: &Arc<Tint>, device_n: bool) -> Result<Option<Colorants>> {
        if !device_n && tint.names()[0] == b"All" {
            return Ok(Some(Colorants::All));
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
        let mut plates = Vec::new();
        let mut alternates = Vec::new();
        for (component, name) in tint.names().iter().enumerate() {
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
                    match ColorSpace::load_for_proof(self.doc, entry, &mut Default::default())? {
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
            plates.push((plate, component));
        }
        Ok((!plates.is_empty()).then_some(Colorants::Channels { plates, alternates }))
    }

    /// Paints an axial or a radial shading placed by `matrix` on the plates
    /// of its components, over the clip (docs/adr/0142).
    pub(super) fn shade_plates(&mut self, shading: &Shading, matrix: Matrix) -> Result<()> {
        if let Some(kind) = shading.type_without_plates() {
            return Err(unsupported(&format!("a shading of type {kind}")));
        }
        let colorants = match shading.space() {
            ColorSpace::Device(Device::Cmyk) => {
                if self.device_color_space(Device::Cmyk)? != ColorSpace::Device(Device::Cmyk) {
                    return Err(unsupported("a DeviceCMYK shading with DefaultCMYK"));
                }
                Some(Colorants::Channels {
                    plates: (0..4).map(Plate::Process).zip(0..).collect(),
                    alternates: Vec::new(),
                })
            }
            ColorSpace::Separation(tint) => self.tint_colorants(tint, false)?,
            ColorSpace::DeviceN(tint) => self.tint_colorants(tint, true)?,
            _ => {
                return Err(unsupported(
                    "a shading color space other than DeviceCMYK, Separation and DeviceN",
                ));
            }
        };
        let clip = self.state.clip.map(|i| self.clips.get(i));
        let output = self.separation.as_mut().expect("the planar target");
        let (width, height) = (output.width, output.height);
        let size = (width, height);
        let bounds = clip
            .map_or(Some((0, 0, width, height)), Clip::bounds)
            .unwrap_or_default();
        let Some(colorants) = colorants else {
            return shading.visit(matrix, size, (0, 0, 0, 0), &|_, _| true, &mut |_, _, _| {
                Ok(())
            });
        };
        if let Colorants::Channels { plates, alternates } = &colorants {
            output.add_spots(plates, alternates)?;
        }
        let component = |plate: &Plate| match &colorants {
            Colorants::All => Some(0),
            Colorants::Channels { plates, .. } => plates
                .iter()
                .find_map(|(key, i)| (key == plate).then_some(*i)),
        };
        let opacity = i128::from(self.state.fill_alpha);
        let coverage = |x, y| i128::from(clip.map_or(255, |clip| clip.value(x, y))) * opacity;
        let covers = |x, y| clip.is_none_or(|clip| clip.value(x, y) > 0);
        let ink = |components: &[Fixed], i: Option<usize>| {
            i.map_or(0, |i| alpha::from_fixed(components[i]))
        };
        if let Some(layer) = output.process_layers.last_mut() {
            let sources = [0, 1, 2, 3].map(|i| component(&Plate::Process(i)));
            return shading.visit(matrix, size, bounds, &covers, &mut |x, y, components| {
                let a = div_round(coverage(x, y), 255) as u16;
                layer.compose_at(x, y, sources.map(|i| ink(components, i)), a);
                Ok(())
            });
        }
        let all = matches!(colorants, Colorants::All);
        let mut forbidden = output.forbidden(
            match &colorants {
                Colorants::All => None,
                Colorants::Channels { plates, .. } => Some(plates.iter().map(|(plate, _)| plate)),
            },
            self.state.overprint.fill,
        );
        // A shading selects every component of its space, even under OPM 1
        // (ISO 32000-1 8.6.7). The plates of no component are erased unless
        // the operation overprints.
        let erased = (!self.state.overprint.fill).then_some(None);
        let rest = if all { Some(Some(0)) } else { erased };
        let mut targets = output.select(rest, |plate| component(plate).map(Some).or(erased));
        shading.visit(matrix, size, bounds, &covers, &mut |x, y, components| {
            let a = coverage(x, y);
            if a == 0 {
                return Ok(());
            }
            if let Some(error) = forbidden.take() {
                return Err(error);
            }
            for (samples, i) in &mut targets {
                blend(
                    &mut samples[y * width + x],
                    ink(components, *i),
                    a,
                    255 * 65535,
                );
            }
            Ok(())
        })
    }

    pub(super) fn sampled_image(&mut self, stream: &Stream) -> Result<()> {
        let visible = stream
            .dict
            .get(b"OC".as_slice())
            .map(|oc| self.optional_visible(oc))
            .transpose()?
            .unwrap_or(true);
        if !self.paints() || !visible {
            let picture = picture::load_with(self.doc, stream, self.state.rendering)?;
            return self.within_optional(visible, |renderer| renderer.place(&picture));
        }
        let unit = [Fixed::ZERO, Fixed::ZERO, Fixed::ONE, Fixed::ONE];
        let corners = self.quad_of(unit)?;
        if crate::raster::signed_area(&corners) == 0 {
            return Ok(());
        }
        if self
            .separation
            .as_ref()
            .is_some_and(Separation::in_process_group)
            && stream.dict.contains_key(b"SMask".as_slice())
        {
            return Err(unsupported("an image soft mask in an isolated CMYK group"));
        }
        let source = self
            .doc
            .get(&stream.dict, "ColorSpace")?
            .ok_or_else(|| Error::new("an image without ColorSpace"))?;
        let space = if let Some(device) = source.as_name().and_then(Device::from_name) {
            self.device_color_space(device)?
        } else {
            ColorSpace::load_for_proof(self.doc, &source, &mut self.functions)?
        };
        let output = self.separation.as_ref().expect("the planar target");
        let image = ContoneImage::load(self.doc, stream, space, &output.profile)?;
        let Some(mapping) = image.mapping(&self.state.ctm)? else {
            return Ok(());
        };
        let quad = std::mem::take(&mut self.quad);
        let result = self.painting(false, |renderer| {
            let clip = renderer.state.clip.map(|i| renderer.clips.get(i));
            let output = renderer.separation.as_mut().expect("the planar target");
            let (width, height) = (output.width, output.height);
            if let Some(layer) = output.process_layers.last_mut() {
                visit_rows(
                    &quad,
                    FillRule::NonZero,
                    width,
                    height,
                    &mut renderer.scratch,
                    |y, x0, alphas| {
                        if crate::stop::requested() {
                            return;
                        }
                        let (range, clips) = match clip {
                            None => (x0..x0 + alphas.len(), None),
                            Some(c) => match c.span(y, x0, x0 + alphas.len()) {
                                Some((range, clips)) => (range, Some(clips)),
                                None => return,
                            },
                        };
                        let alphas = &alphas[range.start - x0..range.end - x0];
                        image.visit_span(
                            &mapping,
                            y,
                            range.start,
                            alphas,
                            clips,
                            |x, coverage, c, ink, mask| {
                                let shape = i128::from(coverage) * i128::from(c) * i128::from(mask);
                                let a = div_round(
                                    shape * i128::from(renderer.state.fill_alpha),
                                    255 * 255 * 255,
                                ) as u16;
                                layer.compose_at(x, y, ink, a);
                            },
                        );
                    },
                );
                return Ok(());
            }
            // An image selects all four process components, even under OPM 1.
            let ink = Ink::process([0; 4], false);
            let mut targets = output.targets(&ink, renderer.state.overprint.fill, false);
            visit_rows(
                &quad,
                FillRule::NonZero,
                width,
                height,
                &mut renderer.scratch,
                |y, x0, alphas| {
                    if crate::stop::requested() {
                        return;
                    }
                    let (range, clips) = match clip {
                        None => (x0..x0 + alphas.len(), None),
                        Some(c) => match c.span(y, x0, x0 + alphas.len()) {
                            Some((range, clips)) => (range, Some(clips)),
                            None => return,
                        },
                    };
                    let alphas = &alphas[range.start - x0..range.end - x0];
                    let total = 255 * 255 * 255 * 65535;
                    image.visit_span(
                        &mapping,
                        y,
                        range.start,
                        alphas,
                        clips,
                        |x, a, c, sample, mask| {
                            let a = i128::from(a)
                                * i128::from(c)
                                * i128::from(mask)
                                * i128::from(renderer.state.fill_alpha);
                            let i = y * width + x;
                            for (k, (samples, _)) in targets.iter_mut().enumerate() {
                                let target = sample.get(k).copied().unwrap_or(0);
                                blend(&mut samples[i], target, a, total);
                            }
                        },
                    );
                },
            );
            Ok(())
        });
        self.quad = quad;
        result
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
        if let Ink::Channels {
            values, alternates, ..
        } = ink
        {
            output.add_spots(values, alternates)?;
        }
        let (op, opacity) = if output.stroke {
            (self.state.overprint.stroke, self.state.stroke_alpha)
        } else {
            (self.state.overprint.fill, self.state.fill_alpha)
        };
        let width = output.width;
        let height = output.height;
        if let Some(layer) = output.process_layers.last_mut() {
            let color = match ink {
                Ink::All(value) => [*value; 4],
                Ink::Channels { values, .. } => std::array::from_fn(|i| {
                    values
                        .iter()
                        .find_map(|(plate, value)| {
                            (*plate == Plate::Process(i as u8)).then_some(*value)
                        })
                        .unwrap_or(0)
                }),
            };
            visit_coverage(
                path,
                rule,
                width,
                height,
                &mut self.scratch,
                |x, y, coverage| {
                    let shape = i128::from(coverage) * i128::from(clip_sample(clip, x, y));
                    let a = div_round(shape * i128::from(opacity), 255 * 255) as u16;
                    layer.compose_at(x, y, color, a);
                },
            );
            return Ok(());
        }
        let forbidden = output.forbidden(
            match ink {
                Ink::All(_) => None,
                Ink::Channels { values, .. } => Some(values.iter().map(|(plate, _)| plate)),
            },
            op,
        );
        let mut covered = false;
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
            if forbidden.is_some() && a != 0 {
                covered = true;
                return;
            }
            let total = 255 * 255 * 65535;
            let i = y * width + x;
            for (samples, target) in &mut targets {
                blend(&mut samples[i], *target, a, total);
            }
        });
        forbidden.filter(|_| covered).map_or(Ok(()), Err)
    }
}

fn all_on_finishes() -> Error {
    Error::new("Separation All touches the output of a job with finishing plates")
}

fn clip_sample(clip: Option<&Clip>, x: usize, y: usize) -> u8 {
    clip.map_or(255, |clip| clip.span(y, x, x + 1).map_or(0, |(_, a)| a[0]))
}

fn blend(sample: &mut u16, target: u16, a: i128, total: i128) {
    let next = a * i128::from(target) + (total - a) * i128::from(*sample);
    *sample = div_round(next, total) as u16;
}

#[cfg(test)]
mod adr0151_tests;
#[cfg(test)]
mod adr0153_tests;
#[cfg(test)]
mod shading_tests;
#[cfg(test)]
mod tests;
