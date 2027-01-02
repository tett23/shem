// The wasm module of shem, loaded as the browser loads it (docs/adr/0018).
//
//   SHEM_WASM=<shem.wasm> SHEM_PPM=<directory> SHEM_OPENTYPE_PPM=<directory> deno test --allow-read --allow-env wasm/test.ts
//
// SHEM_PPM holds the pages of kanikosen that the native shem wrote with
// `shem render --dpi 144 --format ppm`. SHEM_OPENTYPE_PPM holds the
// native renderings of the PDFs of tests/fixtures/opentype, written the same
// way, each in a directory of its name (docs/adr/0058); the test of
// docs/adr/0055 A2 fails without it.

import "./relief_test.ts";
import "./paper_test.ts";
import { proofPdf, proofProfile } from "./proof-fixture.ts";
import "./book_test.ts";
import "./book_preview_test.ts";
import type { PaperProofExports } from "./proof.ts";

const root = new URL("..", import.meta.url).pathname;
const wasmPath = Deno.env.get("SHEM_WASM") ??
  `${root}target/wasm32-unknown-unknown/release/shem.wasm`;
const ppmDir = Deno.env.get("SHEM_PPM") ?? "";
const opentypeDir = Deno.env.get("SHEM_OPENTYPE_PPM") ?? "";
const kanikosen = `${root}tests/fixtures/golem/kanikosen.pdf`;

type Exports = PaperProofExports & {
  memory: WebAssembly.Memory;
  shem_alloc(len: number): number;
  shem_free(ptr: number): void;
  shem_open(ptr: number, len: number, dpi: number): number;
  shem_page_count(doc: number): number;
  shem_render(doc: number, page: number): number;
  shem_image_ptr(doc: number): number;
  shem_image_width(doc: number): number;
  shem_image_height(doc: number): number;
  shem_close(doc: number): void;
  shem_error_ptr(): number;
  shem_error_len(): number;
};

const names = [
  "memory",
  "shem_alloc",
  "shem_book_geometry_len",
  "shem_book_geometry_ptr",
  "shem_book_page_geometry",
  "shem_close",
  "shem_error_len",
  "shem_error_ptr",
  "shem_free",
  "shem_image_height",
  "shem_image_ptr",
  "shem_image_width",
  "shem_open",
  "shem_open_book",
  "shem_open_with_password",
  "shem_page_count",
  "shem_proof_approx_len",
  "shem_proof_approx_prepare",
  "shem_proof_approx_ptr",
  "shem_proof_bytes_len",
  "shem_proof_bytes_ptr",
  "shem_proof_encode",
  "shem_proof_has_media_white",
  "shem_proof_manifest_len",
  "shem_proof_manifest_ptr",
  "shem_proof_plane_ptr",
  "shem_proof_prepare",
  "shem_proof_render",
  "shem_proof_render_paper_xyz",
  "shem_render",
];

const module = await WebAssembly.compile(await Deno.readFile(wasmPath));

const instance = async (): Promise<Exports> =>
  (await WebAssembly.instantiate(module, { shem: { stop: () => 0 } }))
    .exports as unknown as Exports;

const error = (ex: Exports): string =>
  new TextDecoder().decode(
    new Uint8Array(ex.memory.buffer, ex.shem_error_ptr(), ex.shem_error_len()),
  );

const open = (ex: Exports, pdf: Uint8Array, dpi: number): number => {
  const ptr = ex.shem_alloc(pdf.length);
  new Uint8Array(ex.memory.buffer, ptr, pdf.length).set(pdf);
  const doc = ex.shem_open(ptr, pdf.length, dpi);
  ex.shem_free(ptr);
  return doc;
};

const image = (ex: Exports, doc: number) => {
  const width = ex.shem_image_width(doc);
  const height = ex.shem_image_height(doc);
  const rgba = new Uint8Array(
    ex.memory.buffer,
    ex.shem_image_ptr(doc),
    width * height * 4,
  ).slice();
  return { width, height, rgba };
};

const assert = (ok: boolean, message: string) => {
  if (!ok) throw new Error(message);
};

/// The pixels of a binary PPM, after its three header lines.
const ppmPixels = (ppm: Uint8Array): Uint8Array => {
  let lines = 0;
  let i = 0;
  while (lines < 3) {
    if (ppm[i] === 0x0a) lines++;
    i++;
  }
  return ppm.subarray(i);
};

