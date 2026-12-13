use super::*;
use crate::rip::Screen;

fn ratio(n: i64, d: i64) -> Rational {
    Rational::new(n, d).unwrap()
}

fn counts(
    sums: &[u32],
    conditions: Option<PressConditions>,
    customer: CustomerLimit,
) -> CompleteInk {
    let samples: Vec<_> = std::array::from_fn::<_, 4, _>(|k| {
        sums.iter()
            .map(|&s| s.saturating_sub(k as u32 * 65535).min(65535) as u16)
            .collect::<Vec<_>>()
    })
    .into_iter()
    .collect();
    let tile = InkTile {
        page: 1,
        x: 0,
        y: 0,
        width: sums.len() as u32,
        height: 1,
        process: [&samples[0], &samples[1], &samples[2], &samples[3]],
    };
    let Ink::Complete(report) = check_ink(Some(&[tile]), conditions, customer).unwrap() else {
        panic!("valid contone must yield totals");
    };
    report
}

#[test]
fn adr0093_i1_dnp() {
    let values = [13106, 13107, 13108].map(|k| 3 * 65535 + k);
    let report = counts(&values, None, CustomerLimit::DnpMediaArt);
    assert_eq!(report.customer.limit_percent, 320);
    assert_eq!(report.customer.count, 1);
    assert_eq!(
        report.customer.first,
        Some(Location {
            page: 1,
            y: 0,
            x: 2
        })
    );
    assert!(report.advisory.is_none() && report.process.is_none());
}

#[test]
fn adr0093_i2_dnp() {
    let values = [319, 320, 321].map(|percent| (percent * 65535) / 100);
    let dnp = counts(&values, None, CustomerLimit::DnpMediaArt);
    assert_eq!(dnp.customer.count, 1);
    let other = counts(&values, None, CustomerLimit::Percent(330));
    assert_eq!(other.customer.count, 0);
    assert_eq!(other.customer.limit_percent, 330);
}

#[test]
fn adr0093_i1_limits() {
    for (stock, press, advisory, process) in [
        (Stock::Coated, Press::Sheet, 330u16, 350u16),
        (Stock::Coated, Press::HeatsetWeb, 300, 300),
        (Stock::Other, Press::Sheet, 300, 300),
        (Stock::Other, Press::HeatsetWeb, 270, 270),
    ] {
        let condition = Some(PressConditions { stock, press });
        let at_advisory = (u32::from(advisory) * 65535).div_ceil(100);
        let at_ceiling = u32::from(process) * 65535 / 100;
        let near = [at_advisory - 1, at_ceiling, at_ceiling + 1];
        let report = counts(&near, condition, CustomerLimit::Percent(process));
        assert_eq!(
            report.advisory.unwrap().count,
            1 + u64::from(at_ceiling >= at_advisory)
        );
        assert_eq!(report.process.unwrap().count, 1);
        assert_eq!(report.customer.count, 1);
        assert_eq!(report.exit_code(), 1);
        let warning = counts(
            &[196605],
            Some(PressConditions {
                stock: Stock::Other,
                press: Press::Sheet,
            }),
            CustomerLimit::Percent(300),
        );
        assert_eq!(warning.advisory.unwrap().count, 1);
        assert_eq!(warning.process.unwrap().count, 0);
        assert_eq!(warning.customer.count, 0);
        assert_eq!(warning.exit_code(), 0);
    }
}

