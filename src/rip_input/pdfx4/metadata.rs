//! Document identification and metadata rules of ISO 15930-7:2010.

mod date;
mod xml;

use std::collections::BTreeMap;

use crate::{
    error::Error,
    pdf::{Dict, Document, Object, pdf_doc_char},
};

use super::{PdfRuleResult, Verdict};
use xml::{Element, Name};

const MAX_XMP_BYTES: usize = 1024 * 1024;
const RDF: &str = "http://www.w3.org/1999/02/22-rdf-syntax-ns#";
const DC: &str = "http://purl.org/dc/elements/1.1/";
const PDF: &str = "http://ns.adobe.com/pdf/1.3/";
const XMP: &str = "http://ns.adobe.com/xap/1.0/";
const MM: &str = "http://ns.adobe.com/xap/1.0/mm/";
const PDFX: &str = "http://www.npes.org/pdfx/ns/id/";

#[derive(Clone)]
enum Problem {
    Invalid(&'static str),
    Unsupported(&'static str),
    Pdf(Error),
}
impl From<Error> for Problem {
    fn from(error: Error) -> Self {
        Self::Pdf(error)
    }
}
type Result<T> = std::result::Result<T, Problem>;

fn emit(
    reports: &mut Vec<PdfRuleResult>,
    id: &'static str,
    clause: &'static str,
    object: Option<u32>,
    result: Result<()>,
) {
    let (verdict, reason) = match result {
        Ok(()) => (Verdict::Satisfied, None),
        Err(Problem::Invalid(reason)) => (Verdict::Violation, Some(reason.to_owned())),
        Err(Problem::Unsupported(reason)) => (Verdict::Indeterminate, Some(reason.to_owned())),
        Err(Problem::Pdf(error)) => (Verdict::Indeterminate, Some(error.to_string())),
    };
    reports.push(PdfRuleResult::normative(
        id, clause, None, object, verdict, reason,
    ));
}

fn require(condition: bool, message: &'static str) -> Result<()> {
    if condition {
        Ok(())
    } else {
        Err(Problem::Invalid(message))
    }
}

fn check_trailer_id(doc: &Document) -> Result<()> {
    let Some(Object::Array(ids)) = doc.get(doc.trailer(), "ID")? else {
        return Err(Problem::Invalid(
            "trailer ID is missing or is not an array of two strings",
        ));
    };
    require(ids.len() == 2, "trailer ID must contain two strings")?;
    for id in &ids {
        require(
            matches!(doc.resolve(id)?, Object::String(_)),
            "trailer ID must contain two strings",
        )?;
    }
    Ok(())
}

#[derive(Clone, Copy)]
enum Value<'a> {
    Attribute(&'a str),
    Element(&'a Element),
}
impl<'a> Value<'a> {
    fn scalar(self) -> Result<&'a str> {
        match self {
            Self::Attribute(value) => Ok(value),
            Self::Element(element) if element.children.is_empty() => {
                Ok(element.attribute(RDF, "resource").unwrap_or(&element.text))
            }
            Self::Element(_) => Err(Problem::Unsupported("unsupported XMP value representation")),
        }
    }

    fn array(self, kind: &str) -> Result<&'a [Element]> {
        if let Self::Element(element) = self
            && let [child] = element.children.as_slice()
            && child.name.uri == RDF
            && child.name.local == kind
            && element.text.trim().is_empty()
            && child.text.trim().is_empty()
            && child
                .children
                .iter()
                .all(|li| li.name.uri == RDF && li.name.local == "li")
        {
            Ok(&child.children)
        } else {
            Err(Problem::Unsupported("unsupported XMP array representation"))
        }
    }

    fn default_language(self) -> Result<&'a str> {
        let mut matching = self
            .array("Alt")?
            .iter()
            .filter(|li| li.attribute(xml::XML, "lang") == Some("x-default"));
        match (matching.next(), matching.next()) {
            (Some(value), None) => Self::Element(value).scalar(),
            _ => Err(Problem::Invalid(
                "XMP Alt must have one x-default entry for the Info value",
            )),
        }
    }

    fn author(self) -> Result<&'a str> {
        match self.array("Seq")? {
            [author] => Self::Element(author).scalar(),
            _ => Err(Problem::Invalid(
                "XMP dc:creator must have one entry for Info Author",
            )),
        }
    }
}

#[derive(Default)]
struct Properties<'a> {
    values: BTreeMap<(&'a str, &'a str), Option<Value<'a>>>,
    prefixes_ok: bool,
    bad_identification_prefix: bool,
}

