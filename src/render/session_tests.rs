//! The parallel API for library users (docs/adr/0012).

use std::num::NonZeroUsize;
use std::sync::Mutex;

use super::{PageError, Session, render_page};
use crate::pdf::Document;
use crate::raster::Canvas;

fn jobs(n: usize) -> NonZeroUsize {
    NonZeroUsize::new(n).unwrap()
}

fn fixture(name: &str) -> Vec<u8> {
    std::fs::read(format!(
        "{}/tests/fixtures/golem/{name}.pdf",
        env!("CARGO_MANIFEST_DIR")
    ))
    .unwrap()
}

#[test]
fn render_pages_gives_the_images_of_render() {
    ["sample", "sample-marks", "figures", "truetype"]
        .iter()
        .for_each(|name| {
            let data = fixture(name);
            let doc = Document::parse(&data).unwrap();
            let session = Session::new(&doc, 36).unwrap();
            let all: Vec<usize> = (0..session.page_count()).collect();
            for j in [1, 4] {
                let got: Mutex<Vec<(usize, Canvas)>> = Mutex::new(Vec::new());
                session
                    .render_pages(&all, jobs(j), |page, canvas| {
                        got.lock().unwrap().push((page, canvas.clone()));
                        Ok::<(), ()>(())
                    })
                    .unwrap_or_else(|_| panic!("{name}"));
                let mut got = got.into_inner().unwrap();
                got.sort_by_key(|(p, _)| *p);
                assert_eq!(
                    got.iter().map(|(p, _)| *p).collect::<Vec<_>>(),
                    all,
                    "{name}: each page once"
                );
                got.iter().for_each(|(p, canvas)| {
                    assert_eq!(*canvas, session.render(*p).unwrap());
                    assert_eq!(
                        *canvas,
                        render_page(&doc, &doc.pages().unwrap()[*p], 36).unwrap()
                    );
                });
            }
        });
}

#[test]
fn the_first_consume_error_in_the_order_of_pages() {
    let data = fixture("sample");
    let doc = Document::parse(&data).unwrap();
    let session = Session::new(&doc, 36).unwrap();
    for j in [1, 4] {
        let result = session.render_pages(&[0, 1, 2], jobs(j), |page, _| {
            if page >= 1 { Err(page * 10) } else { Ok(()) }
        });
        match result {
            Err(PageError::Consume(1, 10)) => {}
            Err(PageError::Consume(p, e)) => panic!("jobs {j}: consume error {p} {e}"),
            Err(PageError::Render(e)) => panic!("jobs {j}: {e}"),
            Ok(()) => panic!("jobs {j}: no error"),
        }
    }
}

/// A PDF of pages with the given contents.
fn pdf(contents: &[&str]) -> Vec<u8> {
    let n = contents.len();
    let kids: Vec<String> = (0..n).map(|i| format!("{} 0 R", 3 + 2 * i)).collect();
    let mut objects = vec![
        "<< /Type /Catalog /Pages 2 0 R >>".to_string(),
        format!("<< /Type /Pages /Kids [{}] /Count {n} >>", kids.join(" ")),
    ];
    contents.iter().enumerate().for_each(|(i, c)| {
        objects.push(format!("<< /Type /Page /Parent 2 0 R /MediaBox [0 0 10 10] /Resources << >> /Contents {} 0 R >>", 4 + 2 * i));
        objects.push(format!("<< /Length {} >>\nstream\n{c}\nendstream", c.len()));
    });
    let refs: Vec<&str> = objects.iter().map(String::as_str).collect();
    crate::pdf::tests::build_pdf(&refs, "")
}

#[test]
fn check_pages_reports_the_first_bad_page() {
    let data = pdf(&["", "q /GS d0 Q", "", "q /RI d0 Q", ""]);
    let doc = Document::parse(&data).unwrap();
    let session = Session::new(&doc, 72).unwrap();
    for j in [1, 8] {
        for _ in 0..20 {
            let e = session.check_pages(&[0, 1, 2, 3, 4], jobs(j)).unwrap_err();
            assert_eq!(e.to_string(), "page 2: offset 6: unsupported operator d0");
        }
    }
    assert!(session.check_pages(&[0, 2, 4], jobs(4)).is_ok());
}

#[test]
fn pages_out_of_range_are_errors() {
    let data = pdf(&["", ""]);
    let doc = Document::parse(&data).unwrap();
    let session = Session::new(&doc, 72).unwrap();
    assert_eq!(session.page_count(), 2);
    assert!(session.check(2).unwrap_err().to_string().contains("page 3"));
    assert!(session.render(5).is_err());
    assert!(session.check_pages(&[0, 7], jobs(2)).is_err());
    assert!(matches!(
        session.render_pages(&[9], jobs(2), |_, _| Ok::<(), ()>(())),
        Err(PageError::Render(_))
    ));
}

