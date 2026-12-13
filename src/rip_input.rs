//! Input and offline fixture checks from ADR 0092.

pub mod check;
pub mod pdfx4;
pub mod tiff;

use std::collections::BTreeSet;
use std::io;
use std::num::NonZeroU32;

use crate::crypto::sha256;
use crate::error::{Error, Result};
use crate::pdf::Document;
use crate::render::{Session, Workspace};

pub type Digest = [u8; 32];

/// The SHA-256 of the original bytes.
pub fn digest(bytes: &[u8]) -> Digest {
    sha256(bytes)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Phase {
    Open,
    DecodePages,
    Preflight,
    Render,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Stop {
    pub phase: Phase,
    pub error: Error,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Observed {
    Rendered { pages: usize },
    Stopped(Stop),
}

/// Runs the existing RGB rendering path with bundled fonts and returns the
/// first failure in document order within each phase.
pub fn observe(pdf: &[u8], dpi: NonZeroU32) -> Observed {
    match render(pdf, dpi) {
        Ok(pages) => Observed::Rendered { pages },
        Err(stop) => Observed::Stopped(stop),
    }
}

fn render(pdf: &[u8], dpi: NonZeroU32) -> std::result::Result<usize, Stop> {
    let doc = Document::parse(pdf).map_err(|error| Stop {
        phase: Phase::Open,
        error,
    })?;
    let pages = doc.pages().map_err(|error| Stop {
        phase: Phase::DecodePages,
        error,
    })?;
    let session = Session::from_pages(&doc, &pages, dpi.get());
    let mut workspace = Workspace::default();
    for page in 0..session.page_count() {
        session
            .check_with(&mut workspace, page)
            .map_err(|error| Stop {
                phase: Phase::Preflight,
                error: error.at_page(page + 1),
            })?;
    }
    for page in 0..session.page_count() {
        session
            .render_with(&mut workspace, page)
            .map_err(|error| Stop {
                phase: Phase::Render,
                error: error.at_page(page + 1),
            })?;
    }
    Ok(session.page_count())
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Individual,
    Combined,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Expected {
    Render,
    Reject(Stop),
    /// A comparison against the crosses or reference images in the guide.
    Visual,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Case<'a> {
    /// Relative slash-separated path within this distribution.
    pub path: &'a str,
    pub kind: Kind,
    pub pdf: Digest,
    pub expected: Expected,
}

pub struct Distribution<'a> {
    /// Bytes of the local archive, if present.
    pub archive: Option<&'a [u8]>,
    pub zip: Digest,
    pub guide: &'a str,
    pub cases: &'a [Case<'a>],
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Status {
    Pass,
    Mismatch,
    Unsupported,
    Unverified,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Reason {
    ArchiveMissing,
    ArchiveDigest,
    PdfMissing,
    PdfDigest,
    UnexpectedRender,
    UnexpectedRejection,
    DifferentRejection,
    VisualReview,
}

#[derive(Debug, PartialEq, Eq)]
pub struct CaseReport {
    pub zip: Digest,
    pub actual_zip: Option<Digest>,
    pub guide: String,
    pub dpi: NonZeroU32,
    pub path: String,
    pub kind: Kind,
    pub expected_pdf: Digest,
    pub actual_pdf: Option<Digest>,
    pub expected: Expected,
    pub observed: Option<Observed>,
    pub status: Status,
    pub reason: Option<Reason>,
}

/// Compares supplied local fixtures to a fixed manifest. The reader uses the
/// archive digest and relative path of an extracted PDF. Reports are ordered by
/// archive digest and path, independently of the order of the inputs.
pub fn classify_gwg(
    distributions: &[Distribution<'_>],
    dpi: NonZeroU32,
    mut read_local: impl FnMut(Digest, &str) -> io::Result<Vec<u8>>,
) -> Result<Vec<CaseReport>> {
    validate(distributions)?;
    let mut reports = Vec::new();
    for suite in distributions {
        let actual_zip = suite.archive.map(digest);
        let archive_status = match actual_zip {
            None => Some((Status::Unverified, Reason::ArchiveMissing)),
            Some(hash) if hash != suite.zip => Some((Status::Mismatch, Reason::ArchiveDigest)),
            Some(_) => None,
        };
        for case in suite.cases {
            let mut report = CaseReport {
                zip: suite.zip,
                actual_zip,
                guide: suite.guide.to_owned(),
                dpi,
                path: case.path.to_owned(),
                kind: case.kind,
                expected_pdf: case.pdf,
                actual_pdf: None,
                expected: case.expected.clone(),
                observed: None,
                status: Status::Unverified,
                reason: None,
            };
            if let Some((status, reason)) = archive_status {
                report.status = status;
                report.reason = Some(reason);
            } else {
                match read_local(suite.zip, case.path) {
                    Ok(bytes) => {
                        let actual = digest(&bytes);
                        report.actual_pdf = Some(actual);
                        if actual != case.pdf {
                            report.status = Status::Mismatch;
                            report.reason = Some(Reason::PdfDigest);
                        } else {
                            let observation = observe(&bytes, dpi);
                            (report.status, report.reason) = compare(&case.expected, &observation);
                            report.observed = Some(observation);
                        }
                    }
                    Err(e) if e.kind() == io::ErrorKind::NotFound => {
                        report.reason = Some(Reason::PdfMissing);
                    }
                    Err(e) => {
                        return Err(Error::new(format!(
                            "cannot read fixture {}: {}",
                            case.path,
                            e.kind()
                        )));
                    }
                }
            }
            reports.push(report);
        }
    }
    reports.sort_by(|a, b| (a.zip, &a.path).cmp(&(b.zip, &b.path)));
    Ok(reports)
}

fn validate(distributions: &[Distribution<'_>]) -> Result<()> {
    if distributions.is_empty() {
        return Err(Error::new("the GWG manifest has no distributions"));
    }
    let mut archives = BTreeSet::new();
    for suite in distributions {
        if suite.guide.trim().is_empty() || suite.cases.is_empty() || !archives.insert(suite.zip) {
            return Err(Error::new(
                "missing guide or cases, or duplicate archive in GWG manifest",
            ));
        }
        let mut paths = BTreeSet::new();
        for case in suite.cases {
            if case.path.contains(['\\', ':', '\0'])
                || case
                    .path
                    .split('/')
                    .any(|part| matches!(part, "" | "." | ".."))
                || !paths.insert(case.path)
            {
                return Err(Error::new(
                    "invalid or duplicate relative PDF path in GWG manifest",
                ));
            }
        }
    }
    Ok(())
}

fn compare(expected: &Expected, observed: &Observed) -> (Status, Option<Reason>) {
    let (status, reason) = match (expected, observed) {
        (Expected::Render, Observed::Rendered { .. }) => return (Status::Pass, None),
        (Expected::Reject(want), Observed::Stopped(got)) if want == got => {
            return (Status::Pass, None);
        }
        (Expected::Reject(_), Observed::Stopped(_)) => {
            (Status::Mismatch, Reason::DifferentRejection)
        }
        (Expected::Reject(_), Observed::Rendered { .. }) => {
            (Status::Mismatch, Reason::UnexpectedRender)
        }
        (Expected::Visual, Observed::Rendered { .. }) => (Status::Unverified, Reason::VisualReview),
        (_, Observed::Stopped(_)) => (Status::Unsupported, Reason::UnexpectedRejection),
    };
    (status, Some(reason))
}
