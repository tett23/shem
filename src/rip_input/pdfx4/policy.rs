//! Normative input findings and their independent PDF/X-4 aggregate.

use std::collections::BTreeMap;

use crate::error::Error;
use crate::json::Value as Json;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Verdict {
    Satisfied,
    Violation,
    Indeterminate,
    NotApplicable,
}

impl Verdict {
    pub fn name(self) -> &'static str {
        match self {
            Self::Satisfied => "satisfied",
            Self::Violation => "violation",
            Self::Indeterminate => "indeterminate",
            Self::NotApplicable => "notApplicable",
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Source {
    Normative {
        edition: &'static str,
        clause: &'static str,
    },
    Acrobat {
        ambiguity: Ambiguity,
        scope: &'static str,
        digest: [u8; 32],
    },
    Unresolved {
        clause: &'static str,
        reason: String,
    },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Ambiguity {
    Contradiction,
    NoProvision,
}

impl Ambiguity {
    fn name(self) -> &'static str {
        match self {
            Self::Contradiction => "contradiction",
            Self::NoProvision => "noProvision",
        }
    }
}

/// What can be established from the applicable normative material.
pub enum Reading {
    Determined(Verdict),
    Ambiguous(Ambiguity),
    Unavailable(String),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Trial {
    Error,
    Warning,
    NoError,
    Unobserved,
}

/// A fixed Acrobat record of two runs, with working positive and negative
/// controls. Scope matching is done when choosing the record for a rule.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct AcrobatRecord {
    pub scope: &'static str,
    pub digest: [u8; 32],
    pub positive_control: [Trial; 2],
    pub negative_control: [Trial; 2],
    pub trials: [Trial; 2],
}

/// The rule ledger uses observations only after confirming ambiguity in
/// the normative text. An unavailable source takes precedence over them.
pub fn decide(
    clause: &'static str,
    reading: Reading,
    acrobat: Option<&AcrobatRecord>,
) -> (Verdict, Source, Option<String>) {
    let unresolved = |reason: String| {
        (
            Verdict::Indeterminate,
            Source::Unresolved {
                clause,
                reason: reason.clone(),
            },
            Some(reason),
        )
    };
    match reading {
        Reading::Determined(Verdict::Indeterminate) => {
            unresolved("normative check could not complete".into())
        }
        Reading::Determined(verdict) => (
            verdict,
            Source::Normative {
                edition: "ISO 15930-7:2010",
                clause,
            },
            None,
        ),
        Reading::Unavailable(reason) => unresolved(reason),
        Reading::Ambiguous(ambiguity) => {
            let Some(record) = acrobat.filter(|record| {
                record.positive_control == [Trial::Error; 2]
                    && record.negative_control == [Trial::NoError; 2]
                    && record.trials[0] == record.trials[1]
                    && record.trials[0] != Trial::Unobserved
            }) else {
                return unresolved("no reproducible Acrobat result with matching controls".into());
            };
            let verdict = if record.trials[0] == Trial::Error {
                Verdict::Violation
            } else {
                Verdict::Satisfied
            };
            let source = Source::Acrobat {
                ambiguity,
                scope: record.scope,
                digest: record.digest,
            };
            let warning =
                (record.trials[0] == Trial::Warning).then(|| "Acrobat reported a warning".into());
            (verdict, source, warning)
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PdfRuleResult {
    pub id: &'static str,
    pub source: Source,
    pub page: Option<usize>,
    pub object: Option<u32>,
    pub verdict: Verdict,
    pub reason: Option<String>,
}

impl PdfRuleResult {
    pub(crate) fn normative(
        id: &'static str,
        clause: &'static str,
        page: Option<usize>,
        object: Option<u32>,
        verdict: Verdict,
        reason: Option<String>,
    ) -> Self {
        let reading = if verdict == Verdict::Indeterminate {
            Reading::Unavailable(
                reason
                    .clone()
                    .unwrap_or_else(|| "normative check could not complete".into()),
            )
        } else {
            Reading::Determined(verdict)
        };
        let (_, source, fallback) = decide(clause, reading, None);
        Self {
            id,
            source,
            page,
            object,
            verdict,
            reason: reason.or(fallback),
        }
    }

    fn json(&self) -> Json {
        let text = |s: &str| Json::Text(s.into());
        let source = match &self.source {
            Source::Normative { edition, clause } => BTreeMap::from([
                ("kind".into(), text("normative")),
                ("edition".into(), text(edition)),
                ("clause".into(), text(clause)),
            ]),
            Source::Acrobat {
                ambiguity,
                scope,
                digest,
            } => BTreeMap::from([
                ("kind".into(), text("acrobat")),
                ("ambiguity".into(), text(ambiguity.name())),
                ("scope".into(), text(scope)),
                (
                    "recordSha256".into(),
                    Json::Text(digest.iter().map(|byte| format!("{byte:02x}")).collect()),
                ),
            ]),
            Source::Unresolved { clause, reason } => BTreeMap::from([
                ("kind".into(), text("unresolved")),
                ("clause".into(), text(clause)),
                ("reason".into(), text(reason)),
            ]),
        };
        let mut result = BTreeMap::from([
            ("id".into(), text(self.id)),
            ("source".into(), Json::Object(source)),
            ("verdict".into(), text(self.verdict.name())),
        ]);
        let mut location = BTreeMap::new();
        if let Some(page) = self.page {
            location.insert("page".into(), Json::Number(page.to_string()));
        }
        if let Some(object) = self.object {
            location.insert("object".into(), Json::Number(object.to_string()));
        }
        if !location.is_empty() {
            result.insert("location".into(), Json::Object(location));
        }
        if let Some(reason) = &self.reason {
            result.insert("reason".into(), text(reason));
        }
        Json::Object(result)
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct InputReport {
    pub rules: Vec<PdfRuleResult>,
}

impl InputReport {
    pub fn aggregate(&self) -> Verdict {
        let mut applicable = false;
        let mut unknown = false;
        for rule in &self.rules {
            match rule.verdict {
                Verdict::Violation => return Verdict::Violation,
                Verdict::Indeterminate => unknown = true,
                Verdict::Satisfied => applicable = true,
                Verdict::NotApplicable => {}
            }
        }
        if applicable && !unknown {
            Verdict::Satisfied
        } else {
            Verdict::Indeterminate
        }
    }

    pub(crate) fn rejection(&self) -> Option<Error> {
        let verdict = self.aggregate();
        if verdict == Verdict::Satisfied {
            return None;
        }
        let finding = self.rules.iter().find(|rule| rule.verdict == verdict);
        let Some(finding) = finding else {
            return Some(Error::new(
                "PDF/X-4 input indeterminate: no applicable rule was evaluated",
            ));
        };
        let mut message = format!("PDF/X-4 input {}: {}", verdict.name(), finding.id);
        if let Some(reason) = &finding.reason {
            message.push_str(": ");
            message.push_str(reason);
        }
        let mut error = Error::new(message);
        if let Some(page) = finding.page {
            error = error.at_page(page);
        }
        if let Some(object) = finding.object {
            error = error.at_object(object);
        }
        Some(error)
    }

    pub(crate) fn json(&self) -> Json {
        let covered: std::collections::BTreeSet<_> =
            self.rules.iter().map(|rule| rule.id).collect();
        Json::Object(BTreeMap::from([
            (
                "aggregate".into(),
                Json::Text(self.aggregate().name().into()),
            ),
            (
                "coveredRules".into(),
                Json::Array(
                    covered
                        .into_iter()
                        .map(|id| Json::Text(id.into()))
                        .collect(),
                ),
            ),
            (
                "rules".into(),
                Json::Array(self.rules.iter().map(PdfRuleResult::json).collect()),
            ),
        ]))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn adr0101_i1_i2_rule_precedence() {
        let observation = |trials| AcrobatRecord {
            scope: "one fixed comparison",
            digest: [5; 32],
            positive_control: [Trial::Error; 2],
            negative_control: [Trial::NoError; 2],
            trials,
        };
        for (trial, established) in [
            (Trial::Error, Verdict::Satisfied),
            (Trial::NoError, Verdict::Violation),
        ] {
            let (verdict, source, _) = decide(
                "6.4.3.4",
                Reading::Determined(established),
                Some(&observation([trial; 2])),
            );
            assert_eq!(verdict, established);
            assert!(matches!(source, Source::Normative { .. }));
        }
        for (ambiguity, trial, expected) in [
            (Ambiguity::Contradiction, Trial::Error, Verdict::Violation),
            (Ambiguity::NoProvision, Trial::NoError, Verdict::Satisfied),
            (Ambiguity::NoProvision, Trial::Warning, Verdict::Satisfied),
        ] {
            let (verdict, source, _) = decide(
                "6.4.3.4",
                Reading::Ambiguous(ambiguity),
                Some(&observation([trial; 2])),
            );
            assert_eq!(verdict, expected);
            assert!(matches!(
                source,
                Source::Acrobat {
                    digest: [5, ..],
                    ..
                }
            ));
        }
        let usable = observation([Trial::Error; 2]);
        let different = observation([Trial::Error, Trial::NoError]);
        let blind = AcrobatRecord {
            positive_control: [Trial::Unobserved; 2],
            ..usable
        };
        for (reading, record) in [
            (Reading::Unavailable("no reference".into()), Some(&usable)),
            (Reading::Ambiguous(Ambiguity::Contradiction), None),
            (Reading::Ambiguous(Ambiguity::NoProvision), Some(&different)),
            (Reading::Ambiguous(Ambiguity::NoProvision), Some(&blind)),
        ] {
            let (verdict, source, reason) = decide("6.4.3.4", reading, record);
            assert_eq!(verdict, Verdict::Indeterminate);
            assert!(matches!(
                source,
                Source::Unresolved {
                    clause: "6.4.3.4",
                    ..
                }
            ));
            assert!(reason.is_some());
        }
    }

    #[test]
    fn adr0101_i2_keeps_unresolved_reasons_when_another_rule_fails() {
        let unknown = PdfRuleResult::normative(
            "examples.unknown",
            "6.4.3.4",
            Some(1),
            Some(2),
            Verdict::Indeterminate,
            Some("cannot decode comparison input".into()),
        );
        let failed = PdfRuleResult::normative(
            "examples.failed",
            "6.13",
            Some(1),
            Some(3),
            Verdict::Violation,
            None,
        );
        let report = InputReport {
            rules: vec![unknown, failed],
        };
        assert_eq!(report.aggregate(), Verdict::Violation);
        assert_eq!(report.rejection().unwrap().object(), Some(3));
        let first = report.json().object().unwrap()["rules"].array().unwrap()[0].clone();
        assert_eq!(
            first.object().unwrap()["reason"].text(),
            Some("cannot decode comparison input")
        );
        let empty = InputReport { rules: Vec::new() };
        assert_eq!(empty.aggregate(), Verdict::Indeterminate);
    }
}
