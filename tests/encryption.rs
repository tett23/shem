//! Encrypted PDFs read with passwords (docs/adr/0063).

#[path = "common/pdfcrypt.rs"]
mod pdfcrypt;

use pdfcrypt::{Encryption, Obj, sample_objects, write};
use shem::pdf::Document;
use shem::raster::Canvas;
use shem::render::render_page;
use std::path::PathBuf;
use std::process::Command;

/// The images of every page at 72 dpi.
fn images(doc: &Document) -> Vec<Canvas> {
    doc.pages()
        .unwrap()
        .iter()
        .map(|page| render_page(doc, page, 72).unwrap())
        .collect()
}

fn open(pdf: &[u8], password: &str) -> Result<Document, String> {
    Document::parse_with_password(pdf, password).map_err(|e| e.to_string())
}

fn plain_images() -> Vec<Canvas> {
    images(&Document::parse(&write(&sample_objects(), None)).unwrap())
}

fn encrypted(e: &Encryption) -> Vec<u8> {
    write(&sample_objects(), Some(e))
}

fn error_of(pdf: &[u8], password: &str) -> String {
    match open(pdf, password).and_then(|doc| {
        doc.pages().map_err(|e| e.to_string()).and_then(|pages| {
            pages
                .iter()
                .try_for_each(|p| render_page(&doc, p, 72).map(|_| ()))
                .map_err(|e| e.to_string())
        })
    }) {
        Ok(()) => panic!("no error"),
        Err(e) => e,
    }
}

