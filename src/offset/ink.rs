use crate::error::{Error, Result};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Stock {
    Coated,
    Other,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Press {
    Sheet,
    HeatsetWeb,
}

/// The specified stock and printing method for the ink-coverage thresholds.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PressConditions {
    pub stock: Stock,
    pub press: Press,
}

impl PressConditions {
    fn limits(self) -> (u16, u16) {
        match (self.stock, self.press) {
            (Stock::Coated, Press::Sheet) => (330, 350),
            (Stock::Coated, Press::HeatsetWeb) | (Stock::Other, Press::Sheet) => (300, 300),
            (Stock::Other, Press::HeatsetWeb) => (270, 270),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CustomerLimit {
    Percent(u16),
    /// Use only for a job that specifies the DNP Media Art delivery form.
    DnpMediaArt,
}

impl CustomerLimit {
    fn limit(self) -> Result<u16> {
        match self {
            Self::DnpMediaArt => Ok(320),
            Self::Percent(percent) if percent <= 400 => Ok(percent),
            Self::Percent(_) => Err(Error::new(
                "customer TAC percentage must be between 0 and 400",
            )),
        }
    }
}

/// A rectangular window of pre-screening CMYK samples in row order. The
/// tiles passed to one check partition its region. Extra colors and display
/// settings are outside these four process channels.
#[derive(Clone, Copy)]
pub struct InkTile<'a> {
    pub page: usize,
    pub x: u32,
    pub y: u32,
    pub width: u32,
    pub height: u32,
    pub process: [&'a [u16]; 4],
}

impl<'a> InkTile<'a> {
    /// Selects process components by their identities, independently of
    /// the order of the planes. Non-process samples are ignored.
    pub fn process_planes(planes: &[(&[u8], &'a [u16])]) -> Result<[&'a [u16]; 4]> {
        let component = |name: &[u8]| {
            let mut matches = planes.iter().filter(|(plate, _)| *plate == name);
            let Some((_, samples)) = matches.next() else {
                return Err(Error::new("a CMYK process plane is missing"));
            };
            if matches.next().is_some() {
                return Err(Error::new("a CMYK process plane is repeated"));
            }
            Ok(*samples)
        };
        Ok([
            component(b"C")?,
            component(b"M")?,
            component(b"Y")?,
            component(b"K")?,
        ])
    }
}

impl InkTile<'_> {
    fn validate(self) -> Result<()> {
        let samples = u64::from(self.width) * u64::from(self.height);
        if self.page == 0
            || samples == 0
            || self.x.checked_add(self.width - 1).is_none()
            || self.y.checked_add(self.height - 1).is_none()
            || self
                .process
                .iter()
                .any(|plane| plane.len() as u64 != samples)
        {
            return Err(Error::new(
                "invalid CMYK tile dimensions, location or sample count",
            ));
        }
        Ok(())
    }
}

/// A point ordered first by the one-based page, then by the zero-based y and x.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct Location {
    pub page: usize,
    pub y: u32,
    pub x: u32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Totals {
    pub limit_percent: u16,
    pub count: u64,
    pub first: Option<Location>,
}

impl Totals {
    fn new(limit_percent: u16) -> Self {
        Self {
            limit_percent,
            count: 0,
            first: None,
        }
    }

    fn record(&mut self, sum: u32, location: Location, advisory: bool) -> Result<()> {
        let d = 100 * i64::from(sum) - i64::from(self.limit_percent) * 65535;
        if d > 0 || (advisory && d == 0) {
            self.count = self.count.checked_add(1).ok_or_else(Error::overflow)?;
            self.first = Some(self.first.map_or(location, |past| past.min(location)));
        }
        Ok(())
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CompleteInk {
    pub max_sum: u32,
    pub advisory: Option<Totals>,
    pub process: Option<Totals>,
    pub customer: Totals,
}

impl CompleteInk {
    /// Maps a completed coverage check to the verification command's exit status.
    pub fn exit_code(self) -> u8 {
        u8::from(self.customer.count != 0 || self.process.is_some_and(|t| t.count != 0))
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Ink {
    Unverified,
    Complete(CompleteInk),
}

/// Checks the coverage of supplied contone tiles. Pass `None` when the
/// contone stage failed. Without offset conditions the customer limit
/// still applies.
pub fn check_ink(
    tiles: Option<&[InkTile<'_>]>,
    conditions: Option<PressConditions>,
    customer: CustomerLimit,
) -> Result<Ink> {
    let mut customer = Totals::new(customer.limit()?);
    let Some(tiles) = tiles else {
        return Ok(Ink::Unverified);
    };
    if tiles.is_empty() {
        return Err(Error::new("the ink check has no contone tiles"));
    }
    let limits = conditions.map(PressConditions::limits);
    let mut advisory = limits.map(|(advisory, _)| Totals::new(advisory));
    let mut process = limits.map(|(_, ceiling)| Totals::new(ceiling));
    let mut max_sum = 0;
    for &tile in tiles {
        tile.validate()?;
        let positions = (0..tile.height).flat_map(|y| (0..tile.width).map(move |x| (x, y)));
        for (index, (x, y)) in positions.enumerate() {
            let sum = tile
                .process
                .iter()
                .map(|plane| u32::from(plane[index]))
                .sum();
            let location = Location {
                page: tile.page,
                y: tile.y + y,
                x: tile.x + x,
            };
            max_sum = max_sum.max(sum);
            if let Some(totals) = &mut advisory {
                totals.record(sum, location, true)?;
            }
            if let Some(totals) = &mut process {
                totals.record(sum, location, false)?;
            }
            customer.record(sum, location, false)?;
        }
    }
    Ok(Ink::Complete(CompleteInk {
        max_sum,
        advisory,
        process,
        customer,
    }))
}