impl<'a> Properties<'a> {
    fn new(root: &'a Element) -> Result<Self> {
        let rdf = if root.name.uri == RDF && root.name.local == "RDF" {
            root
        } else if let [child] = root.children.as_slice()
            && root.name.uri == "adobe:ns:meta/"
            && matches!(root.name.local.as_str(), "xmpmeta" | "xapmeta")
            && root.text.trim().is_empty()
            && child.name.uri == RDF
            && child.name.local == "RDF"
        {
            child
        } else {
            return Err(Problem::Unsupported("unsupported XMP RDF envelope"));
        };
        require(
            rdf.text.trim().is_empty(),
            "unexpected text in XMP RDF graph",
        )?;
        let mut result = Self {
            prefixes_ok: true,
            ..Self::default()
        };
        for desc in &rdf.children {
            if desc.name.uri != RDF
                || desc.name.local != "Description"
                || desc.attribute(RDF, "nodeID").is_some()
                || desc.attribute(RDF, "ID").is_some()
            {
                return Err(Problem::Unsupported("unsupported XMP RDF subject"));
            }
            require(
                desc.text.trim().is_empty(),
                "unexpected text in XMP RDF description",
            )?;
            if desc
                .attribute(RDF, "about")
                .is_some_and(|value| !value.is_empty())
            {
                continue;
            }
            for (name, value) in &desc.attributes {
                result.add(name, Value::Attribute(value));
            }
            for child in &desc.children {
                result.add(&child.name, Value::Element(child));
            }
        }
        Ok(result)
    }

    fn add(&mut self, name: &'a Name, value: Value<'a>) {
        let prefix = match name.uri.as_str() {
            DC => "dc",
            PDF => "pdf",
            XMP => "xmp",
            MM => "xmpMM",
            PDFX => "pdfxid",
            _ => return,
        };
        self.prefixes_ok &= name.prefix == prefix;
        self.bad_identification_prefix |= name.uri == PDFX && name.prefix != "pdfxid";
        self.values
            .entry((&name.uri, &name.local))
            .and_modify(|duplicate| *duplicate = None)
            .or_insert(Some(value));
    }

    fn get(&self, uri: &str, local: &str) -> Result<Value<'a>> {
        match self.values.get(&(uri, local)) {
            Some(Some(value)) => Ok(*value),
            Some(None) => Err(Problem::Unsupported(
                "multiple XMP values for one document property",
            )),
            None => Err(Problem::Invalid("required XMP property is missing")),
        }
    }
}

struct Rule {
    id: &'static str,
    clause: &'static str,
    uri: &'static str,
    key: &'static str,
    check: fn(Value<'_>) -> Result<()>,
}

fn nonempty(value: Value<'_>) -> Result<()> {
    require(!value.scalar()?.is_empty(), "required XMP value is empty")
}

fn date_value(value: Value<'_>) -> Result<()> {
    date::xmp(value.scalar()?).map(|_| ())
}

fn document_id(value: Value<'_>) -> Result<()> {
    let text = value.scalar()?;
    let Some((scheme, _)) = text.split_once(':') else {
        return Err(Problem::Invalid("XMP DocumentID must be an absolute URI"));
    };
    require(
        scheme
            .as_bytes()
            .first()
            .is_some_and(u8::is_ascii_alphabetic)
            && scheme
                .bytes()
                .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'+' | b'-' | b'.'))
            && !text.chars().any(char::is_whitespace),
        "XMP DocumentID must be an absolute URI",
    )
}

fn title(value: Value<'_>) -> Result<()> {
    let values = value.array("Alt")?;
    let mut empty = false;
    let mut nonempty = false;
    for entry in values {
        if Value::Element(entry).scalar()?.is_empty() {
            empty = true;
        } else {
            nonempty = true;
        }
    }
    require(nonempty, "XMP title has no text")?;
    if empty {
        return Err(Problem::Unsupported(
            "some XMP title alternatives are empty",
        ));
    }
    Ok(())
}

fn version(value: Value<'_>) -> Result<()> {
    require(
        value.scalar()? == "PDF/X-4",
        "XMP GTS_PDFXVersion must be PDF/X-4",
    )
}

fn trapped(value: Value<'_>) -> Result<()> {
    require(
        matches!(value.scalar()?, "True" | "False"),
        "XMP Trapped must be True or False",
    )
}

