//! File-side OutputIntent and ICCBased rules of ISO 15930-7:2010.

use std::collections::BTreeSet;

use crate::color::MAX_PROFILE_BYTES;
use crate::crypto::md5;
use crate::error::Error;
use crate::pdf::{Dict, Document, Object, Page, Ref, pdf_doc_char};

use super::{PdfRuleResult, Verdict};

const INTENT_CLAUSE: &str = "6.4.2.1";
const ICC_CLAUSE: &str = "6.4.3.3";

enum Failure {
    Violation(&'static str),
    Indeterminate(String),
}

impl From<Error> for Failure {
    fn from(error: Error) -> Self {
        Self::Indeterminate(error.to_string())
    }
}

fn finding(
    id: &'static str,
    clause: &'static str,
    page: Option<usize>,
    object: Option<u32>,
    result: Result<(), Failure>,
) -> PdfRuleResult {
    let (verdict, reason) = match result {
        Ok(()) => (Verdict::Satisfied, None),
        Err(Failure::Violation(reason)) => (Verdict::Violation, Some(reason.into())),
        Err(Failure::Indeterminate(reason)) => (Verdict::Indeterminate, Some(reason)),
    };
    PdfRuleResult::normative(id, clause, page, object, verdict, reason)
}

struct Intent {
    dict: Dict,
    object: Option<u32>,
}

fn catalog_intent(doc: &Document) -> Result<Intent, Failure> {
    let catalog = doc.catalog()?;
    let Some(Object::Array(entries)) = doc.get(&catalog, "OutputIntents")? else {
        return Err(Failure::Violation(
            "Catalog OutputIntents must contain exactly one GTS_PDFX dictionary",
        ));
    };
    let mut output = None;
    for entry in &entries {
        let (entry, reference) = doc.resolve_with_ref(entry)?;
        let Object::Dict(dict) = entry else {
            return Err(Failure::Violation(
                "OutputIntents entry is not a dictionary",
            ));
        };
        match doc.get(&dict, "S")? {
            Some(Object::Name(name)) if name == b"GTS_PDFX" => {
                if output.is_some() {
                    return Err(Failure::Violation(
                        "Catalog OutputIntents contains more than one GTS_PDFX dictionary",
                    ));
                }
                let object = reference.map(|reference| reference.num);
                output = Some(Intent { dict, object });
            }
            Some(Object::Name(_)) => {}
            _ => return Err(Failure::Violation("OutputIntents entry has no named S")),
        }
    }
    output.ok_or(Failure::Violation(
        "Catalog OutputIntents must contain exactly one GTS_PDFX dictionary",
    ))
}

fn pdf_text(bytes: &[u8]) -> bool {
    if let Some(bytes) = bytes.strip_prefix(&[0xfe, 0xff]) {
        let (units, remainder) = bytes.as_chunks::<2>();
        remainder.is_empty()
            && char::decode_utf16(units.iter().copied().map(u16::from_be_bytes))
                .all(|unit| unit.is_ok())
    } else {
        bytes.iter().all(|&byte| pdf_doc_char(byte).is_some())
    }
}

fn identifier(doc: &Document, intent: &Intent) -> Result<(), Failure> {
    match doc.get(&intent.dict, "OutputConditionIdentifier")? {
        Some(Object::String(bytes)) if pdf_text(&bytes) => Ok(()),
        _ => Err(Failure::Violation(
            "GTS_PDFX OutputConditionIdentifier must be a PDF text string",
        )),
    }
}

fn output_stream(intent: &Intent) -> Result<&Object, Failure> {
    intent
        .dict
        .get(b"DestOutputProfile".as_slice())
        .ok_or(Failure::Violation(
            "GTS_PDFX requires an embedded DestOutputProfile",
        ))
}

pub(super) fn inspect(doc: &Document, _pages: &[Page]) -> Vec<PdfRuleResult> {
    let catalog = doc
        .trailer()
        .get(b"Root".as_slice())
        .and_then(|root| match root {
            Object::Ref(reference) => Some(reference.num),
            _ => None,
        });
    let intent = match catalog_intent(doc) {
        Ok(intent) => intent,
        Err(error) => {
            return vec![finding(
                "output-intents",
                INTENT_CLAUSE,
                None,
                catalog,
                Err(error),
            )];
        }
    };
    let object = intent.object.or(catalog);
    let external = if intent.dict.contains_key(b"DestOutputProfileRef".as_slice()) {
        Err(Failure::Violation(
            "DestOutputProfileRef is prohibited in PDF/X-4",
        ))
    } else {
        Ok(())
    };
    vec![
        finding("output-intents", INTENT_CLAUSE, None, catalog, Ok(())),
        finding(
            "output-condition-identifier",
            INTENT_CLAUSE,
            None,
            object,
            identifier(doc, &intent),
        ),
        finding(
            "output-profile-reference",
            INTENT_CLAUSE,
            None,
            object,
            external,
        ),
        finding(
            "output-profile-icc",
            INTENT_CLAUSE,
            None,
            object,
            output_stream(&intent)
                .and_then(|raw| read_profile(doc, raw, true))
                .map(|_| ()),
        ),
    ]
}

struct Profile {
    reference: Option<Ref>,
    model: [u8; 4],
    id: [u8; 16],
}

impl Profile {
    fn same_profile(&self, other: &Self) -> bool {
        (self.reference.is_some() && self.reference == other.reference) || self.id == other.id
    }
}

fn read_profile(doc: &Document, raw: &Object, output: bool) -> Result<Profile, Failure> {
    let (obj, reference) = doc.resolve_with_ref(raw)?;
    parse_profile(doc, obj, reference, output)
}

fn parse_profile(
    doc: &Document,
    obj: Object,
    reference: Option<Ref>,
    output: bool,
) -> Result<Profile, Failure> {
    let (dict, mut bytes) = decode_profile(doc, obj)?;
    let model = profile_header(&bytes, output)?;
    let components = match &model {
        b"GRAY" => 1,
        b"RGB " | b"Lab " => 3,
        b"CMYK" => 4,
        _ => unreachable!("checked ICC profile data color space"),
    };
    if doc.get(&dict, "N")?.and_then(|n| n.as_int()) != Some(components) {
        return Err(Failure::Violation(
            "ICC stream N must match the number of profile components",
        ));
    }
    let id = profile_id(&mut bytes);
    Ok(Profile {
        reference,
        model,
        id,
    })
}

fn decode_profile(doc: &Document, obj: Object) -> Result<(Dict, Vec<u8>), Failure> {
    let Object::Stream(stream) = obj else {
        return Err(Failure::Violation(
            "an embedded ICC profile stream is required",
        ));
    };
    let bytes = doc.stream_data_with_limit(&stream, MAX_PROFILE_BYTES)?;
    Ok((stream.dict, bytes))
}

fn header_model(bytes: &[u8]) -> Result<[u8; 4], Failure> {
    if bytes.len() < 132 || word(bytes, 0) != Some(bytes.len()) || &bytes[36..40] != b"acsp" {
        return Err(Failure::Violation("malformed ICC profile header"));
    }
    Ok(bytes[16..20]
        .try_into()
        .expect("ICC header has four color bytes"))
}

fn profile_header(bytes: &[u8], output: bool) -> Result<[u8; 4], Failure> {
    let invalid = || Failure::Violation("malformed ICC profile header or tag table");
    let model = header_model(bytes)?;
    let minor = bytes[9];
    if minor & 0x0f > 9
        || minor >> 4 > 9
        || !matches!(bytes[8], 2 | 4)
        || (bytes[8] == 4 && minor > 0x20)
    {
        return Err(Failure::Violation(
            "ICC profile version is outside the editions allowed by PDF/X-4",
        ));
    }
    let class = &bytes[12..16];
    if output && class != b"prtr" {
        return Err(Failure::Violation(
            "PDF/X-4 output profile class is not prtr",
        ));
    }
    if !matches!(class, b"scnr" | b"mntr" | b"prtr" | b"spac") {
        return Err(Failure::Violation(
            "ICC profile class is not permitted in PDF 1.6",
        ));
    }
    if !matches!(&model, b"GRAY" | b"RGB " | b"CMYK") && (output || &model != b"Lab ") {
        return Err(Failure::Violation(
            "ICC profile data color space is not permitted",
        ));
    }
    if !matches!(&bytes[20..24], b"XYZ " | b"Lab ") {
        return Err(invalid());
    }
    let count = word(bytes, 128).ok_or_else(invalid)?;
    let table_len = count
        .checked_mul(12)
        .and_then(|size| 132usize.checked_add(size))
        .filter(|&size| size <= bytes.len())
        .ok_or_else(invalid)?;
    for index in (132..table_len).step_by(12) {
        let at = word(bytes, index + 4).ok_or_else(invalid)?;
        let size = word(bytes, index + 8).ok_or_else(invalid)?;
        if at < table_len
            || at % 4 != 0
            || size < 8
            || at.checked_add(size).is_none_or(|end| end > bytes.len())
        {
            return Err(invalid());
        }
    }
    Ok(model)
}

fn word(bytes: &[u8], at: usize) -> Option<usize> {
    Some(u32::from_be_bytes(bytes.get(at..at.checked_add(4)?)?.try_into().ok()?) as usize)
}

fn profile_id(bytes: &mut [u8]) -> [u8; 16] {
    let stored: [u8; 16] = bytes[84..100]
        .try_into()
        .expect("ICC header has a profile ID field");
    if bytes[8] == 4 && stored != [0; 16] {
        return stored;
    }
    // ISO 15076-1:2005 §7.2.18, as referenced by ISO 15930-7 §6.4.3.3.
    bytes[44..48].fill(0);
    bytes[64..68].fill(0);
    bytes[84..100].fill(0);
    md5(bytes)
}

fn output_identity(doc: &Document) -> Result<Profile, Failure> {
    let intent = catalog_intent(doc)?;
    let (obj, reference) = doc.resolve_with_ref(output_stream(&intent)?)?;
    let (_, mut bytes) = decode_profile(doc, obj)?;
    let model = header_model(&bytes)?;
    if !matches!(&model, b"GRAY" | b"RGB " | b"CMYK") {
        return Err(Failure::Violation(
            "ICC profile data color space is not permitted",
        ));
    }
    // Class, edition, and stream N are evaluated independently by inspect.
    // They do not erase the Catalog header's evidence about the output model.
    let id = profile_id(&mut bytes);
    Ok(Profile {
        reference,
        model,
        id,
    })
}

/// Checks profiles only as graphics and group traversal observes their use.
/// A shared stream needs one finding, at its first inspected use.
pub(super) struct ProfileAudit<'a> {
    doc: &'a Document,
    output: Option<Profile>,
    seen: BTreeSet<Ref>,
    findings: Vec<PdfRuleResult>,
}

