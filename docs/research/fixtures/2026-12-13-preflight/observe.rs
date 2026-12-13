#[test]
fn measure_rgb_input() {
    use crate::rip_input::observe;
    let dpi = std::num::NonZeroU32::new(72).unwrap();
    let mut files: Vec<_> = std::fs::read_dir("fixtures")
        .unwrap()
        .map(|e| e.unwrap().path())
        .filter(|p| p.extension().is_some_and(|s| s == "pdf"))
        .collect();
    files.sort();
    assert_eq!(files.len(), 13);
    for file in files {
        let bytes = std::fs::read(&file).unwrap();
        println!("RGB\t{}\t{:?}", file.display(), observe(&bytes, dpi));
    }
}
