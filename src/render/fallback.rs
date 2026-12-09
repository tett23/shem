//! Planning and replaying static substitutions (ADR 0053).

use std::fmt;
use std::iter::Peekable;

use super::{Renderer, stroke_margin};
use crate::clip::Clip;
use crate::content::Op;
use crate::error::{Error, Result, UnsupportedFeature};
use crate::fixed::{Fixed, Matrix};
use crate::picture::Mapping;
use crate::raster::{Canvas, FillRule, Path, Point, Scratch, signed_area, stroke_into};

const HALF_LINE: i64 = 128;
const UNIT_SQUARE: [Fixed; 4] = [Fixed::ZERO, Fixed::ZERO, Fixed::ONE, Fixed::ONE];

#[derive(Default)]
pub(super) enum Marking {
    #[default]
    Strict,
    Collect(Plan),
    Replay(Peekable<std::vec::IntoIter<Replacement>>),
    WholePage,
}

#[derive(Default)]
pub(super) struct Plan {
    replacements: Vec<Replacement>,
    whole_page: bool,
}

pub(super) struct Replacement {
    operation: usize,
    offset: usize,
    object: Option<u32>,
    feature: UnsupportedFeature,
    area: Area,
}

enum Area {
    Empty,
    Region([Point; 4]),
    Page,
}

#[derive(Debug)]
pub(crate) struct FallbackNotice {
    diagnostic: Error,
    whole_page: bool,
    /// The page of the session and the operator, which order the notice
    /// among the other warnings of the page (docs/adr/0067).
    pub(super) page: usize,
    pub(super) operation: usize,
}

impl fmt::Display for FallbackNotice {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let scope = if self.whole_page { "page" } else { "region" };
        write!(f, "{} ({scope} substituted)", self.diagnostic)
    }
}

impl Plan {
    pub(super) fn replay(self) -> Marking {
        if self.whole_page {
            Marking::WholePage
        } else if self.replacements.is_empty() {
            Marking::Strict
        } else {
            Marking::Replay(self.replacements.into_iter().peekable())
        }
    }

    pub(super) fn notices(
        &self,
        page: usize,
        index: usize,
    ) -> impl Iterator<Item = FallbackNotice> + '_ {
        self.replacements
            .iter()
            .filter(|event| !matches!(event.area, Area::Empty))
            .map(move |event| {
                let mut diagnostic = Error::new(format!("unsupported {}", event.feature))
                    .at_page(page)
                    .at_offset(event.offset);
                if let Some(object) = event.object {
                    diagnostic = diagnostic.at_object(object);
                }
                FallbackNotice {
                    diagnostic,
                    whole_page: self.whole_page,
                    page: index,
                    operation: event.operation,
                }
            })
    }
}

impl Marking {
    pub(super) fn collecting(&self) -> bool {
        matches!(self, Self::Collect(_))
    }

    pub(super) fn finish(&mut self, width: usize, height: usize) -> Result<()> {
        match self {
            Self::Collect(plan) if plan.whole_page => whole_page_corners(width, height).map(|_| ()),
            Self::Replay(events) => match events.peek() {
                Some(_) => Err(Error::new("the substitution plan does not match the page")),
                None => Ok(()),
            },
            _ => Ok(()),
        }
    }
}