impl<'a> ProfileAudit<'a> {
    pub(super) fn new(doc: &'a Document) -> Self {
        let output = output_identity(doc).ok();
        Self {
            doc,
            output,
            seen: BTreeSet::new(),
            findings: Vec::new(),
        }
    }

    /// A model for PDF/X-4 color rules, derived only from the Catalog intent.
    pub(super) fn model(&self) -> Option<[u8; 4]> {
        self.output.as_ref().map(|profile| profile.model)
    }

    pub(super) fn observe(&mut self, profile: &Object, page: usize, owner: u32) {
        let (object, result) = match self.doc.resolve_with_ref(profile) {
            Ok((obj, reference)) => {
                if let Some(reference) = reference
                    && !self.seen.insert(reference)
                {
                    return;
                }
                (
                    reference.map_or(owner, |reference| reference.num),
                    parse_profile(self.doc, obj, reference, false),
                )
            }
            Err(error) => (owner, Err(error.into())),
        };
        let (profile_result, identity) = match result {
            Err(error) => (Err(error), None),
            Ok(profile) if &profile.model != b"CMYK" => (Ok(()), None),
            Ok(profile) => {
                let identity = match &self.output {
                    Some(output) if profile.same_profile(output) => Err(Failure::Violation(
                        "four-color ICCBased profile is identical to the PDF/X output profile",
                    )),
                    Some(_) => Ok(()),
                    None => Err(Failure::Indeterminate(
                        "cannot compare ICCBased identity without a resolved PDF/X output profile"
                            .into(),
                    )),
                };
                (Ok(()), Some(identity))
            }
        };
        self.findings.push(finding(
            "iccbased-profile-icc",
            ICC_CLAUSE,
            Some(page),
            Some(object),
            profile_result,
        ));
        if let Some(identity) = identity {
            self.findings.push(finding(
                "iccbased-output-profile-identity",
                ICC_CLAUSE,
                Some(page),
                Some(object),
                identity,
            ));
        }
    }

    pub(super) fn finish(self) -> Vec<PdfRuleResult> {
        self.findings
    }
}

#[cfg(test)]
mod tests;