#[test]
fn adr0093_i2_customer() {
    // The unfiltered plate list retains K and a fully covered white plane.
    let process = InkTile::process_planes(&[
        (b"White_Ink", &[65535]),
        (b"K", &[26214]),
        (b"Y", &[65535]),
        (b"C", &[65535]),
        (b"M", &[65535]),
    ])
    .unwrap();
    let tile = InkTile {
        page: 1,
        x: 0,
        y: 0,
        width: 1,
        height: 1,
        process,
    };
    let condition = Some(PressConditions {
        stock: Stock::Coated,
        press: Press::Sheet,
    });
    let compare = |limit| {
        let Ink::Complete(report) =
            check_ink(Some(&[tile]), condition, CustomerLimit::Percent(limit)).unwrap()
        else {
            panic!("valid contone must yield totals");
        };
        report
    };
    let a = compare(320);
    let b = compare(350);
    assert_eq!(a.max_sum, 222819);
    assert_eq!(a.advisory, b.advisory);
    assert_eq!(a.process, b.process);
    assert_eq!((a.customer.count, b.customer.count), (1, 0));
    assert_eq!(
        a.advisory.unwrap().first,
        Some(Location {
            page: 1,
            y: 0,
            x: 0
        })
    );
}

#[test]
fn adr0093_a1_report() {
    let max = [65535, 65535];
    let tiles = [
        InkTile {
            page: 2,
            x: 0,
            y: 1,
            width: 2,
            height: 1,
            process: [&max, &max, &max, &[65535, 65534]],
        },
        InkTile {
            page: 1,
            x: 8,
            y: 5,
            width: 2,
            height: 1,
            process: [&max, &max, &max, &[32000, 0]],
        },
        InkTile {
            page: 1,
            x: 7,
            y: 5,
            width: 1,
            height: 1,
            process: [&max[..1], &max[..1], &max[..1], &[33000]],
        },
    ];
    let conditions = Some(PressConditions {
        stock: Stock::Other,
        press: Press::Sheet,
    });
    let a = check_ink(Some(&tiles), conditions, CustomerLimit::Percent(300)).unwrap();
    let b = check_ink(
        Some(&[tiles[2], tiles[0], tiles[1]]),
        conditions,
        CustomerLimit::Percent(300),
    )
    .unwrap();
    assert_eq!(a, b);
    let Ink::Complete(report) = a else {
        panic!("missing result");
    };
    assert_eq!(report.max_sum, 262140);
    assert_eq!(report.customer.count, 4);
    assert_eq!(
        report.customer.first,
        Some(Location {
            page: 1,
            y: 5,
            x: 7
        })
    );
    assert_eq!(report.advisory.unwrap().count, 5);
    assert_eq!(
        check_ink(None, conditions, CustomerLimit::Percent(300)).unwrap(),
        Ink::Unverified
    );
}

#[test]
fn adr0093_i3_ruling() {
    let grid = Screen {
        p: 5,
        q: 0,
        m: 1,
        dx: 0,
        dy: 0,
    };
    let exact = [
        ScreenTarget::Periodic {
            cell: grid,
            range: LineRange::lpi(ratio(1016, 5), ratio(1016, 5)).unwrap(),
        },
        ScreenTarget::Periodic {
            cell: grid,
            range: LineRange::per_cm(ratio(80, 1), ratio(80, 1)).unwrap(),
        },
    ];
    for target in exact {
        assert_eq!(target.check(grid, 1016).unwrap(), ScreenCheck::WithinRange);
        assert_eq!(
            target.check(grid, 1015).unwrap(),
            ScreenCheck::RulingOutsideRange
        );
        assert_eq!(
            target.check(Screen { dx: 1, ..grid }, 1016).unwrap(),
            ScreenCheck::DifferentCell
        );
    }
    let target = ScreenTarget::NonPeriodic {
        dot_um: ratio(21, 1),
    };
    assert_eq!(target.check(grid, 1016).unwrap(), ScreenCheck::NonPeriodic);
    assert!(LineRange::lpi(ratio(1, 1), ratio(0, 1)).is_err());
    assert!(LineRange::per_cm(ratio(80, 1), ratio(70, 1)).is_err());
    let outputs = [(b"K".to_vec(), grid)].into();
    let rgb = [(b"K".to_vec(), exact[0])].into();
    assert_eq!(
        check_screens(1016, &outputs, &rgb).unwrap()[b"K".as_slice()],
        ScreenCheck::WithinRange
    );
    let extra = [(b"C".to_vec(), exact[0]), (b"K".to_vec(), exact[1])].into();
    assert!(check_screens(1016, &outputs, &extra).is_err());
}