impl Renderer<'_> {
    pub(super) fn dispatch(&mut self, op: &Op<'_>) -> Result<()> {
        if !matches!(self.marking, Marking::Strict) {
            self.op_number += 1;
            self.op_offset = op.offset;
        }
        if let Marking::Replay(events) = &mut self.marking
            && events
                .peek()
                .is_some_and(|event| event.operation == self.op_number)
        {
            if let Area::Region(corners) = events.next().unwrap().area {
                let clip = self.state.clip.map(|i| self.clips.get(i));
                paint_marker(&mut self.canvas, &mut self.scratch, clip, corners);
            }
            return Ok(());
        }
        self.op(&op.operator).map_err(|e| e.at_offset(op.offset))
    }

    pub(super) fn mark_image(
        &mut self,
        feature: UnsupportedFeature,
        object: Option<u32>,
        width: usize,
        height: usize,
    ) -> Result<()> {
        let corners = self.quad_of(UNIT_SQUARE)?;
        let area = if signed_area(&corners) == 0
            || Mapping::new(&self.state.ctm, width, height, None)?.is_none()
        {
            Area::Empty
        } else {
            self.visible_region(corners)?
        };
        self.record(feature, object, area);
        Ok(())
    }

    pub(super) fn mark_mesh(
        &mut self,
        feature: UnsupportedFeature,
        object: Option<u32>,
        bounds: Option<[Fixed; 4]>,
    ) -> Result<()> {
        let area = if singular(self.state.ctm) {
            Area::Empty
        } else if let Some(bounds) = bounds {
            let corners = self.quad_of(bounds)?;
            self.visible_region(corners)?
        } else if let Some((corners, _)) = self.form_bounds {
            self.visible_region(corners)?
        } else if self
            .state
            .clip
            .is_some_and(|i| self.clips.get(i).is_empty())
        {
            Area::Empty
        } else {
            Area::Page
        };
        self.record(feature, object, area);
        Ok(())
    }

    fn record(&mut self, feature: UnsupportedFeature, object: Option<u32>, area: Area) {
        // Hidden optional content paints no marker (docs/adr/0074).
        let area = if self.hidden_from.is_some() {
            Area::Empty
        } else {
            area
        };
        let Marking::Collect(plan) = &mut self.marking else {
            unreachable!("substitutions are only recorded in preflight");
        };
        plan.whole_page |= matches!(area, Area::Page);
        plan.replacements.push(Replacement {
            feature,
            object: object.or(self.form_bounds.and_then(|(_, object)| object)),
            operation: self.op_number,
            offset: self.op_offset,
            area,
        });
    }

    fn visible_region(&self, corners: [Point; 4]) -> Result<Area> {
        if signed_area(&corners) == 0 {
            return Ok(Area::Empty);
        }
        let bounds = match self.state.clip {
            Some(i) => self.clips.get(i).bounds(),
            None => Some((0, 0, self.width, self.height)),
        };
        let Some((x0, y0, x1, y1)) = bounds else {
            return Ok(Area::Empty);
        };
        let subpixels = |v: usize| (v as i64) * i64::from(crate::raster::ONE);
        if corners.iter().all(|&(x, _)| i64::from(x) <= subpixels(x0))
            || corners.iter().all(|&(_, y)| i64::from(y) <= subpixels(y0))
            || corners.iter().all(|&(x, _)| i64::from(x) >= subpixels(x1))
            || corners.iter().all(|&(_, y)| i64::from(y) >= subpixels(y1))
        {
            return Ok(Area::Empty);
        }
        check_corners(corners)?;
        Ok(Area::Region(corners))
    }
}

fn singular(matrix: Matrix) -> bool {
    let [a, b, c, d] = [matrix.a, matrix.b, matrix.c, matrix.d].map(|v| i128::from(v.raw()));
    a * d == b * c
}

fn check_corners(corners: [Point; 4]) -> Result<()> {
    let reach = i64::from(i32::MAX) - stroke_margin(HALF_LINE);
    if corners
        .iter()
        .any(|&(x, y)| i64::from(x).abs().max(i64::from(y).abs()) > reach)
    {
        return Err(Error::overflow());
    }
    Ok(())
}

fn whole_page_corners(width: usize, height: usize) -> Result<[Point; 4]> {
    let size = |n: usize| {
        i32::try_from((n as i64) * i64::from(crate::raster::ONE)).map_err(|_| Error::overflow())
    };
    let (w, h) = (size(width)?, size(height)?);
    let corners = [(0, 0), (w, 0), (w, h), (0, h)];
    check_corners(corners)?;
    Ok(corners)
}

pub(super) fn paint_whole_page(
    canvas: &mut Canvas,
    scratch: &mut Scratch,
    width: usize,
    height: usize,
) -> Result<()> {
    let corners = whole_page_corners(width, height)?;
    canvas.reset(width, height);
    canvas.pixels.fill(224);
    canvas.fill(&cross_outline(corners), FillRule::NonZero, [96; 3], scratch);
    Ok(())
}

fn paint_marker(
    canvas: &mut Canvas,
    scratch: &mut Scratch,
    clip: Option<&Clip>,
    corners: [Point; 4],
) {
    let mut quad = Path::default();
    quad.move_to(corners[0]);
    corners[1..].iter().for_each(|&c| quad.line_to(c));
    quad.close();
    match clip {
        None => canvas.fill(&quad, FillRule::NonZero, [224; 3], scratch),
        Some(clip) => canvas.fill_within(&quad, FillRule::NonZero, [224; 3], scratch, clip),
    }
    let mut cross_clip = Clip::default();
    cross_clip.intersect_into(
        clip,
        &quad,
        FillRule::NonZero,
        canvas.width,
        canvas.height,
        scratch,
    );
    canvas.fill_within(
        &cross_outline(corners),
        FillRule::NonZero,
        [96; 3],
        scratch,
        &cross_clip,
    );
}

fn cross_outline(corners: [Point; 4]) -> Path {
    let mut cross = Path::default();
    cross.move_to(corners[0]);
    cross.line_to(corners[2]);
    cross.move_to(corners[1]);
    cross.line_to(corners[3]);
    let mut outline = Path::default();
    stroke_into(&cross, HALF_LINE, &mut outline);
    outline
}
