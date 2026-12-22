//! proof_bench <pdf> <dpi> <page from 0> <read|open|prepare> [icc]
//! The calls of Aleph's separation view, natively, with the CPU time of each.
use std::time::Instant;
unsafe extern "C" {
    fn clock() -> u64; // CPU time of the process, in microseconds on macOS
}
fn stage<T>(name: &str, f: impl FnOnce() -> T) -> T {
    let (wall, cpu) = (Instant::now(), unsafe { clock() });
    let value = f();
    let cpu = unsafe { clock() } - cpu;
    eprintln!("{name}: cpu_ms={} wall_ms={}", cpu / 1000, wall.elapsed().as_millis());
    value
}
fn main() {
    let a: Vec<String> = std::env::args().collect();
    let (dpi, page, last) = (a[2].parse().unwrap(), a[3].parse().unwrap(), a[4].as_str());
    let mut m = shem::wasm::Module::new();
    let (ptr, len) = stage("read", || {
        let bytes = std::fs::read(&a[1]).unwrap();
        let ptr = m.alloc(bytes.len());
        m.input_mut(ptr).unwrap().copy_from_slice(&bytes);
        (ptr, bytes.len())
    });
    if last == "read" {
        return;
    }
    let doc = stage("open", || m.open(ptr, len, dpi));
    assert!(doc != 0, "{}", m.error());
    m.free(ptr);
    if last == "open" {
        return;
    }
    let (icc_ptr, icc_len) = match a.get(5) {
        Some(path) => {
            let bytes = std::fs::read(path).unwrap();
            let ptr = m.alloc(bytes.len());
            m.input_mut(ptr).unwrap().copy_from_slice(&bytes);
            (ptr, bytes.len())
        }
        None => (0, 0),
    };
    let ok = stage("prepare", || m.proof_prepare(doc, page, icc_ptr, icc_len));
    assert!(ok != 0, "{}", m.error());
    let mut hash = 0xcbf2_9ce4_8422_2325_u64;
    for i in 0.. {
        let Some(plane) = m.proof_plane(doc, i) else { break };
        for v in plane {
            for b in v.to_le_bytes() {
                hash = (hash ^ u64::from(b)).wrapping_mul(0x100_0000_01b3);
            }
        }
    }
    println!("{} planes_fnv1a={hash:016x}", m.proof_manifest(doc).unwrap());
}