/// A new empty directory for a test.
fn scratch(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("shem-encryption-{}-{name}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

fn shem(args: &[&str], password_variable: Option<&str>) -> (i32, String) {
    let mut command = Command::new(env!("CARGO_BIN_EXE_shem"));
    command.args(args).env_remove("SHEM_PASSWORD");
    if let Some(value) = password_variable {
        command.env("SHEM_PASSWORD", value);
    }
    let out = command.output().unwrap();
    (
        out.status.code().unwrap(),
        String::from_utf8(out.stderr).unwrap(),
    )
}

/// The existing goldens of sample at 100 dpi come out the same with a
/// password on the command line.
#[test]
fn adr0063_i1_unencrypted_pdfs_ignore_the_password() {
    let dir = scratch("i1");
    let input = format!(
        "{}/tests/fixtures/golem/sample.pdf",
        env!("CARGO_MANIFEST_DIR")
    );
    let out = dir.join("out");
    let (status, err) = shem(
        &[
            "render",
            "--dpi",
            "100",
            "--password",
            "x",
            &input,
            out.to_str().unwrap(),
        ],
        None,
    );
    assert_eq!(status, 0, "{err}");
    let mut names: Vec<_> = std::fs::read_dir(&out)
        .unwrap()
        .map(|e| e.unwrap().file_name().into_string().unwrap())
        .collect();
    names.sort();
    assert!(!names.is_empty());
    names.iter().enumerate().for_each(|(i, name)| {
        let golden = format!(
            "{}/tests/golden/sample-{}.png",
            env!("CARGO_MANIFEST_DIR"),
            i + 1
        );
        assert_eq!(
            std::fs::read(out.join(name)).unwrap(),
            std::fs::read(golden).unwrap(),
            "{name}"
        );
    });
    let pdf = write(&sample_objects(), None);
    assert_eq!(images(&open(&pdf, "x").unwrap()), plain_images());
}

/// R 2 to 6 give the images of the same PDF without encryption, and the
/// file does not show the strings and the streams in the clear.
#[test]
fn adr0063_a1_i4_every_revision_renders_as_the_unencrypted_pdf() {
    let plain = plain_images();
    let cases = [
        (Encryption::new(2, b"", b"owner"), ""),
        (Encryption::new(3, b"user", b"owner"), "user"),
        (Encryption::new(4, b"user", b"owner"), "user"),
        (Encryption::new(5, b"user", b"owner"), "user"),
        (
            Encryption::new(6, "パスワード".as_bytes(), b"owner"),
            "パスワード",
        ),
    ];
    cases.iter().for_each(|(e, password)| {
        let pdf = encrypted(e);
        let text = String::from_utf8_lossy(&pdf);
        assert!(
            !text.contains("re f"),
            "R {}: content in the clear",
            e.revision
        );
        assert!(
            !text.contains("6120736563726574207469746C65"),
            "R {}: string in the clear",
            e.revision
        );
        let doc = open(&pdf, password).unwrap_or_else(|m| panic!("R {}: {m}", e.revision));
        assert_eq!(images(&doc), plain, "R {}", e.revision);
    });
}

/// RC4 under V 4 (the crypt filter V2) reads as well.
#[test]
fn adr0063_a1_r4_with_the_rc4_crypt_filter() {
    let mut e = Encryption::new(4, b"user", b"owner");
    e.cipher = pdfcrypt::Cipher::Rc4;
    assert_eq!(
        images(&open(&encrypted(&e), "user").unwrap()),
        plain_images()
    );
}

/// An empty user password opens without a password, and the owner
/// password gives the same image; with R 4, the owner password alone opens
/// a PDF with a user password.
#[test]
fn adr0063_i2_owner_and_user_passwords_give_the_same_image() {
    [2, 3, 4, 5, 6].iter().for_each(|&revision| {
        let pdf = encrypted(&Encryption::new(revision, b"", b"owner"));
        let without = images(&Document::parse(&pdf).unwrap());
        assert_eq!(
            images(&open(&pdf, "owner").unwrap()),
            without,
            "R {revision}"
        );
        let pdf = encrypted(&Encryption::new(revision, b"user", b"owner"));
        assert_eq!(
            images(&open(&pdf, "owner").unwrap()),
            images(&open(&pdf, "user").unwrap()),
            "R {revision}"
        );
    });
}

/// A wrong password, or none where one is needed, is an error before any
/// image; the command line writes no file.
#[test]
fn adr0063_i3_a_wrong_password_is_an_error() {
    [2, 3, 4, 5, 6].iter().for_each(|&revision| {
        let pdf = encrypted(&Encryption::new(revision, b"user", b"owner"));
        assert_eq!(error_of(&pdf, "nobody"), "wrong password", "R {revision}");
        assert_eq!(error_of(&pdf, ""), "a password is required", "R {revision}");
    });
    let dir = scratch("i3");
    let input = dir.join("in.pdf");
    std::fs::write(&input, encrypted(&Encryption::new(6, b"user", b"owner"))).unwrap();
    let out = dir.join("out");
    let (status, err) = shem(
        &[
            "render",
            "--password",
            "nobody",
            input.to_str().unwrap(),
            out.to_str().unwrap(),
        ],
        None,
    );
    assert_eq!(status, 1);
    assert!(err.ends_with("wrong password\n"), "{err}");
    assert!(!out.exists());
}

/// The command line takes the password from `--password`, else from
/// SHEM_PASSWORD; the option wins.
#[test]
fn adr0063_i4_the_command_line_takes_the_password_from_the_option_or_the_environment() {
    let dir = scratch("cli");
    let input = dir.join("in.pdf");
    std::fs::write(&input, encrypted(&Encryption::new(4, b"user", b"owner"))).unwrap();
    let input = input.to_str().unwrap();
    let render = |name: &str, password: Option<&str>, variable: Option<&str>| {
        let out = dir.join(name);
        let mut args = vec!["render", "--dpi", "72", "--format", "ppm"];
        if let Some(p) = password {
            args.extend(["--password", p]);
        }
        let out_str = out.to_str().unwrap().to_string();
        args.extend([input, &out_str]);
        let (status, err) = shem(&args, variable);
        (status, err, std::fs::read(out.join("page-0001.ppm")).ok())
    };
    let (status, err, option) = render("option", Some("user"), None);
    assert_eq!(status, 0, "{err}");
    let (status, err, variable) = render("variable", None, Some("owner"));
    assert_eq!(status, 0, "{err}");
    assert_eq!(option, variable);
    let (status, err, both) = render("both", Some("user"), Some("nobody"));
    assert_eq!(status, 0, "{err}");
    assert_eq!(both, option);
    let (status, err, none) = render("none", None, None);
    assert_eq!(status, 1);
    assert!(err.ends_with("a password is required\n"), "{err}");
    assert_eq!(none, None);
}

/// Only the first 32 bytes of a password of R 2 to 4, and the first 127
/// bytes of one of R 5 and 6, count.
#[test]
fn adr0063_i7_only_the_leading_bytes_of_a_password_count() {
    let long = |n: usize| -> String { (0..n).map(|i| char::from(b'a' + (i % 26) as u8)).collect() };
    let change = |s: &str, at: usize| -> String {
        s.char_indices()
            .map(|(i, c)| if i == at { '#' } else { c })
            .collect()
    };
    let r3 = long(33);
    let pdf = encrypted(&Encryption::new(3, r3.as_bytes(), b"owner"));
    assert!(open(&pdf, &change(&r3, 32)).is_ok());
    assert_eq!(
        open(&pdf, &change(&r3, 31)).err().unwrap(),
        "wrong password"
    );
    let r6 = long(128);
    let pdf = encrypted(&Encryption::new(6, r6.as_bytes(), b"owner"));
    assert!(open(&pdf, &change(&r6, 127)).is_ok());
    assert_eq!(
        open(&pdf, &change(&r6, 126)).err().unwrap(),
        "wrong password"
    );
}

/// A password of R 2 to 4 is PDFDocEncoding when it can be.
#[test]
fn adr0063_i4_passwords_of_r4_are_pdfdocencoding() {
    // "é€" is E9 A0 in PDFDocEncoding.
    let pdf = encrypted(&Encryption::new(4, b"\xe9\xa0", b"owner"));
    assert_eq!(images(&open(&pdf, "é€").unwrap()), plain_images());
    // A character outside PDFDocEncoding keeps the UTF-8 bytes.
    let pdf = encrypted(&Encryption::new(4, "é日".as_bytes(), b"owner"));
    assert_eq!(images(&open(&pdf, "é日").unwrap()), plain_images());
}

/// The objects of an object stream are read after the stream is
/// decrypted, and the xref stream is read in the clear.
#[test]
fn adr0063_i4_object_streams_and_xref_streams() {
    [4, 6].iter().for_each(|&revision| {
        let mut e = Encryption::new(revision, b"user", b"owner");
        e.object_stream = true;
        let doc = open(&encrypted(&e), "user").unwrap();
        assert_eq!(images(&doc), plain_images(), "R {revision}");
        assert_eq!(
            doc.load(6).unwrap().as_dict().unwrap()[b"Title".as_slice()],
            shem::pdf::Object::String(b"a secret title".to_vec())
        );
    });
}

/// Broken AES padding, other handlers and unknown revisions are errors
/// with fixed messages.
#[test]
fn adr0063_i6_unreadable_encryption_is_an_error() {
    let mut e = Encryption::new(4, b"", b"owner");
    e.broken_padding = Some(4);
    let message = error_of(&encrypted(&e), "");
    assert!(
        message.ends_with("malformed AES padding in object 4"),
        "{message}"
    );
    let mut e = Encryption::new(6, b"", b"owner");
    e.filter = "Adobe.PubSec".into();
    assert_eq!(
        error_of(&encrypted(&e), ""),
        "unsupported Encrypt Filter Adobe.PubSec"
    );
    let mut e = Encryption::new(6, b"", b"owner");
    e.written_revision = Some(7);
    assert_eq!(error_of(&encrypted(&e), ""), "unsupported Encrypt R 7");
    let mut e = Encryption::new(3, b"", b"owner");
    e.version = 3;
    assert_eq!(error_of(&encrypted(&e), ""), "unsupported Encrypt V 3");
}

/// With EncryptMetadata false, the metadata stream is read as it is, and
/// the other streams are decrypted.
#[test]
fn adr0063_i8_metadata_in_the_clear() {
    [4, 6].iter().for_each(|&revision| {
        let mut e = Encryption::new(revision, b"", b"owner");
        e.encrypt_metadata = false;
        let pdf = encrypted(&e);
        assert!(String::from_utf8_lossy(&pdf).contains("<x:xmpmeta"));
        let doc = Document::parse(&pdf).unwrap();
        let shem::pdf::Object::Stream(metadata) = doc.load(7).unwrap() else {
            panic!("not a stream")
        };
        assert_eq!(metadata.data, b"<x:xmpmeta xmlns:x='adobe:ns:meta/'/>");
        assert_eq!(images(&doc), plain_images(), "R {revision}");
    });
}

/// A PDF of only the plain objects, for the writer of the tests.
#[test]
fn the_writer_of_the_tests_writes_a_readable_pdf() {
    let pdf = write(
        &[
            Obj::plain("<< /Type /Catalog /Pages 2 0 R >>"),
            Obj::plain("<< /Type /Pages /Kids [] /Count 0 >>"),
        ],
        None,
    );
    assert!(Document::parse(&pdf).unwrap().pages().unwrap().is_empty());
}

#[test]
fn adr0063_an_encrypted_pdf_with_a_broken_table_is_rebuilt_and_decrypted() {
    [2, 4, 6].iter().for_each(|&revision| {
        let mut pdf = encrypted(&Encryption::new(revision, b"user", b"owner"));
        let at = pdf.windows(9).rposition(|w| w == b"startxref").unwrap();
        pdf.truncate(at);
        pdf.extend_from_slice(b"%%EOF\n");
        let doc = open(&pdf, "user").unwrap();
        assert_eq!(doc.warnings().len(), 1, "R {revision}");
        assert_eq!(images(&doc), plain_images(), "R {revision}");
    });
}

// --- Object streams in rebuilt tables (docs/adr/0079)

/// The PDF with everything from the last `startxref` replaced by `%%EOF`.
fn without_startxref(mut pdf: Vec<u8>) -> Vec<u8> {
    let at = pdf.windows(9).rposition(|w| w == b"startxref").unwrap();
    pdf.truncate(at);
    pdf.extend_from_slice(b"%%EOF\n");
    pdf
}

fn with_object_streams(revision: i64) -> Encryption {
    let mut e = Encryption::new(revision, b"user", b"owner");
    e.object_stream = true;
    e
}

/// A broken table of an encrypted PDF gives the images of the intact
/// table, with or without object streams.
#[test]
fn adr0079_i1_rebuilt_encrypted_pdfs_render_as_the_intact_ones() {
    [2, 3, 4, 5, 6].iter().for_each(|&revision| {
        [true, false].iter().for_each(|&object_stream| {
            let mut e = Encryption::new(revision, b"user", b"owner");
            e.object_stream = object_stream;
            let intact = encrypted(&e);
            let expected = images(&open(&intact, "user").unwrap());
            let doc = open(&without_startxref(intact), "user")
                .unwrap_or_else(|error| panic!("R {revision} {object_stream}: {error}"));
            assert_eq!(
                doc.warnings(),
                ["rebuilt the cross-reference table"],
                "R {revision} {object_stream}"
            );
            assert_eq!(images(&doc), expected, "R {revision} {object_stream}");
            assert_eq!(expected, plain_images(), "R {revision} {object_stream}");
        });
    });
}

/// A wrong password, or none where one is needed, is an error before the
/// object streams of a rebuilt table are read.
#[test]
fn adr0079_i3_wrong_passwords_in_rebuilt_tables() {
    [2, 3, 4, 5, 6].iter().for_each(|&revision| {
        let pdf = without_startxref(encrypted(&with_object_streams(revision)));
        assert_eq!(error_of(&pdf, "nobody"), "wrong password", "R {revision}");
        assert_eq!(error_of(&pdf, ""), "a password is required", "R {revision}");
    });
}

/// The outputs of intact encrypted PDFs and of unencrypted PDFs do not
/// change (with the tests and goldens of docs/adr/0062 and docs/adr/0063).
#[test]
fn adr0079_i4_intact_and_unencrypted_pdfs_are_unchanged() {
    [2, 3, 4, 5, 6].iter().for_each(|&revision| {
        let doc = open(&encrypted(&with_object_streams(revision)), "user").unwrap();
        assert!(doc.warnings().is_empty(), "R {revision}");
        assert_eq!(images(&doc), plain_images(), "R {revision}");
    });
    let doc = Document::parse(&without_startxref(write(&sample_objects(), None))).unwrap();
    assert_eq!(images(&doc), plain_images());
}

/// An object stream that does not decrypt is skipped, and the objects of
/// the other object stream are in the rebuilt table.
#[test]
fn adr0079_i5_an_undecryptable_object_stream_is_skipped() {
    [4, 6].iter().for_each(|&revision| {
        let mut e = with_object_streams(revision);
        e.split_object_stream = true;
        // Objects 1 and 2 are in object stream 9, objects 3 and 6 in 10.
        e.broken_padding = Some(10);
        let doc = open(&without_startxref(encrypted(&e)), "user")
            .unwrap_or_else(|error| panic!("R {revision}: {error}"));
        assert_eq!(
            doc.load(2).unwrap().as_dict().unwrap()[b"Type".as_slice()],
            shem::pdf::Object::Name(b"Pages".to_vec()),
            "R {revision}"
        );
        assert_eq!(
            doc.load(6).unwrap(),
            shem::pdf::Object::Null,
            "R {revision}"
        );
    });
}

/// An `Encrypt` that points into an object stream is not a dictionary
/// when the table is rebuilt.
#[test]
fn adr0079_i6_an_encrypt_in_an_object_stream_is_an_error() {
    [2, 4, 6].iter().for_each(|&revision| {
        let mut e = with_object_streams(revision);
        e.encrypt_in_object_stream = true;
        let pdf = without_startxref(encrypted(&e));
        assert_eq!(
            error_of(&pdf, "user"),
            "Encrypt is not a dictionary",
            "R {revision}"
        );
    });
}