const PROPERTIES: &[Rule] = &[
    Rule {
        id: "pdfx4-declaration",
        clause: "6.11",
        uri: PDFX,
        key: "GTS_PDFXVersion",
        check: version,
    },
    Rule {
        id: "xmp-document-id",
        clause: "6.10.4",
        uri: MM,
        key: "DocumentID",
        check: document_id,
    },
    Rule {
        id: "xmp-version-id",
        clause: "6.10.4",
        uri: MM,
        key: "VersionID",
        check: nonempty,
    },
    Rule {
        id: "xmp-rendition-class",
        clause: "6.10.4",
        uri: MM,
        key: "RenditionClass",
        check: nonempty,
    },
    Rule {
        id: "xmp-create-date",
        clause: "6.10.4",
        uri: XMP,
        key: "CreateDate",
        check: date_value,
    },
    Rule {
        id: "xmp-modify-date",
        clause: "6.10.4",
        uri: XMP,
        key: "ModifyDate",
        check: date_value,
    },
    Rule {
        id: "xmp-metadata-date",
        clause: "6.10.4",
        uri: XMP,
        key: "MetadataDate",
        check: date_value,
    },
    Rule {
        id: "xmp-title",
        clause: "6.10.4",
        uri: DC,
        key: "title",
        check: title,
    },
    Rule {
        id: "xmp-trapped",
        clause: "6.9",
        uri: PDF,
        key: "Trapped",
        check: trapped,
    },
];

fn pdf_text(bytes: &[u8]) -> Result<String> {
    if let Some(be) = bytes.strip_prefix(&[0xfe, 0xff]) {
        let (words, remainder) = be.as_chunks::<2>();
        require(remainder.is_empty(), "invalid UTF-16 Info text string")?;
        let words: Vec<_> = words.iter().copied().map(u16::from_be_bytes).collect();
        String::from_utf16(&words).map_err(|_| Problem::Invalid("invalid UTF-16 Info text string"))
    } else {
        bytes
            .iter()
            .map(|&byte| {
                pdf_doc_char(byte)
                    .ok_or(Problem::Invalid("invalid PDFDocEncoding Info text string"))
            })
            .collect()
    }
}

fn compare_text(doc: &Document, info: &Dict, props: &Properties<'_>) -> Result<()> {
    for (key, uri, prop) in [
        ("Title", DC, "title"),
        ("Author", DC, "creator"),
        ("Subject", DC, "description"),
        ("Keywords", PDF, "Keywords"),
        ("Creator", XMP, "CreatorTool"),
        ("Producer", PDF, "Producer"),
        ("GTS_PDFXVersion", PDFX, "GTS_PDFXVersion"),
        ("Trapped", PDF, "Trapped"),
    ] {
        let Some(value) = doc.get(info, key)? else {
            continue;
        };
        let actual = match value {
            Object::Name(bytes) if key == "Trapped" => {
                require(
                    matches!(bytes.as_slice(), b"True" | b"False"),
                    "invalid Info Trapped name",
                )?;
                String::from_utf8(bytes).map_err(|_| Problem::Invalid("invalid Info Trapped"))?
            }
            Object::String(bytes) if key != "Trapped" => {
                if key == "GTS_PDFXVersion" {
                    require(
                        !bytes.starts_with(&[0xfe, 0xff]),
                        "Info GTS_PDFXVersion requires PDFDocEncoding",
                    )?;
                }
                pdf_text(&bytes)?
            }
            _ => {
                return Err(Problem::Invalid(
                    "an Info entry has the wrong type for XMP comparison",
                ));
            }
        };
        let value = props.get(uri, prop)?;
        let expected = match key {
            "Title" | "Subject" => value.default_language(),
            "Author" => value.author(),
            _ => value.scalar(),
        }?;
        require(
            actual == expected,
            "Info text differs from its corresponding XMP value",
        )?;
    }
    Ok(())
}

fn compare_dates(doc: &Document, info: &Dict, props: &Properties<'_>) -> Result<()> {
    for (key, prop) in [("CreationDate", "CreateDate"), ("ModDate", "ModifyDate")] {
        match doc.get(info, key)? {
            None => {}
            Some(Object::String(bytes)) => {
                let actual = date::pdf(&pdf_text(&bytes)?)?;
                let expected = date::xmp(props.get(XMP, prop)?.scalar()?)?;
                require(
                    actual == expected,
                    "Info date differs from its corresponding XMP value",
                )?;
            }
            _ => return Err(Problem::Invalid("Info date must be a PDF string")),
        }
    }
    Ok(())
}