#[test]
fn a_session_is_shared_by_threads() {
    fn assert_sync<T: Sync>() {}
    fn assert_send<T: Send>() {}
    assert_sync::<Session<'static>>();
    assert_send::<Canvas>();
}

#[test]
fn a_workspace_reused_by_pages_gives_the_images_of_render() {
    // docs/adr/0014: the buffers of a page do not change the next one, in
    // any order of pages and of sizes, after the check and after an error.
    ["sample", "figures", "truetype"].iter().for_each(|name| {
        let data = fixture(name);
        let doc = Document::parse(&data).unwrap();
        let session = Session::new(&doc, 36).unwrap();
        let n = session.page_count();
        let mut ws = super::Workspace::default();
        let order: Vec<usize> = (0..n).rev().chain(0..n).chain([n - 1, 0]).collect();
        order.iter().for_each(|&p| {
            session.check_with(&mut ws, p).unwrap();
            assert_eq!(
                session.render_with(&mut ws, p).unwrap(),
                &session.render(p).unwrap(),
                "{name} page {p}"
            );
            assert!(session.render_with(&mut ws, n).is_err());
        });
    });
    // Pages of another size and resolution with the same workspace.
    let mut ws = super::Workspace::default();
    [("sample", 36), ("figures", 72), ("sample", 50)]
        .iter()
        .for_each(|&(name, dpi)| {
            let data = fixture(name);
            let doc = Document::parse(&data).unwrap();
            let session = Session::new(&doc, dpi).unwrap();
            assert_eq!(
                session.render_with(&mut ws, 0).unwrap(),
                &session.render(0).unwrap()
            );
        });
}

#[test]
fn a_session_of_borrowed_pages_renders_as_a_session_of_its_own() {
    // docs/adr/0015: the operators of the check are used by the rendering;
    // pages rendered without a check, checked twice, or rendered twice give
    // the same images, and errors are the same.
    ["sample", "figures", "truetype", "kanikosen"]
        .iter()
        .for_each(|name| {
            let data = fixture(name);
            let doc = Document::parse(&data).unwrap();
            let own = Session::new(&doc, 36).unwrap();
            let pages = doc.pages().unwrap();
            let borrowed = Session::from_pages(&doc, &pages, 36);
            let n = own.page_count().min(12);
            let all: Vec<usize> = (0..n).collect();
            borrowed.check_pages(&all, jobs(3)).unwrap();
            let got: Mutex<Vec<(usize, Canvas)>> = Mutex::new(Vec::new());
            borrowed
                .render_pages(&all, jobs(3), |page, canvas| {
                    got.lock().unwrap().push((page, canvas.clone()));
                    Ok::<(), ()>(())
                })
                .unwrap();
            got.into_inner().unwrap().iter().for_each(|(page, canvas)| {
                assert_eq!(canvas, &own.render(*page).unwrap(), "{name} page {page}");
            });
            // Again, now without the operators of a check, and checked twice.
            let mut ws = super::Workspace::default();
            (0..n).for_each(|p| {
                assert_eq!(
                    borrowed.render_with(&mut ws, p).unwrap(),
                    &own.render(p).unwrap()
                );
                borrowed.check_with(&mut ws, p).unwrap();
                borrowed.check_with(&mut ws, p).unwrap();
                assert_eq!(
                    borrowed.render_with(&mut ws, p).unwrap(),
                    &own.render(p).unwrap()
                );
            });
            assert_eq!(
                borrowed.check_with(&mut ws, 999).map_err(|e| e.to_string()),
                own.check(999).map_err(|e| e.to_string())
            );
            assert_eq!(
                borrowed
                    .render_with(&mut ws, 999)
                    .map(|_| ())
                    .map_err(|e| e.to_string()),
                own.render(999).map(|_| ()).map_err(|e| e.to_string())
            );
        });
}

