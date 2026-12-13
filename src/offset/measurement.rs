use crate::error::{Error, Result};

use super::Rational;

/// The conditions that must match before comparing measured colors.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Basis {
    pub reference: [u8; 32],
    pub patch: String,
    pub paper: String,
    pub mode: String,
    pub light: String,
    pub observer: String,
    pub geometry: String,
    pub polarizer: bool,
    pub backing: String,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BasisField {
    Reference,
    Patch,
    Paper,
    Mode,
    Light,
    Observer,
    Geometry,
    Polarizer,
    Backing,
    Metric,
    InputPercent,
}

impl Basis {
    fn differences(&self, other: &Self) -> Vec<BasisField> {
        [
            (self.reference != other.reference, BasisField::Reference),
            (self.patch != other.patch, BasisField::Patch),
            (self.paper != other.paper, BasisField::Paper),
            (self.mode != other.mode, BasisField::Mode),
            (self.light != other.light, BasisField::Light),
            (self.observer != other.observer, BasisField::Observer),
            (self.geometry != other.geometry, BasisField::Geometry),
            (self.polarizer != other.polarizer, BasisField::Polarizer),
            (self.backing != other.backing, BasisField::Backing),
        ]
        .into_iter()
        .filter_map(|(different, field)| different.then_some(field))
        .collect()
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Metric {
    /// [L*, a*, b*].
    Lab([Rational; 3]),
    Tvi {
        input_percent: Rational,
        increase_points: Rational,
    },
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Target {
    pub basis: Basis,
    pub aim: Metric,
    pub tolerance: Rational,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Observation {
    pub basis: Basis,
    pub metric: Metric,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum MeasurementCheck {
    WithinTolerance,
    OutsideTolerance,
    Incomparable(Vec<BasisField>),
    Missing,
}

impl Target {
    pub fn check(
        &self,
        job_paper: &str,
        observation: Option<&Observation>,
    ) -> Result<MeasurementCheck> {
        if self.tolerance < Rational::ZERO || self.basis.paper != job_paper {
            return Err(Error::new(
                "measurement target must use the job paper and a nonnegative tolerance",
            ));
        }
        let Some(observation) = observation else {
            return Ok(MeasurementCheck::Missing);
        };
        let mut differences = self.basis.differences(&observation.basis);
        match (self.aim, observation.metric) {
            (Metric::Lab(_), Metric::Lab(_)) => {}
            (
                Metric::Tvi {
                    input_percent: a, ..
                },
                Metric::Tvi {
                    input_percent: b, ..
                },
            ) => {
                if a != b {
                    differences.push(BasisField::InputPercent);
                }
            }
            _ => differences.push(BasisField::Metric),
        }
        if !differences.is_empty() {
            return Ok(MeasurementCheck::Incomparable(differences));
        }
        let within = match (self.aim, observation.metric) {
            (Metric::Lab(a), Metric::Lab(b)) => {
                let squared = a
                    .into_iter()
                    .zip(b)
                    .try_fold(Rational::ZERO, |sum, (a, b)| {
                        sum.add(a.subtract(b)?.square()?)
                    })?;
                squared <= self.tolerance.square()?
            }
            (
                Metric::Tvi {
                    increase_points: a, ..
                },
                Metric::Tvi {
                    increase_points: b, ..
                },
            ) => a.subtract(b)?.abs()? <= self.tolerance,
            _ => unreachable!("metric kinds were matched above"),
        };
        Ok(if within {
            MeasurementCheck::WithinTolerance
        } else {
            MeasurementCheck::OutsideTolerance
        })
    }
}
