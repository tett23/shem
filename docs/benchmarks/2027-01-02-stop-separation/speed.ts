// node speed.ts <wasm> <never|clock> <pdf> <page0,...>: planes of the pages, for /usr/bin/time -l
import { readFileSync } from "node:fs";
const [wasm, host, pdf, list] = process.argv.slice(2);
let next = 0;
const stop = host === "clock"
  ? () => {
    const t = performance.now();
    if (t < next) return 0;
    next = t + 100;
    return 0;
  }
  : () => 0;
const ex =
  (await WebAssembly.instantiate(readFileSync(wasm), { shem: { stop } }))
    .instance.exports as any;
const b = readFileSync(pdf);
const p = ex.shem_alloc(b.length);
new Uint8Array(ex.memory.buffer, p, b.length).set(b);
const doc = ex.shem_open(p, b.length, 200);
for (const i of list.split(",")) {
  if (!ex.shem_proof_prepare(doc, Number(i), 0, 0)) throw new Error(i);
}