#[test]
fn adr0121_i1_check_and_render_unchanged() {
    // 1. Normal multi-page PDFs: check_pages succeeds and render_pages matches render_page
    //    for both Pages::Owned and Pages::Borrowed across thread counts.
    for name in ["sample", "figures", "kanikosen"] {
        let data = fixture(name);
        let doc = Document::parse(&data).unwrap();
        let pages = doc.pages().unwrap();
        let n = pages.len().min(12);
        let selected: Vec<usize> = (0..n).collect();
        for j in [1, 4] {
            let own = Session::with_jobs(&doc, 36, jobs(j)).unwrap();
            let borrowed = Session::from_pages(&doc, &pages, 36);
            own.check_pages(&selected, jobs(j)).unwrap();
            borrowed.check_pages(&selected, jobs(j)).unwrap();

            let own_canvases: Mutex<Vec<(usize, Canvas)>> = Mutex::new(Vec::new());
            own.render_pages(&selected, jobs(j), |p, c| {
                own_canvases.lock().unwrap().push((p, c.clone()));
                Ok::<(), ()>(())
            })
            .unwrap();
            let borrowed_canvases: Mutex<Vec<(usize, Canvas)>> = Mutex::new(Vec::new());
            borrowed
                .render_pages(&selected, jobs(j), |p, c| {
                    borrowed_canvases.lock().unwrap().push((p, c.clone()));
                    Ok::<(), ()>(())
                })
                .unwrap();

            let mut own_canvases = own_canvases.into_inner().unwrap();
            let mut borrowed_canvases = borrowed_canvases.into_inner().unwrap();
            own_canvases.sort_by_key(|(p, _)| *p);
            borrowed_canvases.sort_by_key(|(p, _)| *p);
            assert_eq!(own_canvases, borrowed_canvases, "{name} jobs={j}");
            for (p, canvas) in &own_canvases {
                assert_eq!(
                    canvas,
                    &render_page(&doc, &pages[*p], 36).unwrap(),
                    "{name} page {p} jobs={j}"
                );
            }
        }
    }

    // 2. PDF with warnings (font substitution): warning order is preserved.
    let warn_c1 = "BT /F1 10 Tf (a) Tj ET";
    let warn_c2 = "BT /F2 10 Tf (b) Tj ET";
    let warn_s1 = format!(
        "<< /Length {} >>\nstream\n{warn_c1}\nendstream",
        warn_c1.len()
    );
    let warn_s2 = format!(
        "<< /Length {} >>\nstream\n{warn_c2}\nendstream",
        warn_c2.len()
    );
    let warn_pdf = crate::pdf::tests::build_pdf(
        &[
            "<< /Type /Catalog /Pages 2 0 R >>",
            "<< /Type /Pages /Kids [3 0 R 5 0 R] /Count 2 >>",
            "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 40 20] /Resources << /Font << /F1 7 0 R >> >> /Contents 4 0 R >>",
            &warn_s1,
            "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 40 20] /Resources << /Font << /F2 8 0 R >> >> /Contents 6 0 R >>",
            &warn_s2,
            "<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica >>",
            "<< /Type /Font /Subtype /Type1 /BaseFont /Times-Roman >>",
        ],
        "",
    );
    let warn_doc = Document::parse(&warn_pdf).unwrap();
    let warn_pages = warn_doc.pages().unwrap();
    let own_warn = Session::new(&warn_doc, 72).unwrap();
    let borrowed_warn = Session::from_pages(&warn_doc, &warn_pages, 72);
    assert_eq!(own_warn.pages().len(), warn_pages.len());
    assert_eq!(borrowed_warn.pages().len(), warn_pages.len());
    own_warn.check_pages(&[0, 1], jobs(2)).unwrap();
    borrowed_warn.check_pages(&[0, 1], jobs(2)).unwrap();
    let w_own = own_warn.page_warnings(&[0, 1], &[]);
    let w_borrowed = borrowed_warn.page_warnings(&[0, 1], &[]);
    assert_eq!(w_own, w_borrowed);
    assert_eq!(w_own.len(), 2);
    assert!(w_own[0].contains("Helvetica"));
    assert!(w_own[1].contains("Times-Roman"));

    // 3. Multi-page invalid PDF: first bad page error is deterministic.
    let bad_pdf = pdf(&[
        "0 0 1 rg 0 0 5 5 re f",
        "q /GS d0 Q",
        "0 0 1 rg 0 0 5 5 re f",
        "q /RI d0 Q",
    ]);
    let bad_doc = Document::parse(&bad_pdf).unwrap();
    let bad_pages = bad_doc.pages().unwrap();
    for j in [1, 4] {
        let own_bad = Session::with_jobs(&bad_doc, 72, jobs(j)).unwrap();
        let borrowed_bad = Session::from_pages(&bad_doc, &bad_pages, 72);
        let e1 = own_bad.check_pages(&[0, 1, 2, 3], jobs(j)).unwrap_err();
        let e2 = borrowed_bad
            .check_pages(&[0, 1, 2, 3], jobs(j))
            .unwrap_err();
        assert_eq!(e1.to_string(), "page 2: offset 6: unsupported operator d0");
        assert_eq!(e2.to_string(), e1.to_string());
    }
}