Deno.test("ADR 0152 I4: the module imports shem.stop only, and exports the functions", () => {
  assert(
    JSON.stringify(WebAssembly.Module.imports(module)) ===
      '[{"module":"shem","name":"stop","kind":"function"}]',
    JSON.stringify(WebAssembly.Module.imports(module)),
  );
  const exported = WebAssembly.Module.exports(module).map((e) => e.name).sort();
  assert(
    JSON.stringify(exported) === JSON.stringify(names),
    exported.join(" "),
  );
});

Deno.test("ADR 0046 A1: predefined and embedded CMaps paint the same pixels", async () => {
  const ex = await instance();
  const pdf = await Deno.readFile(
    `${root}tests/fixtures/cmap/predefined.pdf`,
  );
  const doc = open(ex, pdf, 72);
  assert(doc >= 1, error(ex));
  try {
    assert(ex.shem_page_count(doc) === 6, "expected three page pairs");
    // The GBK horizontal, Japan1 vertical, and horizontal child each appear
    // immediately before a page with the same CID mappings embedded directly.
    for (const page of [0, 2, 4]) {
      assert(ex.shem_render(doc, page + 1) === 1, error(ex));
      const expected = image(ex, doc);
      assert(expected.width === 40 && expected.height === 40, "page size");
      assert(
        expected.rgba.some((v, i) => i % 4 === 0 && v === 0),
        "the embedded CMap must paint text",
      );
      assert(ex.shem_render(doc, page) === 1, error(ex));
      const actual = image(ex, doc);
      assert(
        actual.width === expected.width && actual.height === expected.height &&
          actual.rgba.every((v, i) => v === expected.rgba[i]),
        `page ${page + 1} differs from its embedded CMap equivalent`,
      );
    }
  } finally {
    ex.shem_close(doc);
  }
});

Deno.test("ADR 0055 A2: OpenType fonts paint the native pixels", async () => {
  // SHEM_OPENTYPE_PPM holds `shem render --dpi 144 --format ppm` of each
  // fixture in a directory of its name.
  assert(opentypeDir !== "", "SHEM_OPENTYPE_PPM is not set");
  for (const name of ["truetype", "cff"]) {
    const ex = await instance();
    const pdf = await Deno.readFile(
      `${root}tests/fixtures/opentype/${name}.pdf`,
    );
    const doc = open(ex, pdf, 144);
    assert(doc >= 1, `${name}: ${error(ex)}`);
    try {
      assert(ex.shem_page_count(doc) === 1, `${name}: page count`);
      assert(ex.shem_render(doc, 0) === 1, `${name}: ${error(ex)}`);
      const { width, height, rgba } = image(ex, doc);
      assert(width === 80 && height === 80, `${name}: ${width} × ${height}`);
      const rgb = ppmPixels(
        await Deno.readFile(`${opentypeDir}/${name}/page-0001.ppm`),
      );
      assert(rgb.length * 4 === rgba.length * 3, `${name}: length`);
      assert(rgb.some((v) => v === 0), `${name}: the text must be painted`);
      for (let i = 0, j = 0; i < rgba.length; i += 4, j += 3) {
        if (
          rgba[i] !== rgb[j] || rgba[i + 1] !== rgb[j + 1] ||
          rgba[i + 2] !== rgb[j + 2] || rgba[i + 3] !== 255
        ) {
          throw new Error(`${name}: pixel ${i / 4} differs`);
        }
      }
    } finally {
      ex.shem_close(doc);
    }
  }
});

Deno.test("kanikosen at 144 dpi is the native rendering, page by page", async () => {
  const ex = await instance();
  const doc = open(ex, await Deno.readFile(kanikosen), 144);
  assert(doc >= 1, error(ex));
  const count = ex.shem_page_count(doc);
  assert(count === 129, `${count} pages`);
  for (let page = 0; page < count; page++) {
    assert(ex.shem_render(doc, page) === 1, error(ex));
    const { width, height, rgba } = image(ex, doc);
    // B6 of JIS, 128 × 182 mm, at 144 dpi: 725.67 × 1031.81, rounded up.
    assert(width === 726 && height === 1032, `${width} × ${height}`);
    if (ppmDir !== "") {
      const name = `${ppmDir}/page-${String(page + 1).padStart(4, "0")}.ppm`;
      const rgb = ppmPixels(await Deno.readFile(name));
      assert(rgb.length * 4 === rgba.length * 3, `page ${page + 1}: length`);
      for (let i = 0, j = 0; i < rgba.length; i += 4, j += 3) {
        if (
          rgba[i] !== rgb[j] || rgba[i + 1] !== rgb[j + 1] ||
          rgba[i + 2] !== rgb[j + 2] || rgba[i + 3] !== 255
        ) {
          throw new Error(`page ${page + 1}: pixel ${i / 4} differs`);
        }
      }
    }
  }
  ex.shem_close(doc);
});

