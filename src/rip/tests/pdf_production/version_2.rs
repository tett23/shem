//! Version 2 of plates.json and the plates without a TIFF (docs/adr/0145).

use super::*;
use crate::error::Result;
use crate::rip::PageTiffs;

const OVERPRINT: &str = "/ExtGState << /OV << /OP true /op true /OPM 1 >> \
                         /Stroke << /OP true /op false >> >>";
const BASE: &str = "1 .5 0 .25 k 0 0 2 1 re f /Varnish cs .5 scn 1 0 2 1 re f";

fn separations(names: &[&str]) -> String {
    let spaces: String = names
        .iter()
        .map(|name| format!("/{name} [/Separation /{name} /DeviceCMYK {MAGENTA}] "))
        .collect();
    format!("{OVERPRINT} /ColorSpace << {spaces} >>")
}

/// A version 2 entry of a plate with the color of `MAGENTA`.
fn entry(name: &str, role: &str, material: &str) -> String {
    let max_um = if role == "height" { "500" } else { "null" };
    format!(
        r#"{{"name":"{name}","role":"{role}","cmyk":[0,65535,0,0],"maxUm":{max_um},"material":{material}}}"#
    )
}

/// Produces the PDF for the given TIFF plates in addition to C, M, Y and K.
fn produce(version: u8, pdf: &[u8], entries: &[String], names: &[&[u8]]) -> Result<Vec<PageTiffs>> {
    let profile = fixture_proof_profile();
    let options = PdfRipOptions {
        profile: Some(&profile),
        ..Default::default()
    };
    let manifest = versioned_platefile(version, pdf, &entries.join(","));
    tiff_job(names).render_pdf(pdf, Some(manifest.as_bytes()), options)
}

fn message(result: Result<Vec<PageTiffs>>) -> String {
    result.unwrap_err().to_string()
}