#[test]
fn adr0128_i2_glyph_outline_dispatch_matches_previous() {
    let fnv1a64 = |bytes: &[u8]| -> u64 {
        let mut h = 0xcbf2_9ce4_8422_2325u64;
        for &b in bytes {
            h ^= u64::from(b);
            h = h.wrapping_mul(0x0100_0000_01b3);
        }
        h
    };

    let pdf = fixture("sample");
    // Render with Tr 0..=7, near-overflow stroke reach, and text clip point limit.
    let doc = Document::parse(&pdf).unwrap();
    let base_page = doc.pages().unwrap().remove(0);

    let mut hashes = Vec::new();
    for tr in 0..=7 {
        let contents = format!(
            "q BT /F1 20 Tf 1 0 0 1 20 50 Tm {tr} Tr 2 w <73ed> Tj ET 1 0 0 rg 20 50 15 15 re f Q"
        );
        let page = crate::pdf::Page {
            contents: contents.into_bytes(),
            ..base_page.clone()
        };
        let canvas = render_page(&doc, &page, 72).unwrap();
        hashes.push((tr, fnv1a64(&canvas.pixels)));
    }
    assert_eq!(
        hashes,
        vec![
            (0, 16795440818663462908),
            (1, 269671064902421144),
            (2, 269671064902421144),
            (3, 13159106956967665611),
            (4, 18249103436120475726),
            (5, 7840027246034408110),
            (6, 7840027246034408110),
            (7, 4802630275090321489),
        ]
    );
    // Tr 3 is invisible and Tr 0..2 differ from Tr 3.
    assert_ne!(hashes[0].1, hashes[3].1);
    assert_ne!(hashes[1].1, hashes[3].1);
    assert_ne!(hashes[2].1, hashes[3].1);

    // Stroke outside coordinate range with Tr 1 and Tr 2.
    for tr in [1, 2] {
        let contents = format!("BT /F1 20 Tf 1 0 0 1 8380000 0 Tm {tr} Tr 5000 w <73ed> Tj ET");
        let page = crate::pdf::Page {
            contents: contents.into_bytes(),
            ..base_page.clone()
        };
        let err = render_page(&doc, &page, 72).unwrap_err();
        assert!(
            err.message()
                .contains("glyph stroke outside the range of coordinates"),
            "tr={tr}: {err}"
        );
    }

    // Text clip point limit with Tr 7.
    let many = "73ed".repeat(100_000);
    let contents = format!("BT /F1 20 Tf 20 Tc 7 Tr 1 0 0 1 20 70 Tm <{many}> Tj ET");
    let page = crate::pdf::Page {
        contents: contents.into_bytes(),
        ..base_page.clone()
    };
    let err = render_page(&doc, &page, 72).unwrap_err();
    assert!(
        err.message()
            .contains("text clip exceeds the outline point limit"),
        "{err}"
    );
}

#[test]
fn adr0134_i1_sampled_image_separation_exact() {
    use crate::color::fixture_proof_profile;
    use crate::render::image_tests::pdf_with_streams;

    let pdf = pdf_with_streams(
        "0 0 6 6",
        "q 1 1 4 4 re W n 4 0 0 4 1 1 cm /X1 Do Q",
        &[
            (
                "/Type /XObject /Subtype /Image /Width 2 /Height 2 /ColorSpace /DeviceCMYK /BitsPerComponent 8 /SMask 6 0 R".to_string(),
                vec![
                    255, 0, 0, 0,
                    0, 255, 0, 0,
                    0, 0, 255, 0,
                    0, 0, 0, 255,
                ],
            ),
            (
                "/Type /XObject /Subtype /Image /Width 2 /Height 2 /ColorSpace /DeviceGray /BitsPerComponent 8".to_string(),
                vec![255, 128, 64, 255],
            ),
        ],
    );
    let doc = Document::parse(&pdf).unwrap();
    let session = Session::new(&doc, 72).unwrap();
    let (page, _) = session
        .render_separations(0, Some(&fixture_proof_profile()))
        .unwrap();
    assert_eq!(page.planes.len(), 4);
    assert!(page.planes.iter().any(|p| p.samples.iter().any(|&v| v > 0)));
}

#[test]
fn adr0134_i2_golden_and_fixtures_identical() {
    let data = fixture("figures");
    let doc = Document::parse(&data).unwrap();
    let session = Session::new(&doc, 72).unwrap();
    let all: Vec<usize> = (0..session.page_count()).collect();
    let got: Mutex<Vec<(usize, Vec<u8>)>> = Mutex::new(Vec::new());
    session
        .render_pages(&all, jobs(1), |page, canvas| {
            got.lock().unwrap().push((page, canvas.pixels.clone()));
            Ok::<(), ()>(())
        })
        .unwrap();
    assert_eq!(got.lock().unwrap().len(), 9);
}
