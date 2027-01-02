// node sweep.ts <wasm> <pdf> <from> <step> <budget s>: one line per page with cpu, longest gap and a hash of the planes
import { readFileSync } from "node:fs";
import { createHash } from "node:crypto";
const [wasm, pdf, from, step, budget] = process.argv.slice(2);
const cpu = () => {
  const u = process.cpuUsage();
  return (u.user + u.system) / 1000;
};
let last = 0, max = 0, n = 0;
const stop = () => {
  n++;
  const t = cpu();
  max = Math.max(max, t - last);
  last = t;
  return 0;
};
const plain = wasm.includes("quick"); // no clock in the host's function: for the speed
const ex =
  (await WebAssembly.instantiate(readFileSync(wasm.replace("quick:", "")), {
    shem: { stop: plain ? () => 0 : stop },
  })).instance.exports as any;
const b = readFileSync(pdf);
const p = ex.shem_alloc(b.length);
new Uint8Array(ex.memory.buffer, p, b.length).set(b);
const doc = ex.shem_open(p, b.length, 200);
const text = (a: number, l: number) =>
  Buffer.from(new Uint8Array(ex.memory.buffer, a, l)).toString();
const pages = ex.shem_page_count(doc),
  end = performance.now() + Number(budget) * 1000;
for (
  let i = Number(from);
  i < pages && performance.now() < end;
  i += Number(step)
) {
  n = 0;
  max = 0;
  const s = last = cpu();
  const ok = ex.shem_proof_prepare(doc, i, 0, 0);
  const t = cpu();
  max = Math.max(max, t - last);
  let h = "";
  if (ok) {
    const m = text(
      ex.shem_proof_manifest_ptr(doc),
      ex.shem_proof_manifest_len(doc),
    );
    const H = createHash("sha256").update(m);
    const j = JSON.parse(m), c = j.plates.length, size = j.width * j.height * 2;
    for (let k = 0; k < c; k++) {
      H.update(
        new Uint8Array(ex.memory.buffer, ex.shem_proof_plane_ptr(doc, k), size),
      );
    }
    h = H.digest("hex").slice(0, 16);
  } else h = text(ex.shem_error_ptr(), ex.shem_error_len());
  console.log(i + 1, h, Math.round(t - s), Math.round(max), n);
}
