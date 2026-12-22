// node page_hashes.mjs <shem.wasm> <pdf> <dpi> <first page> <last page>
// The FNV-1a (64 bits) of the plates of each page, with the CPU time of its separation.
import { readFileSync } from "node:fs";
const [wasmPath, pdfPath, ...numbers] = process.argv.slice(2);
const [dpi, first, last] = numbers.map(Number);
const ex = new WebAssembly.Instance(new WebAssembly.Module(readFileSync(wasmPath)), {}).exports;
const text = (ptr, len) => new TextDecoder().decode(new Uint8Array(ex.memory.buffer, ptr, len));
// FNV-1a over the 64-bit state in two halves, since a BigInt per byte is slow.
const fnv1a = (state, bytes) => {
  let [high, low] = state;
  for (const b of bytes) {
    low = (low ^ b) >>> 0;
    const product = low * 0x1b3; // below 2^41
    high = (Math.imul(high, 0x1b3) + Math.floor(product / 2 ** 32) + (low << 8)) >>> 0;
    low = product >>> 0;
  }
  return [high, low];
};
const pdf = readFileSync(pdfPath);
const ptr = ex.shem_alloc(pdf.length);
new Uint8Array(ex.memory.buffer, ptr, pdf.length).set(pdf);
const doc = ex.shem_open(ptr, pdf.length, dpi);
if (!doc) throw new Error(text(ex.shem_error_ptr(), ex.shem_error_len()));
ex.shem_free(ptr);
for (let page = first; page <= Math.min(last, ex.shem_page_count(doc)); page++) {
  const start = process.cpuUsage();
  const ok = ex.shem_proof_prepare(doc, page - 1, 0, 0);
  const { user, system } = process.cpuUsage(start);
  if (!ok) {
    console.log(`${page} error: ${text(ex.shem_error_ptr(), ex.shem_error_len())}`);
    continue;
  }
  const { width, height, plates } = JSON.parse(text(ex.shem_proof_manifest_ptr(doc), ex.shem_proof_manifest_len(doc)));
  let state = [0xcbf29ce4, 0x84222325];
  plates.forEach((_, i) => { state = fnv1a(state, new Uint8Array(ex.memory.buffer, ex.shem_proof_plane_ptr(doc, i), width * height * 2)); });
  console.log(`${page} ${state.map((x) => x.toString(16).padStart(8, "0")).join("")} plates=${plates.length}`);
  console.error(`${page} cpu_ms=${Math.round((user + system) / 1000)} wasm_mb=${Math.round(ex.memory.buffer.byteLength / 1e6)}`);
}
