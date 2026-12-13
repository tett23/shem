use shem::pdf::PageBox;
use shem::rip::{Compression, GrayDepth, Job, Output, Screen};

const JOB: &[u8] = br#"{
 "dpi": 600, "box": "trim",
 "plates": {
  "C": {"kind":"screen","cell":{"p":2,"q":-1,"m":2,"dx":-5,"dy":4}},
  "Spot": {"kind":"gray","bits":16}
 },
 "delivery": {
  "C":{"embeddedScreenRequired":false,"compression":"none","acceptedBits":[1]},
  "Spot":{"embeddedScreenRequired":true,"compression":"group4","acceptedBits":[8,16]}
 }
}"#;

#[test]
fn adr0087_i3_delivery_reads_job_settings_for_both_clis() {
    let job = Job::parse(JOB).unwrap();
    assert_eq!(job.page_box, PageBox::Trim);
    assert_eq!(job.tiff.dpi, 600);
    assert_eq!(
        job.tiff.plates[b"C".as_slice()],
        Output::Screen(Screen {
            p: 2,
            q: -1,
            m: 2,
            dx: -5,
            dy: 4
        })
    );
    assert_eq!(
        job.tiff.plates[b"Spot".as_slice()],
        Output::Gray(GrayDepth::Sixteen)
    );
    assert!(job.tiff.delivery[b"Spot".as_slice()].embedded_screen_required);
    assert_eq!(
        job.tiff.delivery[b"Spot".as_slice()].compression,
        Compression::Group4
    );
    assert_eq!(job.tiff.delivery[b"Spot".as_slice()].accepted_bits, [8, 16]);
}

#[test]
fn adr0087_i3_delivery_rejects_invalid_shape_and_plate_keys() {
    let job = std::str::from_utf8(JOB).unwrap();
    for bad in [
        job.replace("\"dpi\": 600", "\"dpi\": 0"),
        job.replace("\"box\": \"trim\"", "\"box\": \"unknown\""),
        job.replace("\"bits\":16", "\"bits\":4"),
        job.replace("\"p\":2", "\"p\":0"),
        job.replace("\"acceptedBits\":[8,16]", "\"acceptedBits\":[8,8]"),
        job.replace("\"compression\":\"none\"", "\"compression\":\"other\""),
        job.replacen("\"Spot\"", "\"spot\"", 1),
        job.replace("\"dpi\": 600", "\"dpi\": 600, \"dpi\": 72"),
    ] {
        assert!(Job::parse(bad.as_bytes()).is_err(), "{bad}");
    }
}