Deno.test("pages in any order are the same images", async () => {
  const ex = await instance();
  const doc = open(ex, await Deno.readFile(kanikosen), 36);
  const order = [0, 1, 2, 3, 3, 2, 1, 0];
  const images = order.map((page) => {
    assert(ex.shem_render(doc, page) === 1, error(ex));
    return image(ex, doc).rgba;
  });
  order.forEach((page, k) => {
    const other = images[order.lastIndexOf(page)];
    assert(
      images[k].every((v, i) => v === other[i]),
      `page ${page + 1}`,
    );
  });
});

Deno.test("broken PDFs fail with a message, without a trap", async () => {
  const ex = await instance();
  const pdf = await Deno.readFile(kanikosen);
  const inputs = [
    pdf.subarray(0, 1000),
    pdf.subarray(0, pdf.length - 1000),
    new TextEncoder().encode("not a PDF"),
    new Uint8Array(0),
  ];
  for (const input of inputs) {
    const doc = open(ex, input, 72);
    if (doc === 0) {
      assert(error(ex).length > 0, "no message");
      continue;
    }
    for (let page = 0; page < Math.min(ex.shem_page_count(doc), 3); page++) {
      if (ex.shem_render(doc, page) === 0) {
        assert(error(ex).length > 0, "no message");
      }
    }
  }
  assert(ex.shem_render(9999, 0) === 0, "no such document");
  assert(error(ex) === "no such document: 9999", error(ex));
});

Deno.test("an input that cannot be allocated is 0 with a message", async () => {
  // docs/adr/0021: the failure is a message, not a trap.
  const ex = await instance();
  assert(ex.shem_alloc(0xffffffff) === 0, "not 0");
  assert(error(ex) === "cannot allocate 4294967295 bytes", error(ex));
  const ptr = ex.shem_alloc(16);
  assert(ptr !== 0, "a small input");
  ex.shem_free(ptr);
});

Deno.test("ADR 0152 I2, I3: a page stopped by the host is separated again on the same document", async () => {
  let asked = 0;
  let left = Infinity;
  const ex = (await WebAssembly.instantiate(module, {
    shem: { stop: () => (asked++, --left <= 0 ? 1 : 0) },
  })).exports as unknown as Exports;
  const doc = open(ex, proofPdf(), 72);
  const profile = proofProfile();
  const p = ex.shem_alloc(profile.length);
  new Uint8Array(ex.memory.buffer, p, profile.length).set(profile);
  const prepare = () => ex.shem_proof_prepare(doc, 0, p, profile.length);
  assert(asked === 0, "asked while it opens the document");
  left = 1;
  assert(prepare() === 0, "not stopped");
  assert(error(ex) === "stopped by the host", error(ex));
  assert(ex.shem_proof_manifest_ptr(doc) === 0, "a page after a stop");
  left = Infinity;
  assert(prepare() === 1, error(ex));
  left = 1;
  assert(ex.shem_proof_approx_prepare(doc) === 0, "tables after a stop");
  left = Infinity;
  assert(ex.shem_proof_approx_prepare(doc) === 1, error(ex));
  const mask = ex.shem_alloc(4);
  new Uint8Array(ex.memory.buffer, mask, 4).fill(1);
  left = 1;
  assert(ex.shem_proof_render(doc, mask, 4, 0, 0) === 0, "pixels after a stop");
  left = Infinity;
  assert(ex.shem_proof_render(doc, mask, 4, 0, 0) !== 0, error(ex));
});