fn inspect_info(doc: &Document, props: Result<&Properties<'_>>, reports: &mut Vec<PdfRuleResult>) {
    let Some(info) = doc.trailer().get(b"Info".as_slice()) else {
        return;
    };
    let (info, object) = match doc.resolve_with_ref(info) {
        Ok((Object::Null, _)) => return,
        Ok((Object::Dict(info), reference)) => (info, reference.map(|r| r.num)),
        Ok((_, reference)) => {
            emit(
                reports,
                "xmp-info-dictionary",
                "6.10.2",
                reference.map(|r| r.num),
                Err(Problem::Invalid("Info must be a dictionary")),
            );
            return;
        }
        Err(error) => {
            emit(
                reports,
                "xmp-info-dictionary",
                "6.10.2",
                error.object(),
                Err(error.into()),
            );
            return;
        }
    };
    emit(
        reports,
        "pdfx4-info-conformance-key",
        "6.11",
        object,
        require(
            !info.contains_key(b"GTS_PDFXConformance".as_slice()),
            "Info GTS_PDFXConformance is forbidden",
        ),
    );
    if [
        "Title",
        "Author",
        "Subject",
        "Keywords",
        "Creator",
        "Producer",
        "GTS_PDFXVersion",
        "Trapped",
    ]
    .iter()
    .any(|key| info.contains_key(key.as_bytes()))
    {
        emit(
            reports,
            "xmp-info-text",
            "6.10.2",
            object,
            props
                .clone()
                .and_then(|props| compare_text(doc, &info, props)),
        );
    }
    if ["CreationDate", "ModDate"]
        .iter()
        .any(|key| info.contains_key(key.as_bytes()))
    {
        emit(
            reports,
            "xmp-info-dates",
            "6.10.2",
            object,
            props.and_then(|props| compare_dates(doc, &info, props)),
        );
    }
}

fn xmp_stream(doc: &Document, reports: &mut Vec<PdfRuleResult>) -> Result<(Vec<u8>, Option<u32>)> {
    let catalog = doc.catalog()?;
    let reference = catalog_number(doc);
    let Some(metadata) = catalog.get(b"Metadata".as_slice()) else {
        return Err(Problem::Invalid("Catalog Metadata stream is missing"));
    };
    let (metadata, target) = doc.resolve_with_ref(metadata)?;
    let object = target.map(|r| r.num).or(reference);
    let Object::Stream(stream) = metadata else {
        return Err(Problem::Invalid("Catalog Metadata must be a stream"));
    };
    emit(
        reports,
        "xmp-stream-filter",
        "6.10.1",
        object,
        require(
            !stream.dict.contains_key(b"Filter".as_slice()),
            "XMP metadata stream must not use Filter",
        ),
    );
    let checked_type = doc
        .get(&stream.dict, "Type")?
        .as_ref()
        .and_then(Object::as_name)
        == Some(b"Metadata")
        && doc
            .get(&stream.dict, "Subtype")?
            .as_ref()
            .and_then(Object::as_name)
            == Some(b"XML");
    require(
        checked_type,
        "XMP metadata stream requires Type Metadata and Subtype XML",
    )?;
    if stream.data.len() > MAX_XMP_BYTES {
        return Err(Problem::Unsupported("XMP stream byte limit exceeded"));
    }
    let bytes = doc.stream_data_with_limit(&stream, MAX_XMP_BYTES)?;
    Ok((bytes, object))
}

fn catalog_number(doc: &Document) -> Option<u32> {
    match doc.trailer().get(b"Root".as_slice()) {
        Some(Object::Ref(reference)) => Some(reference.num),
        _ => None,
    }
}

