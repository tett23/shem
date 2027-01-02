/// <reference lib="dom" />
import { proofPdf, proofProfile } from "./proof-fixture.ts";
import { type PaperProofExports, preparePaperProofCanvas } from "./proof.ts";

type Exports = PaperProofExports & {
  shem_open(ptr: number, len: number, dpi: number): number;
  shem_close(doc: number): void;
};

function assert(value: boolean, message: string): void {
  if (!value) throw new Error(message);
}

function pixels(canvas: HTMLCanvasElement): Uint8Array {
  const gl = canvas.getContext("webgl2");
  if (!gl) throw new Error("Expected a WebGL2 proof.");
  const bytes = new Uint8Array(canvas.width * canvas.height * 4);
  gl.readPixels(
    0,
    0,
    canvas.width,
    canvas.height,
    gl.RGBA,
    gl.UNSIGNED_BYTE,
    bytes,
  );
  assert(gl.getError() === gl.NO_ERROR, "read the actual WebGL2 pixels");
  return bytes;
}

function same(a: Uint8Array, b: Uint8Array): boolean {
  return a.length === b.length && a.every((value, i) => value === b[i]);
}

/** Runs the proof on real WebGL2 and reads the confirmed PNG from the same view. */
export async function adr0110_i1_i2_paper_white_reuses_planes(
  module: WebAssembly.Module,
): Promise<void> {
  const compiled =
    (await WebAssembly.instantiate(module, { shem: { stop: () => 0 } }))
      .exports as unknown as Exports;
  let separations = 0;
  const wasm: Exports = {
    ...compiled,
    shem_proof_prepare(doc, page, ptr, len) {
      separations++;
      return compiled.shem_proof_prepare(doc, page, ptr, len);
    },
  };
  const pdf = proofPdf();
  const ptr = wasm.shem_alloc(pdf.length);
  new Uint8Array(wasm.memory.buffer, ptr, pdf.length).set(pdf);
  const doc = wasm.shem_open(ptr, pdf.length, 72);
  wasm.shem_free(ptr);
  assert(doc !== 0, "open paper proof fixture");
  try {
    const canvas = document.createElement("canvas");
    const profile = proofProfile();
    const view = preparePaperProofCanvas(wasm, canvas, doc, 0, {
      outputIcc: profile,
      grammageGsm: 80,
      bulkCm3PerG: 1.5,
    });
    try {
      assert(
        view.firstFrame.paperColorSource === "profile",
        "show ICC paper source",
      );
      assert(
        view.paperThickness.micrometers === 120,
        "show derived sheet thickness",
      );
      assert(
        view.paperThickness.source === "estimated-from-bulk",
        "label the estimate",
      );
      const planes = () =>
        Array.from(
          { length: 4 },
          (_, plane) =>
            Array.from(
              new Uint16Array(
                wasm.memory.buffer,
                wasm.shem_proof_plane_ptr(doc, plane),
                2,
              ),
            ),
        );
      const before = JSON.stringify(planes());
      for (const displaySpace of ["srgb", "display-p3"] as const) {
        const settings = { ...view.firstFrame.settings, displaySpace };
        const profileFrame = view.draw(settings);
        const profilePixels = pixels(canvas);
        const profilePng = view.png(profileFrame.generation);
        const approximate = view.preview({
          ...settings,
          paperColorXyzD50: [0.75, 0.8125, 0.5],
        });
        assert(
          approximate.paperColorSource === "explicit",
          "show explicit paper source",
        );
        assert(
          approximate.paperColorApproximate,
          "label explicit color approximate",
        );
        const gpu = pixels(canvas);
        const confirmed = view.confirm(approximate.generation);
        const cpu = pixels(canvas);
        assert(
          confirmed.paperColorSource === "explicit",
          "confirmation lost the chosen paper",
        );
        assert(!same(cpu, profilePixels), "paper white did not change");
        assert(
          !same(view.png(confirmed.generation), profilePng),
          "PNG lost the chosen paper",
        );
        assert(
          cpu.every((value, index) => Math.abs(value - gpu[index]) <= 2),
          `${displaySpace} GPU and CPU differ`,
        );
      }
      assert(separations === 1, "changing paper white repeated separation");
      assert(JSON.stringify(planes()) === before, "a retained plate changed");
    } finally {
      view.close();
    }

    const noWhite = new DataView(profile.buffer);
    noWhite.setInt32(noWhite.getUint32(160) + 8, 0);
    const fallback = preparePaperProofCanvas(wasm, canvas, doc, 0, {
      outputIcc: profile,
    });
    try {
      assert(
        fallback.firstFrame.paperColorSource === "unset",
        "report unavailable ICC white",
      );
      assert(
        same(
          pixels(canvas),
          (() => {
            fallback.draw({
              ...fallback.firstFrame.settings,
              paperWhite: false,
            });
            return pixels(canvas);
          })(),
        ),
        "fallback differed from turning paper simulation off",
      );
    } finally {
      fallback.close();
    }
  } finally {
    wasm.shem_close(doc);
  }
}
