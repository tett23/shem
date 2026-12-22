//! page_hashes <pdf> <dpi> <first page> <last page>
//! The FNV-1a (64 bits) of the plates of each page, with the CPU time of its separation.
unsafe extern "C" {
    fn clock() -> u64; // CPU time of the process, in microseconds on macOS
}
fn main() {
    let a: Vec<String> = std::env::args().collect();
    let [dpi, first, last] = [2, 3, 4].map(|i| a[i].parse::<u32>().unwrap());
    let mut m = shem::wasm::Module::new();
    let bytes = std::fs::read(&a[1]).unwrap();
    let ptr = m.alloc(bytes.len());
    m.input_mut(ptr).unwrap().copy_from_slice(&bytes);
    let doc = m.open(ptr, bytes.len(), dpi);
    assert!(doc != 0, "{}", m.error());
    m.free(ptr);
    for page in first..=last.min(m.page_count(doc)) {
        let start = unsafe { clock() };
        let ok = m.proof_prepare(doc, page - 1, 0, 0);
        let cpu = (unsafe { clock() } - start) / 1000;
        if ok == 0 {
            println!("{page} error: {}", m.error());
            continue;
        }
        let mut hash = 0xcbf2_9ce4_8422_2325_u64;
        let mut plates = 0;
        while let Some(plane) = m.proof_plane(doc, plates) {
            for b in plane.iter().flat_map(|v| v.to_le_bytes()) {
                hash = (hash ^ u64::from(b)).wrapping_mul(0x100_0000_01b3);
            }
            plates += 1;
        }
        println!("{page} {hash:016x} plates={plates}");
        eprintln!("{page} cpu_ms={cpu}");
    }
}
