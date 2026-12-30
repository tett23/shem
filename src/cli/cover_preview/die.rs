//! The die of version 2 of finishing.json (docs/adr/0146): the shape a
//! cover is cut to, and the windows cut out of it.

use crate::clip::{Clip, mul_alpha};
use crate::fixed::{Fixed, div_round};
use crate::json::Value;
use crate::raster::{Canvas, FillRule, ONE, Path, Scratch, composite, signed_area, stroke};
use crate::render::PageGeometry;

use super::finishing::{Parsed, Rect, check_keys, field, number, object, positive, sha256};

/// A point in the default user space of the PDF.
type Point = (Fixed, Fixed);

enum Segment {
    Line(Point),
    Curve(Point, Point, Point),
}

/// One closed subpath. The path in the JSON names it in the errors.
struct Contour {
    name: String,
    start: Point,
    segments: Vec<Segment>,
}

pub(super) struct Die {
    /// The outline, or the rectangle with round corners; `None` is the trim box.
    outline: Option<Contour>,
    windows: Vec<Contour>,
}

/// The factor of the control points of a quarter circle, 0.5522847498, in Q32.32.
const QUARTER: Fixed = Fixed::from_raw(2_372_044_938);

/// 0.0001 point in Q32.32, rounded up: the most by which the four decimals of
/// trimBox can shorten a side.
const SIDE_ERROR: i128 = 429_497;

/// The names of the corners in the order `at` lists them.
const CORNERS: [&str; 4] = ["topLeft", "topRight", "bottomRight", "bottomLeft"];

impl Die {
    /// Reads the die of a cover, or of a jacket, which has no round corners.
    pub(super) fn parse(value: &Value, trim: Rect, jacket: bool) -> Parsed<Self> {
        let data = object(value, "die")?;
        check_keys(
            data,
            "die",
            &["outline", "corners", "windows", "plate", "pdf", "pdfSha256"],
        )?;
        let member = |key| field(data, "die", key);
        let given = |key| member(key).map(|value| Some(value).filter(|v| **v != Value::Null));
        let outline = given("outline")?;
        let corners = given("corners")?;
        let windows = member("windows")?
            .array()
            .ok_or("die.windows: expected an array")?;
        if outline.is_some() && corners.is_some() {
            return Err("die: outline and corners must not be given together".into());
        }
        if outline.is_none() && corners.is_none() && windows.is_empty() {
            return Err("die: expected an outline, corners or windows".into());
        }
        if jacket && corners.is_some() {
            return Err("die.corners: expected null for a jacket".into());
        }
        if given("plate")?.is_some() {
            return Err("die.plate: expected null".into());
        }
        match (given("pdf")?, given("pdfSha256")?) {
            (None, None) => {}
            (Some(pdf), Some(digest)) => {
                pdf.text().ok_or("die.pdf: expected a string or null")?;
                sha256(digest, "die.pdfSha256")?;
            }
            (None, Some(_)) => return Err("die.pdf: expected a string with pdfSha256".into()),
            (Some(_), None) => return Err("die.pdfSha256: expected a digest with pdf".into()),
        }
        let outline = match (outline, corners) {
            (Some(outline), _) => Some(Contour::parse(outline, "die.outline".into(), trim)?),
            (None, Some(corners)) => Some(round_rectangle(corners, trim)?),
            (None, None) => None,
        };
        let windows = windows
            .iter()
            .enumerate()
            .map(|(index, value)| Contour::parse(value, format!("die.windows[{index}]"), trim))
            .collect::<Parsed<_>>()?;
        Ok(Self { outline, windows })
    }

    /// Whether the outline replaces the rectangle of the trim box.
    pub(super) fn has_outline(&self) -> bool {
        self.outline.is_some()
    }
}

impl Contour {
    fn parse(value: &Value, name: String, trim: Rect) -> Parsed<Self> {
        let commands = value
            .array()
            .ok_or_else(|| format!("{name}: expected an array of path commands"))?;
        let [first, middle @ .., last] = commands else {
            return Err(format!("{name}: expected M, segments and Z"));
        };
        let start = match command(first, &format!("{name}[0]"), trim)? {
            ("M", numbers) if numbers.len() == 2 => (numbers[0], numbers[1]),
            _ => return Err(format!("{name}[0]: expected [\"M\",x,y]")),
        };
        let segments = middle
            .iter()
            .zip(1..)
            .map(
                |(value, index)| match command(value, &format!("{name}[{index}]"), trim)? {
                    ("L", numbers) if numbers.len() == 2 => {
                        Ok(Segment::Line((numbers[0], numbers[1])))
                    }
                    ("C", numbers) if numbers.len() == 6 => Ok(Segment::Curve(
                        (numbers[0], numbers[1]),
                        (numbers[2], numbers[3]),
                        (numbers[4], numbers[5]),
                    )),
                    _ => Err(format!(
                        "{name}[{index}]: expected [\"L\",x,y] or [\"C\",x1,y1,x2,y2,x,y]"
                    )),
                },
            )
            .collect::<Parsed<Vec<_>>>()?;
        if !matches!(last.array(), Some([close]) if close.text() == Some("Z")) {
            return Err(format!("{name}: expected [\"Z\"] at the end"));
        }
        if segments.is_empty() {
            return Err(format!("{name}: expected a segment between M and Z"));
        }
        Ok(Self {
            name,
            start,
            segments,
        })
    }

