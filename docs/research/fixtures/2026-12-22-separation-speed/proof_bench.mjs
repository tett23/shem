// node proof_bench.mjs <shem.wasm> <pdf> <dpi> <page from 0> <read|open|prepare> [icc]
import { readFileSync } from "node:fs";
const [wasmPath, pdfPath, dpi, page, last, icc] = process.argv.slice(2);
const stage = (name, f) => {
  const wall = performance.now(), cpu = process.cpuUsage();
  const value = f();
  const used = process.cpuUsage(cpu);
  console.error(`${name}: cpu_ms=${Math.round((used.user + used.system) / 1000)} wall_ms=${Math.round(performance.now() - wall)} wasm_mb=${ex ? Math.round(ex.memory.buffer.byteLength / 1e6) : 0}`);
  return value;
};
let ex;
stage("instantiate", () => { ex = new WebAssembly.Instance(new WebAssembly.Module(readFileSync(wasmPath)), {}).exports; });
const put = (path) => {
  const bytes = readFileSync(path);
  const ptr = ex.shem_alloc(bytes.length);
  new Uint8Array(ex.memory.buffer, ptr, bytes.length).set(bytes);
  return [ptr, bytes.length];
};
const fail = () => { throw new Error(new TextDecoder().decode(new Uint8Array(ex.memory.buffer, ex.shem_error_ptr(), ex.shem_error_len()))); };
const [ptr, len] = stage("read", () => put(pdfPath));
if (last !== "read") {
  const doc = stage("open", () => ex.shem_open(ptr, len, Number(dpi))) || fail();
  ex.shem_free(ptr);
  if (last !== "open") {
    const [iccPtr, iccLen] = icc ? put(icc) : [0, 0];
    stage("prepare", () => ex.shem_proof_prepare(doc, Number(page), iccPtr, iccLen)) || fail();
    const manifest = JSON.parse(new TextDecoder().decode(new Uint8Array(ex.memory.buffer, ex.shem_proof_manifest_ptr(doc), ex.shem_proof_manifest_len(doc))));
    let hash = 0xcbf29ce484222325n;
    if (process.env.HASH) for (let i = 0; i < manifest.plates.length; i++) {
      for (const b of new Uint8Array(ex.memory.buffer, ex.shem_proof_plane_ptr(doc, i), manifest.width * manifest.height * 2)) hash = ((hash ^ BigInt(b)) * 0x100000001b3n) & 0xffffffffffffffffn;
    }
    console.log(JSON.stringify(manifest), `planes_fnv1a=${hash.toString(16).padStart(16, "0")}`);
  }
}