#[test]
fn adr0145_i1_version_1_is_unchanged() {
    // The digests and the messages were recorded at a59c2b1.
    let old = |role, max_um| {
        format!(r#"{{"name":"Varnish","role":"{role}","cmyk":[0,65535,0,0],"maxUm":{max_um}}}"#)
    };
    let pdf = page_pdf("0 0 4 1", &separations(&["Varnish"]), BASE, &[]);
    for role in [
        "spot",
        "white",
        "varnish",
        "op-varnish",
        "high-uv",
        "emboss",
        "pseudo-emboss",
        "foil",
        "height",
    ] {
        let max_um = if role == "height" { "500" } else { "null" };
        let pages = produce(1, &pdf, &[old(role, max_um)], &[b"Varnish"]).unwrap();
        assert_eq!(pages.len(), 1);
        let digests: Vec<String> = pages[0]
            .plates
            .iter()
            .map(|plate| {
                let digest = crate::rip_input::digest(&plate.tiff);
                let hex: String = digest[..8].iter().map(|b| format!("{b:02x}")).collect();
                format!("{} {hex}", plate.path)
            })
            .collect();
        assert_eq!(
            digests,
            [
                "1/43.tiff ac25278b1d7c0e11",
                "1/4d.tiff 7fff5f667d531d8a",
                "1/59.tiff b4e509801328e398",
                "1/4b.tiff 48c543b81f9bea80",
                "1/5661726e697368.tiff 4fa0816701079aff",
            ],
            "{role}"
        );
        assert!(pages[0].unprinted.is_empty());
    }

    let keys = "invalid plates.json: expected name, role, cmyk and maxUm";
    let role = "invalid plates.json: unknown role";
    let height = "invalid plates.json: maxUm must be positive for height and null for other roles";
    for (entry, expected) in [
        (entry("Varnish", "varnish", "null"), keys),
        (
            r#"{"name":"Varnish","role":"varnish","cmyk":[0,65535,0,0]}"#.to_owned(),
            keys,
        ),
        (old("deboss", "null"), role),
        (old("cut", "null"), role),
        (old("crease", "null"), role),
        (old("perforate", "null"), role),
        (old("die", "null"), role),
        (old("varnish", "500"), height),
        (old("height", "null"), height),
    ] {
        assert_eq!(
            message(produce(
                1,
                &pdf,
                std::slice::from_ref(&entry),
                &[b"Varnish"]
            )),
            expected,
            "{entry}"
        );
    }
    assert_eq!(
        message(produce(1, &pdf, &[old("spot", "null")], &[])),
        "page 1: contone, output and delivery plate names must match"
    );
}

#[test]
fn adr0145_i2_i3_unprinted_plates_have_no_tiff() {
    let varnish = entry("Varnish", "varnish", "null");
    let plain = page_pdf("0 0 4 1", &separations(&["Varnish"]), BASE, &[]);
    let expected = produce(2, &plain, std::slice::from_ref(&varnish), &[b"Varnish"]).unwrap();
    assert_eq!(expected[0].plates.len(), 5);
    assert!(expected[0].unprinted.is_empty());

    for (name, role) in [
        ("cut", PlateRole::Cut),
        ("crease", PlateRole::Crease),
        ("perforate", PlateRole::Perforate),
    ] {
        // The second plate sorts before Varnish and the first one after it.
        let lines = "/OV gs .5 w /Way CS 1 SCN 0 .5 m 4 .5 l S /Die CS 1 SCN 1 0 2 1 re S";
        for ops in [format!("{BASE} {lines}"), format!("q {lines} Q {BASE}")] {
            let pdf = page_pdf(
                "0 0 4 1",
                &separations(&["Varnish", "Die", "Way"]),
                &ops,
                &[],
            );
            let entries = [
                entry("Way", name, "null"),
                varnish.clone(),
                entry("Die", name, r#""steel""#),
            ];
            let pages = produce(2, &pdf, &entries, &[b"Varnish"]).unwrap();
            assert_eq!(pages[0].plates, expected[0].plates, "{ops}");
            assert_eq!(
                pages[0].unprinted,
                [b"Die", b"Way"].map(|name| crate::rip::UnprintedPlate {
                    name: name.to_vec(),
                    role,
                })
            );

            let error = message(produce(2, &pdf, &entries, &[b"Varnish", b"Die"]));
            assert!(
                error.contains("Die") && error.contains(&format!("({name})")),
                "{error}"
            );
            assert!(!error.contains("page"), "before any page: {error}");
        }
    }

    let empty = page_pdf("0 0 4 1", "", "1 0 0 0 k 0 0 1 1 re f", &[]);
    let pages = produce(2, &empty, &[], &[]).unwrap();
    assert_eq!(pages[0].plates.len(), 4);
    assert!(pages[0].unprinted.is_empty());
}

#[test]
fn adr0145_i3_knockout_by_an_unprinted_plate_stops() {
    let shading = format!(
        "/Shading << /Sh << /ShadingType 2 /ColorSpace [/Separation /Die /DeviceCMYK {MAGENTA}] \
         /Coords [0 0 4 0] /Extend [true true] \
         /Function << /FunctionType 2 /Domain [0 1] /C0 [0] /C1 [1] /N 1 >> >> >>"
    );
    let resources = format!(
        "{OVERPRINT} {shading} /ColorSpace << /Die [/Separation /Die /DeviceCMYK {MAGENTA}] \
         /All [/Separation /All /DeviceCMYK {MAGENTA}] \
         /Mix [/DeviceN [/Cyan /Die] /DeviceCMYK 5 0 R \
         << /Colorants << /Die [/Separation /Die /DeviceCMYK {MAGENTA}] >> >>] >>"
    );
    let transform = "<< /FunctionType 4 /Domain [0 1 0 1] /Range [0 1 0 1 0 1 0 1] /Length 13 >>\n\
                     stream\n{ pop 0 0 0 }\nendstream";
    let run = |role: &str, ops: &str| {
        let pdf = page_pdf("0 0 4 1", &resources, ops, &[transform]);
        produce(2, &pdf, &[entry("Die", role, "null")], &[])
    };
    let stencil = "/Die cs 1 scn 4 0 0 1 0 0 cm BI /W 1 /H 1 /IM true /BPC 1 ID \0 EI";
    for (kind, ops) in [
        ("fill", "/Die cs 1 scn 0 0 1 1 re f"),
        ("zero tint", "/Die cs 0 scn 0 0 1 1 re f"),
        ("DeviceN fill", "/Mix cs 1 1 scn 0 0 1 1 re f"),
        ("stroke", "/Die CS 1 SCN 0 .5 m 4 .5 l S"),
        ("stencil", stencil),
        ("shading", "/Sh sh"),
    ] {
        for state in ["", "/Stroke gs"] {
            let result = run("cut", &format!("{state} {ops}"));
            if (kind, state) == ("stroke", "/Stroke gs") {
                assert!(result.is_ok(), "an overprinting stroke");
                continue;
            }
            let error = result.unwrap_err();
            assert_eq!(error.page(), Some(1), "{kind}: {error}");
            assert!(error.message().contains("Die"), "{kind}: {error}");
        }
        assert!(run("cut", &format!("/OV gs {ops}")).is_ok(), "{kind}");
        // Outside the output box, by a clip or by its place.
        for outside in ["10 0 1 1 re W n", "1 0 0 1 10 0 cm 0 0 4 1 re W n"] {
            assert!(run("cut", &format!("{outside} {ops}")).is_ok(), "{kind}");
        }
    }
    // A sampled image of a spot stops, as before, whatever it covers.
    let image = "/Die cs 4 0 0 1 0 0 cm BI /W 1 /H 1 /CS /Die /BPC 8 ID \0 EI";
    let error = run("cut", image).unwrap_err();
    assert!(error.message().contains("sampled spot colors"), "{error}");
    let outside = "1 0 0 1 10 0 cm /Die cs 1 scn 0 0 1 1 re f";
    assert!(run("cut", outside).is_ok());

    for role in ["deboss", "cut", "crease", "perforate"] {
        let all = "/All cs 1 scn 0 0 1 1 re f";
        let result = if role == "deboss" {
            let pdf = page_pdf("0 0 4 1", &resources, all, &[transform]);
            produce(2, &pdf, &[entry("Die", role, "null")], &[b"Die"])
        } else {
            run(role, all)
        };
        assert!(message(result).contains("Separation All"), "{role}");
        if role != "deboss" {
            assert!(run(role, "10 0 1 1 re W n /All cs 1 scn 0 0 1 1 re f").is_ok());
        }
    }
}

#[test]
fn adr0145_i4_material_does_not_change_tiffs() {
    let pdf = page_pdf("0 0 4 1", &separations(&["Varnish"]), BASE, &[]);
    let run = |material| {
        let entries = [entry("Varnish", "foil", material)];
        produce(2, &pdf, &entries, &[b"Varnish"])
    };
    let expected = run("null").unwrap();
    assert_eq!(expected[0].plates.len(), 5);
    for material in [r#""金 1 号""#, r#""x""#, r#"" ""#] {
        assert_eq!(run(material).unwrap(), expected, "{material}");
    }
    for material in [r#""""#, "1", "false", "[]"] {
        let error = message(run(material));
        assert!(error.contains("material"), "{material}: {error}");
    }

    let read = |material| {
        let manifest = versioned_platefile(2, &pdf, &entry("Varnish", "foil", material));
        let file = PlateFile::parse(manifest.as_bytes()).unwrap();
        file.plates[b"Varnish".as_slice()].material.clone()
    };
    assert_eq!(read(r#""金 1 号""#).as_deref(), Some("金 1 号"));
    assert_eq!(read("null"), None);
}

#[test]
fn adr0145_i5_unknown_fields_and_roles_stop() {
    let pdf = page_pdf("0 0 4 1", &separations(&["Varnish"]), BASE, &[]);
    let valid = entry("Varnish", "foil", "null");
    let run =
        |version, entry: &str| message(produce(version, &pdf, &[entry.to_owned()], &[b"Varnish"]));
    for version in [0, 3, 255] {
        assert!(run(version, &valid).contains("version must be"));
    }
    let keys = "expected name, role, cmyk, maxUm and material";
    for (from, to, expected) in [
        (r#""maxUm":null,"#, "", keys),
        (r#","material":null"#, "", keys),
        (
            r#""material":null"#,
            r#""material":null,"color":null"#,
            keys,
        ),
        (r#""role":"foil""#, r#""role":"die""#, "unknown role"),
        (r#""role":"foil""#, r#""role":"Cut""#, "unknown role"),
        (r#""foil""#, r#""height""#, "maxUm must be positive"),
    ] {
        let changed = valid.replace(from, to);
        assert_ne!(changed, valid);
        let error = run(2, &changed);
        assert!(error.contains(expected), "{changed}: {error}");
    }
    for role in ["spot", "foil", "deboss", "cut", "crease", "perforate"] {
        let entry = entry("Varnish", role, "null").replace(r#""maxUm":null"#, r#""maxUm":100"#);
        assert!(run(2, &entry).contains("maxUm must be positive"), "{role}");
    }
    for role in [
        "spot",
        "white",
        "varnish",
        "op-varnish",
        "high-uv",
        "emboss",
        "pseudo-emboss",
        "foil",
        "height",
        "deboss",
    ] {
        let entries = [entry("Varnish", role, "null")];
        let pages = produce(2, &pdf, &entries, &[b"Varnish"]).unwrap();
        assert_eq!(pages[0].plates.len(), 5, "{role}");
    }
}
