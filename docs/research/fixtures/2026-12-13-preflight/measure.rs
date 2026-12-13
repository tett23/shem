#[test]
fn measure_print_conditions() {
    use crate::offset::{CustomerLimit, Ink, InkTile, check_ink};
    use crate::{pdf::Document, render::Session};
    let profile = crate::color::fixture_proof_profile();
    for f in [
        "grid",
        "process",
        "single",
        "mixed",
        "rgb-image",
        "pair",
        "pair-full",
        "sampled",
        "sampled-bare",
        "pages",
        "shuffle",
        "complete",
        "colorants",
    ] {
        let data = std::fs::read(format!("fixtures/{f}.pdf")).unwrap();
        let doc = Document::parse(&data).unwrap();
        let session = Session::new(&doc, 72).unwrap();
        let pages = match f {
            "pages" | "shuffle" | "complete" => 48,
            "colorants" => 10,
            _ => 1,
        };
        for p in 0..pages {
            let (page, _) = session.render_separations(p, Some(&profile)).unwrap();
            assert_eq!((page.width, page.height), (504, 648));
            let n = match f {
                "grid" => 42,
                "process" => 12,
                "single" => 28,
                "mixed" | "rgb-image" => 29,
                _ if pages == 1 => 30,
                _ => 1,
            };
            for j in 0..n {
                let (x, y) = if pages == 1 {
                    (52 + j % 6 * 80, 44 + j / 6 * 80)
                } else {
                    (252, 324)
                };
                let i = y * page.width + x;
                let values = page
                    .planes
                    .iter()
                    .map(|a| format!("{}={}", String::from_utf8_lossy(&a.name), a.samples[i]))
                    .collect::<Vec<_>>()
                    .join(",");
                let tile = InkTile {
                    page: p + 1,
                    x: x as u32,
                    y: y as u32,
                    width: 1,
                    height: 1,
                    process: std::array::from_fn(|k| &page.planes[k].samples[i..=i]),
                };
                let Ink::Complete(result) =
                    check_ink(Some(&[tile]), None, CustomerLimit::Percent(320)).unwrap()
                else {
                    panic!()
                };
                println!(
                    "OBS\t{f}\t{}\t{}\t{values}\t{}\t{}",
                    p + 1,
                    j + 1,
                    result.max_sum,
                    result.customer.count
                );
            }
        }
    }
}

#[test]
fn measure_plate_equality() {
    use crate::{pdf::Document, render::Session};
    let icc = crate::color::fixture_proof_profile();
    let read = |f: &str| std::fs::read(format!("fixtures/{f}.pdf")).unwrap();
    let original = read("pages");
    let doc = Document::parse(&original).unwrap();
    let a = Session::new(&doc, 72).unwrap();
    let mapping = std::fs::read_to_string("fixtures/cases.tsv").unwrap();
    for (f, col) in [("shuffle", 4), ("complete", 3)] {
        let b = read(f);
        let other = Document::parse(&b).unwrap();
        let session = Session::new(&other, 72).unwrap();
        let mut count = 0;
        for (i, line) in mapping.lines().skip(1).enumerate() {
            let j = line.split('\t').nth(col).unwrap().parse::<usize>().unwrap() - 1;
            let left = a.render_separations(i, Some(&icc)).unwrap().0;
            let right = session.render_separations(j, Some(&icc)).unwrap().0;
            assert!(left == right, "{f} {} {}", i + 1, j + 1);
            count += 1;
        }
        assert_eq!(count, 48);
        println!("MATCH\t{f}\t{count}");
    }
    let b = read("pair");
    let doc = Document::parse(&b).unwrap();
    let reference = Session::new(&doc, 72)
        .unwrap()
        .render_separations(0, Some(&icc))
        .unwrap()
        .0;
    for f in ["pair-full", "sampled", "sampled-bare"] {
        let b = read(f);
        let other = Document::parse(&b).unwrap();
        let test = Session::new(&other, 72)
            .unwrap()
            .render_separations(0, Some(&icc))
            .unwrap()
            .0;
        assert!(reference == test, "{f}");
        println!("MATCH\t{f}\t1");
    }
}