    fn rectangle([left, bottom, right, top]: Rect) -> Self {
        Self {
            name: "trimBox".into(),
            start: (left, bottom),
            segments: [(right, bottom), (right, top), (left, top)]
                .map(Segment::Line)
                .into(),
        }
    }

    /// The contour in units of 1/256 pixel as one polygon of a positive
    /// area, so that the direction it is written in does not matter.
    fn to_device(&self, geometry: &PageGeometry) -> Parsed<Path> {
        let map = |(x, y): Point| {
            let (x, y) = geometry
                .pdf_to_pixel(x, y)
                .map_err(|error| format!("{}: {error}", self.name))?;
            let unit = |v: Fixed| i32::try_from(v.to_units(8));
            unit(x)
                .and_then(|x| Ok((x, unit(y)?)))
                .map_err(|_| format!("{}: coordinate is outside the image range", self.name))
        };
        let mut path = Path::new();
        path.move_to(map(self.start)?);
        for segment in &self.segments {
            match *segment {
                Segment::Line(end) => path.line_to(map(end)?),
                Segment::Curve(c1, c2, end) => path.curve_to(map(c1)?, map(c2)?, map(end)?),
            }
        }
        if signed_area(path.points()) < 0 {
            let mut reversed = Path::new();
            let mut points = path.points().iter().rev();
            points.next().into_iter().for_each(|&p| reversed.move_to(p));
            points.for_each(|&p| reversed.line_to(p));
            path = reversed;
        }
        path.close();
        Ok(path)
    }
}

/// The letter and the numbers of a path command, whose end point is in or
/// near the trim box.
fn command<'a>(value: &'a Value, path: &str, trim: Rect) -> Parsed<(&'a str, Vec<Fixed>)> {
    let (letter, values) = value
        .array()
        .and_then(|values| Some((values.first()?.text()?, &values[1..])))
        .ok_or_else(|| format!("{path}: expected a path command"))?;
    let numbers = values
        .iter()
        .zip(1..)
        .map(|(value, at)| number(value, &format!("{path}[{at}]")))
        .collect::<Parsed<Vec<_>>>()?;
    if let [.., x, y] = numbers[..]
        && !near(trim, (x, y))
    {
        return Err(format!(
            "{path}: end point is more than 0.02 mm outside trimBox"
        ));
    }
    Ok((letter, numbers))
}

/// Whether a point is at most 0.02 mm outside the box, compared exactly:
/// 0.02 mm is 0.02 × 72 / 25.4 = 144 / 2540 points.
fn near([left, bottom, right, top]: Rect, (x, y): Point) -> bool {
    let within = |v: Fixed, low: Fixed, high: Fixed| {
        let [v, low, high] = [v, low, high].map(|v| i128::from(v.raw()));
        (low - v).max(v - high) * 2540 <= i128::from(Fixed::ONE.raw()) * 144
    };
    within(x, left, right) && within(y, bottom, top)
}