fn basis() -> Basis {
    Basis {
        reference: [7; 32],
        patch: "magenta".into(),
        paper: "stock-A".into(),
        mode: "M1".into(),
        light: "D50".into(),
        observer: "2 degrees".into(),
        geometry: "45:0".into(),
        polarizer: false,
        backing: "white".into(),
    }
}

fn lab(l: i64, a: i64, b: i64) -> Metric {
    Metric::Lab([ratio(l, 1), ratio(a, 1), ratio(b, 1)])
}

#[test]
fn adr0093_i4_basis() {
    let target = Target {
        basis: basis(),
        aim: lab(50, 60, 0),
        tolerance: ratio(2, 1),
    };
    type Edit = fn(&mut Basis);
    let cases: [(BasisField, Edit); 9] = [
        (BasisField::Reference, |b| b.reference = [8; 32]),
        (BasisField::Patch, |b| b.patch = "yellow".into()),
        (BasisField::Paper, |b| b.paper = "stock-B".into()),
        (BasisField::Mode, |b| b.mode = "M0".into()),
        (BasisField::Light, |b| b.light = "D65".into()),
        (BasisField::Observer, |b| b.observer = "10 degrees".into()),
        (BasisField::Geometry, |b| b.geometry = "d:8".into()),
        (BasisField::Polarizer, |b| b.polarizer = true),
        (BasisField::Backing, |b| b.backing = "black".into()),
    ];
    for (field, modify) in cases {
        let mut observed = basis();
        modify(&mut observed);
        let observed = Observation {
            basis: observed,
            metric: lab(99, 60, 0),
        };
        assert_eq!(
            target.check("stock-A", Some(&observed)).unwrap(),
            MeasurementCheck::Incomparable(vec![field])
        );
    }
}

#[test]
fn adr0093_a2_measurement() {
    let target = Target {
        basis: basis(),
        aim: lab(50, 60, 0),
        tolerance: ratio(5, 1),
    };
    let mut observed = Observation {
        basis: basis(),
        metric: lab(53, 64, 0),
    };
    assert_eq!(
        target.check("stock-A", Some(&observed)).unwrap(),
        MeasurementCheck::WithinTolerance
    );
    observed.metric = Metric::Lab([ratio(53001, 1000), ratio(64, 1), ratio(0, 1)]);
    assert_eq!(
        target.check("stock-A", Some(&observed)).unwrap(),
        MeasurementCheck::OutsideTolerance
    );
    observed.basis.backing = "black".into();
    observed.basis.reference[0] ^= 1;
    assert_eq!(
        target.check("stock-A", Some(&observed)).unwrap(),
        MeasurementCheck::Incomparable(vec![BasisField::Reference, BasisField::Backing])
    );

    let tvi = |points, denominator| Metric::Tvi {
        input_percent: ratio(40, 1),
        increase_points: ratio(points, denominator),
    };
    let target = Target {
        basis: basis(),
        aim: tvi(14, 1),
        tolerance: ratio(3, 2),
    };
    let mut observed = Observation {
        basis: basis(),
        metric: tvi(31, 2),
    };
    assert_eq!(
        target.check("stock-A", Some(&observed)).unwrap(),
        MeasurementCheck::WithinTolerance
    );
    observed.metric = tvi(15501, 1000);
    assert_eq!(
        target.check("stock-A", Some(&observed)).unwrap(),
        MeasurementCheck::OutsideTolerance
    );
    observed.metric = Metric::Tvi {
        input_percent: ratio(50, 1),
        increase_points: ratio(31, 2),
    };
    assert_eq!(
        target.check("stock-A", Some(&observed)).unwrap(),
        MeasurementCheck::Incomparable(vec![BasisField::InputPercent])
    );
    assert_eq!(
        target.check("stock-A", None).unwrap(),
        MeasurementCheck::Missing
    );
    assert!(target.check("stock-B", Some(&observed)).is_err());
}