Deno.test("ADR 0086 I5, I7: Wasm returns fixed RGBA and a generation-matched PNG", async () => {
  const ex = await instance();
  const doc = open(ex, proofPdf(), 72);
  assert(doc !== 0, error(ex));
  const profile = proofProfile();
  const p = ex.shem_alloc(profile.length);
  new Uint8Array(ex.memory.buffer, p, profile.length).set(profile);
  assert(ex.shem_proof_prepare(doc, 0, p, profile.length) === 1, error(ex));
  ex.shem_free(p);
  assert(ex.shem_proof_approx_prepare(doc) === 1, error(ex));
  assert(
    ex.shem_proof_approx_len(doc) === (27 + 17 ** 4 * 3) * 8 + 33 ** 3 * 4 * 2,
    "forward or reverse LUT size differs",
  );
  const reverseAt = ex.shem_proof_approx_ptr(doc) + (27 + 17 ** 4 * 3) * 8;
  const reverse = new DataView(ex.memory.buffer, reverseAt, 33 ** 3 * 4 * 2);
  assert(
    reverse.getUint16(0, true) === 8192,
    "the reverse black vertex differs",
  );
  assert(
    reverse.getUint16(reverse.byteLength - 2, true) === 65535,
    "the reverse upper vertex differs",
  );
  for (let i = 0; i < 4; i++) {
    const ptr = ex.shem_proof_plane_ptr(doc, i);
    assert(ptr !== 0, "missing proof plane");
    assert(
      String(new Uint16Array(ex.memory.buffer, ptr, 2)) === "8192,0",
      "proof plane differs",
    );
  }
  const mask = ex.shem_alloc(4);
  new Uint8Array(ex.memory.buffer, mask, 4).fill(1);
  const first = ex.shem_proof_render(doc, mask, 4, 0, 0);
  assert(first !== 0, error(ex));
  const rgba = new Uint8Array(
    ex.memory.buffer,
    ex.shem_proof_bytes_ptr(doc, first, 0),
    ex.shem_proof_bytes_len(doc, first, 0),
  );
  assert(
    String(rgba) === "0,0,0,255,255,255,255,255",
    "confirmed RGBA differs",
  );
  assert(ex.shem_proof_encode(doc, first) === 1, error(ex));
  const png = new Uint8Array(
    ex.memory.buffer,
    ex.shem_proof_bytes_ptr(doc, first, 1),
    ex.shem_proof_bytes_len(doc, first, 1),
  );
  assert(
    String(png.slice(0, 8)) === "137,80,78,71,13,10,26,10",
    "PNG magic differs",
  );
  const second = ex.shem_proof_render(doc, mask, 4, 2, 1);
  assert(second > first, error(ex));
  assert(
    ex.shem_proof_bytes_len(doc, first, 0) === 0,
    "a prior generation is still available",
  );
  ex.shem_free(mask);
  ex.shem_close(doc);
});