/// The trim box with the corners rounded, from the bottom left
/// counterclockwise in the space of the PDF.
fn round_rectangle(value: &Value, trim: Rect) -> Parsed<Contour> {
    let data = object(value, "die.corners")?;
    check_keys(data, "die.corners", &["radiusMm", "at"])?;
    let radius = positive(
        field(data, "die.corners", "radiusMm")?,
        "die.corners.radiusMm",
    )?;
    let at = field(data, "die.corners", "at")?
        .array()
        .filter(|at| !at.is_empty())
        .ok_or("die.corners.at: expected an array of corners")?;
    let at = at
        .iter()
        .enumerate()
        .map(|(index, corner)| {
            CORNERS
                .iter()
                .position(|name| corner.text() == Some(name))
                .ok_or_else(|| format!("die.corners.at[{index}]: unknown corner"))
        })
        .collect::<Parsed<Vec<_>>>()?;
    if let Some(index) = at.windows(2).position(|pair| pair[0] >= pair[1]) {
        return Err(format!(
            "die.corners.at[{}]: expected the order {} without repetition",
            index + 1,
            CORNERS.join(", ")
        ));
    }

    let [left, bottom, right, top] = trim;
    let raw = |v: Fixed| i128::from(v.raw());
    // The side after each corner: top, right, bottom, left.
    let sides = [(right, left), (top, bottom), (right, left), (top, bottom)];
    let fits = sides.into_iter().enumerate().all(|(index, (high, low))| {
        let ends = [index, (index + 1) % 4];
        let count = ends.iter().filter(|end| at.contains(end)).count() as i128;
        // In units of 1/254 point. Golem rounds each edge of trimBox to four
        // decimals of a point, so the side is known to 0.0001 point, which
        // must not refuse radii that fill the side exactly.
        count == 0 || count * raw(radius) * 720 <= (raw(high) - raw(low) + SIDE_ERROR) * 254
    });
    if !fits {
        return Err("die.corners.radiusMm: the round corners do not fit in trimBox".into());
    }

    let error = |error| format!("die.corners.radiusMm: {error}");
    let radius = Fixed::from_wide(div_round(raw(radius) * 720, 254)).map_err(error)?;
    let control = radius
        .checked_sub(radius.checked_mul(QUARTER).map_err(error)?)
        .map_err(error)?;
    // Each corner with the directions into it and out of it.
    let turns = [
        (3, (left, bottom), (0, -1), (1, 0)),
        (2, (right, bottom), (1, 0), (0, 1)),
        (1, (right, top), (0, 1), (-1, 0)),
        (0, (left, top), (-1, 0), (0, -1)),
    ];
    let step = |v: Fixed, sign: i64, length: Fixed| {
        Fixed::from_wide(raw(v) + i128::from(sign) * raw(length)).map_err(error)
    };
    let mut points = Vec::with_capacity(4);
    for (corner, (x, y), into, out) in turns {
        let (radius, control) = if at.contains(&corner) {
            (radius, control)
        } else {
            (Fixed::ZERO, Fixed::ZERO)
        };
        let along = |(dx, dy): (i64, i64), length| -> Parsed<Point> {
            Ok((step(x, dx, length)?, step(y, dy, length)?))
        };
        let back = (-into.0, -into.1);
        points.push([
            along(back, radius)?,
            along(back, control)?,
            along(out, control)?,
            along(out, radius)?,
        ]);
    }
    Ok(Contour {
        name: "die.corners".into(),
        start: points[0][0],
        segments: points
            .iter()
            .flat_map(|&[from, c1, c2, to]| [Segment::Line(from), Segment::Curve(c1, c2, to)])
            .collect(),
    })
}

/// The die on a canvas: the coverage of what is kept, and the contours.
pub(super) struct Cut {
    kept: Clip,
    contours: Vec<Path>,
}

impl Cut {
    pub(super) fn new(
        die: &Die,
        trim: Rect,
        geometry: &PageGeometry,
        canvas: &Canvas,
    ) -> Parsed<Self> {
        let (width, height) = (canvas.width, canvas.height);
        let mut scratch = Scratch::default();
        let mut clip = |path: &Path| {
            let mut clip = Clip::default();
            clip.intersect_into(None, path, FillRule::NonZero, width, height, &mut scratch);
            clip
        };
        let outline = match &die.outline {
            Some(outline) => outline.to_device(geometry)?,
            None => Contour::rectangle(trim).to_device(geometry)?,
        };
        let windows = die
            .windows
            .iter()
            .map(|window| window.to_device(geometry))
            .collect::<Parsed<Vec<_>>>()?;
        let mut kept = clip(&outline);
        for window in &windows {
            let hole = clip(window);
            kept.modulate(|y, x0, row| {
                if let Some((range, holes)) = hole.span(y, x0, x0 + row.len()) {
                    row[range.start - x0..range.end - x0]
                        .iter_mut()
                        .zip(holes)
                        .for_each(|(k, &hole)| *k = mul_alpha(*k, 255 - hole));
                }
            });
        }
        let contours = die
            .has_outline()
            .then_some(outline)
            .into_iter()
            .chain(windows)
            .collect();
        Ok(Self { kept, contours })
    }

    /// Paints what is cut off with the background.
    pub(super) fn remove(&self, canvas: &mut Canvas, background: [u8; 3]) {
        let width = canvas.width.max(1);
        let pixels = canvas.pixels.as_chunks_mut::<3>().0;
        for (index, pixel) in pixels.iter_mut().enumerate() {
            let removed = 255 - self.kept.value(index % width, index / width);
            *pixel = std::array::from_fn(|i| composite(background[i], removed, pixel[i]));
        }
    }

    /// Draws the contours, one pixel wide on the side that is kept, as the
    /// line of the trim box is.
    pub(super) fn draw(&self, canvas: &mut Canvas, rgb: [u8; 3]) {
        let mut scratch = Scratch::default();
        for contour in &self.contours {
            let line = stroke(contour, i64::from(ONE));
            canvas.fill_within(&line, FillRule::NonZero, rgb, &mut scratch, &self.kept);
        }
    }
}