pub(super) fn inspect(doc: &Document) -> Vec<PdfRuleResult> {
    let mut reports = Vec::new();
    emit(
        &mut reports,
        "trailer-id",
        "6.10.4",
        None,
        check_trailer_id(doc),
    );
    let catalog = catalog_number(doc);
    let stream = xmp_stream(doc, &mut reports);
    let object = stream.as_ref().map_or(catalog, |(_, object)| *object);
    emit(
        &mut reports,
        "xmp-catalog-metadata",
        "6.10.1",
        object,
        stream.as_ref().map(|_| ()).map_err(Clone::clone),
    );
    let xml = stream.and_then(|(bytes, _)| {
        let parsed = xml::parse(&bytes);
        emit(
            &mut reports,
            "xmp-xml",
            "6.10.6",
            object,
            parsed.as_ref().map(|_| ()).map_err(Clone::clone),
        );
        parsed
    });
    if let Ok((_, obsolete_header)) = &xml {
        emit(
            &mut reports,
            "xmp-packet-header",
            "6.10.3",
            object,
            require(
                !obsolete_header,
                "obsolete bytes or encoding in XMP packet header",
            ),
        );
    }
    let properties = xml
        .as_ref()
        .map_err(Clone::clone)
        .and_then(|(root, _)| Properties::new(root));
    let properties = properties.as_ref().map_err(Clone::clone);
    if xml.is_ok() {
        emit(
            &mut reports,
            "xmp-rdf-document-properties",
            "6.10.6",
            object,
            properties.as_ref().map(|_| ()).map_err(Clone::clone),
        );
    }
    if let Ok(properties) = &properties {
        emit(
            &mut reports,
            "xmp-required-prefixes",
            "6.10.1",
            object,
            require(
                properties.prefixes_ok,
                "XMP property uses a non-standard namespace prefix",
            ),
        );
        emit(
            &mut reports,
            "pdfx4-identification-properties",
            "6.11",
            object,
            require(
                properties
                    .values
                    .keys()
                    .all(|&(uri, key)| uri != PDFX || key == "GTS_PDFXVersion"),
                "only GTS_PDFXVersion is permitted in the pdfxid namespace",
            ),
        );
    }
    for rule in PROPERTIES {
        let finding = properties
            .clone()
            .and_then(|props| {
                if rule.uri == PDFX {
                    require(
                        !props.bad_identification_prefix,
                        "PDF/X identification requires the pdfxid prefix",
                    )?;
                }
                props.get(rule.uri, rule.key)
            })
            .and_then(rule.check);
        emit(&mut reports, rule.id, rule.clause, object, finding);
    }
    inspect_info(doc, properties, &mut reports);
    reports
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn adr0103_i2_cross_reference_stream_trailer() {
        let mut pdf = b"%PDF-1.6\n".to_vec();
        let root = pdf.len() as u32;
        pdf.extend_from_slice(b"1 0 obj\n<< /Type /Catalog /Pages 2 0 R >>\nendobj\n");
        let pages = pdf.len() as u32;
        pdf.extend_from_slice(b"2 0 obj\n<< /Type /Pages /Kids [] /Count 0 >>\nendobj\n");
        let xref = pdf.len() as u32;
        pdf.extend_from_slice(b"3 0 obj\n<< /Type /XRef /Size 4 /Root 1 0 R /W [1 4 2] /ID [(id1)(id2)] /Length 28 >>\nstream\n");
        pdf.extend_from_slice(&[0, 0, 0, 0, 0, 255, 255]);
        for offset in [root, pages, xref] {
            pdf.push(1);
            pdf.extend_from_slice(&offset.to_be_bytes());
            pdf.extend_from_slice(&[0, 0]);
        }
        pdf.extend_from_slice(
            format!("\nendstream\nendobj\nstartxref\n{xref}\n%%EOF\n").as_bytes(),
        );
        let doc = Document::parse(&pdf).unwrap();
        assert!(check_trailer_id(&doc).is_ok());
    }

    #[test]
    fn adr0103_i1_pdfxid_namespace_and_property_forms() {
        let base = include_str!("test-xmp.xml");
        let cases = [
            (base.to_owned(), true, true),
            (
                base.replace(" pdfxid:GTS_PDFXVersion=\"PDF/X-4\"", "")
                    .replace("</rdf:Description>", "<pdfxid:GTS_PDFXVersion>PDF/X&#45;4</pdfxid:GTS_PDFXVersion></rdf:Description>"),
                true,
                true,
            ),
            (base.replace("pdfxid:", "other:").replace("xmlns:pdfxid=", "xmlns:other="), true, false),
            (base.replace("http://www.npes.org/pdfx/ns/id/", "urn:other"), false, true),
        ];
        for (packet, recognized, prefix_ok) in cases {
            let (root, _) = xml::parse(packet.as_bytes()).ok().unwrap();
            let properties = Properties::new(&root).ok().unwrap();
            assert_eq!(
                properties
                    .get(PDFX, "GTS_PDFXVersion")
                    .and_then(version)
                    .is_ok(),
                recognized
            );
            assert_eq!(!properties.bad_identification_prefix, prefix_ok);
        }
    }
}