Deno.test("ADR 0110 I1, I2: explicit paper white replaces the profile white and reuses the planes", async () => {
  const ex = await instance();
  const doc = open(ex, proofPdf(), 72);
  assert(doc !== 0, error(ex));
  const prepare = (profile: Uint8Array) => {
    const ptr = ex.shem_alloc(profile.length);
    new Uint8Array(ex.memory.buffer, ptr, profile.length).set(profile);
    assert(ex.shem_proof_prepare(doc, 0, ptr, profile.length) === 1, error(ex));
    ex.shem_free(ptr);
  };
  const snapshot = (generation: number, png: number) => {
    assert(generation !== 0, error(ex));
    if (png) assert(ex.shem_proof_encode(doc, generation) === 1, error(ex));
    return new Uint8Array(
      ex.memory.buffer,
      ex.shem_proof_bytes_ptr(doc, generation, png),
      ex.shem_proof_bytes_len(doc, generation, png),
    ).slice();
  };

  const profile = proofProfile();
  prepare(profile);
  assert(ex.shem_proof_has_media_white(doc) === 1, "fixture media white");
  const mask = ex.shem_alloc(4);
  new Uint8Array(ex.memory.buffer, mask, 4).fill(1);
  const xyz = ex.shem_alloc(24);
  const channels = [0xc000, 0xd000, 0x8000];
  for (const [index, channel] of channels.entries()) {
    new DataView(ex.memory.buffer, xyz, 24).setBigInt64(
      index * 8,
      BigInt(channel) << 16n,
      true,
    );
  }
  const planes = () =>
    Array.from({ length: 4 }, (_, index) => {
      const ptr = ex.shem_proof_plane_ptr(doc, index);
      return [ptr, ...new Uint16Array(ex.memory.buffer, ptr, 2)];
    });
  const before = planes();
  const colors = [0, 1].map((space) => {
    const old = snapshot(ex.shem_proof_render(doc, mask, 4, 1, space), 0);
    const generation = ex.shem_proof_render_paper_xyz(
      doc,
      mask,
      4,
      1,
      space,
      xyz,
    );
    const rgba = snapshot(generation, 0);
    const png = snapshot(generation, 1);
    assert(String(old) !== String(rgba), "different papers look the same");
    assert(
      String(planes()) === String(before),
      "changing paper white changed a plate",
    );
    return { rgba, png };
  });

  const equivalent = new DataView(profile.buffer);
  const wtpt = equivalent.getUint32(160);
  for (const [index, channel] of channels.entries()) {
    equivalent.setInt32(wtpt + 8 + index * 4, channel);
  }
  prepare(profile);
  for (const [space, { rgba, png }] of colors.entries()) {
    const expected = ex.shem_proof_render(doc, mask, 4, 1, space);
    assert(
      String(snapshot(expected, 0)) === String(rgba),
      "paper white was applied twice",
    );
    assert(
      String(snapshot(expected, 1)) === String(png),
      "PNG did not use the chosen paper white",
    );
  }

  equivalent.setInt32(wtpt + 8, 0);
  prepare(profile);
  assert(
    ex.shem_proof_has_media_white(doc) === 0,
    "zero channel is not a paper white",
  );
  const explicit = ex.shem_proof_render_paper_xyz(doc, mask, 4, 1, 0, xyz);
  assert(
    String(snapshot(explicit, 0)) === String(colors[0].rgba),
    "valid explicit white should work without wtpt",
  );
  new DataView(ex.memory.buffer, xyz, 24).setBigInt64(0, 0n, true);
  assert(
    ex.shem_proof_render_paper_xyz(doc, mask, 4, 1, 0, xyz) === 0,
    "zero explicit white was accepted",
  );
  assert(error(ex).includes("positive"), error(ex));
  ex.shem_free(xyz);
  ex.shem_free(mask);
  ex.shem_close(doc);
});

Deno.test("ADR 0141 I1, A2: the plates match the native hash", async () => {
  // The native test of the same name, in src/color/icc/proof/tests, reads
  // the same three files.
  const fixtures = `${root}tests/fixtures/separation`;
  const ex = await instance();
  const doc = open(ex, await Deno.readFile(`${fixtures}/rgb-ramps.pdf`), 72);
  assert(doc !== 0, error(ex));
  const profile = await Deno.readFile(`${fixtures}/cmyk-lab.icc`);
  const ptr = ex.shem_alloc(profile.length);
  new Uint8Array(ex.memory.buffer, ptr, profile.length).set(profile);
  assert(ex.shem_proof_prepare(doc, 0, ptr, profile.length) === 1, error(ex));
  ex.shem_free(ptr);
  const { width, height, plates } = JSON.parse(
    new TextDecoder().decode(
      new Uint8Array(
        ex.memory.buffer,
        ex.shem_proof_manifest_ptr(doc),
        ex.shem_proof_manifest_len(doc),
      ),
    ),
  );
  assert(width === 256 && height === 304, `${width} × ${height}`);
  // The names of the plates are in hexadecimal: C, M, Y and K.
  assert(String(plates) === "43,4d,59,4b", String(plates));
  // The memory of WebAssembly is little-endian, as the hash requires.
  const size = width * height * 2;
  const planes = new Uint8Array(4 * size);
  for (let i = 0; i < 4; i++) {
    planes.set(
      new Uint8Array(ex.memory.buffer, ex.shem_proof_plane_ptr(doc, i), size),
      i * size,
    );
  }
  ex.shem_close(doc);
  const digest = await crypto.subtle.digest("SHA-256", planes);
  const hash = Array.from(
    new Uint8Array(digest),
    (byte) => byte.toString(16).padStart(2, "0"),
  ).join("");
  const expected = await Deno.readTextFile(
    `${fixtures}/rgb-ramps-plates.sha256`,
  );
  assert(hash === expected.trimEnd(), `${hash} is not the native hash`);
});
