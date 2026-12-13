/// <reference lib="dom" />
import {
  prepareReliefCanvas,
  readProofRelief,
  type ReliefPage,
  type ReliefState,
} from "./relief.ts";
import { proofPdf, proofProfile } from "./proof-fixture.ts";
import { prepareProofCanvas, type ProofExports } from "./proof.ts";

type Exports = ProofExports & {
  shem_open(ptr: number, len: number, dpi: number): number;
  shem_close(doc: number): void;
};

function assert(value: boolean, message: string): void {
  if (!value) throw new Error(message);
}

function same(a: Uint8Array, b: Uint8Array): boolean {
  return a.length === b.length && a.every((n, i) => n === b[i]);
}

function display() {
  const canvas = document.createElement("canvas");
  canvas.width = 160;
  canvas.height = 120;
  document.body.append(canvas);
  return canvas;
}

function pixels(gl: WebGL2RenderingContext): Uint8Array {
  const bytes = new Uint8Array(
    gl.drawingBufferWidth * gl.drawingBufferHeight * 4,
  );
  gl.readPixels(
    0,
    0,
    gl.drawingBufferWidth,
    gl.drawingBufferHeight,
    gl.RGBA,
    gl.UNSIGNED_BYTE,
    bytes,
  );
  assert(gl.getError() === gl.NO_ERROR, "read the actual WebGL2 pixels");
  return bytes;
}

function once(canvas: HTMLCanvasElement, name: string): Promise<void> {
  return new Promise((resolve, reject) => {
    const timer = setTimeout(
      () => reject(new Error("No " + name + " event.")),
      4000,
    );
    canvas.addEventListener(name, () => {
      clearTimeout(timer);
      resolve();
    }, { once: true });
  });
}

/** Headless-browser smoke test. Load a built module with no imports. */
export async function runReliefBrowserTest(module: WebAssembly.Module) {
  const compiled = (await WebAssembly.instantiate(module, {}))
    .exports as unknown as Exports;
  let separations = 0;
  const wasm: Exports = {
    ...compiled,
    shem_proof_prepare(doc, page, profile, length) {
      separations += 1;
      return compiled.shem_proof_prepare(doc, page, profile, length);
    },
  };
  const install = (bytes: Uint8Array) => {
    const value = wasm.shem_alloc(bytes.length);
    new Uint8Array(wasm.memory.buffer, value, bytes.length).set(bytes);
    return value;
  };
  const pdf = proofPdf();
  const pdfPointer = install(pdf);
  const doc = wasm.shem_open(pdfPointer, pdf.length, 288);
  wasm.shem_free(pdfPointer);
  assert(doc > 0, "open the PDF");
  try {
    const profile = proofProfile();
    const proofCanvas = display();
    const proof = prepareProofCanvas(wasm, proofCanvas, doc, 0, profile);
    const proofGl = proofCanvas.getContext("webgl2")!;
    const original = readProofRelief(wasm, doc, "4b", 80);
    assert(
      original.samples.some((value) => value > 0),
      "read a prepared CPU plane",
    );
    const confirmed = () => {
      const visible = install(new Uint8Array([1, 1, 1, 1]));
      const generation = wasm.shem_proof_render(doc, visible, 4, 0, 0);
      wasm.shem_free(visible);
      assert(
        generation > 0 && !!wasm.shem_proof_encode(doc, generation),
        "confirm and encode proof",
      );
      const bytes = (png: number) =>
        new Uint8Array(
          wasm.memory.buffer,
          wasm.shem_proof_bytes_ptr(doc, generation, png),
          wasm.shem_proof_bytes_len(doc, generation, png),
        ).slice();
      return { rgba: bytes(0), png: bytes(1) };
    };
    const before = confirmed();
    const planeBefore = Array.from({ length: 4 }, (_, index) => {
      return new Uint8Array(
        wasm.memory.buffer,
        wasm.shem_proof_plane_ptr(doc, index),
        original.width * original.height * 2,
      ).slice();
    });

    const input: ReliefPage = {
      width: 5,
      height: 4,
      dpi: 254,
      maxUm: 200,
      samples: Uint16Array.from(
        { length: 20 },
        (_, i) => (i % 5) ** 2 * 2300 + Math.floor(i / 5) ** 2 * 2400,
      ),
      varnish: Uint16Array.from(
        { length: 20 },
        (_, i) => i % 5 > 2 ? 65535 : 0,
      ),
      tac: Uint8Array.from(
        { length: 20 },
        (_, i) => i === 3 ? 1 : i === 11 ? 2 : 0,
      ),
    };
    const preparedRelief = prepareReliefCanvas(display(), original);
    assert(
      preparedRelief.state().status === "ready",
      preparedRelief.state().reason || "use the current proof plane for relief",
    );
    preparedRelief.setProjection("oblique");
    const cpu: number[] = [];
    const gpu: number[] = [];
    const settings = (all: boolean) => ({
      visible: [true, true, true, all],
      paperWhite: false,
      blackInk: false,
      displaySpace: "srgb" as const,
    });
    const proofSetup = performance.now();
    proof.preview(settings(true));
    proofGl.finish();
    const proofSetupMs = performance.now() - proofSetup;
    for (let i = 0; i < 9; i++) {
      const choice = settings(i % 2 === 0);
      let start = performance.now();
      proof.draw(choice);
      proofGl.finish();
      cpu.push(performance.now() - start);
      start = performance.now();
      proof.preview(choice);
      proofGl.finish();
      gpu.push(performance.now() - start);
    }
    cpu.sort((x, y) => x - y);
    gpu.sort((x, y) => x - y);
    assert(
      separations === 1,
      "rotate relief and switch proof plates after a single separation",
    );
    preparedRelief.close();
    proof.close();

    const canvas = display();
    const messages: ReliefState[] = [];
    const t0 = performance.now();
    const view = prepareReliefCanvas(canvas, input, {
      maxTileSide: 4,
      onState: (state) => messages.push(state),
    });
    assert(
      view.state().status === "ready",
      view.state().reason || "initialize GPU view",
    );
    const gl = canvas.getContext("webgl2")!;
    gl.finish();
    const setupMs = performance.now() - t0;
    const version = gl.getParameter(gl.VERSION) as string;
    const rendererInfo = gl.getExtension("WEBGL_debug_renderer_info");
    const renderer = gl.getParameter(
      rendererInfo?.UNMASKED_RENDERER_WEBGL ?? gl.RENDERER,
    ) as string;
    const softwareRenderer = rendererInfo
      ? /SwiftShader|llvmpipe|software|Microsoft Basic Render/i.test(renderer)
      : null;
    assert(gl.isEnabled(gl.DEPTH_TEST), "relief enables depth testing");

    const untiled = display();
    const reference = prepareReliefCanvas(untiled, input);
    assert(
      reference.state().status === "ready",
      reference.state().reason || "initialize single tile",
    );
    assert(
      same(pixels(gl), pixels(untiled.getContext("webgl2")!)),
      "tiled and untiled shading match",
    );
    reference.close();
    const front = pixels(gl);
    assert(
      view.state().actualProportions,
      "the initial height multiplier is one",
    );
    view.setProjection("oblique");
    assert(!same(front, pixels(gl)), "oblique draw changes the real GPU image");
    const oblique = pixels(gl);
    view.setHeightMultiplier(2);
    assert(
      view.state().heightMultiplier === 2 && !view.state().actualProportions,
      "report exaggeration",
    );
    assert(
      !same(oblique, pixels(gl)),
      "height exaggeration changes the real GPU image",
    );
    const rotation = pixels(gl);
    canvas.dispatchEvent(
      new PointerEvent("pointerdown", {
        pointerId: 1,
        button: 0,
        clientX: 10,
        clientY: 10,
      }),
    );
    canvas.dispatchEvent(
      new PointerEvent("pointermove", {
        pointerId: 1,
        clientX: 46,
        clientY: 26,
      }),
    );
    canvas.dispatchEvent(new PointerEvent("pointerup", { pointerId: 1 }));
    assert(view.state().projection === "custom", "pointer orbit");
    assert(!same(rotation, pixels(gl)), "drag changes the real GPU image");
    const beforeZoom = pixels(gl);
    canvas.dispatchEvent(
      new WheelEvent("wheel", { deltaY: -40, cancelable: true }),
    );
    assert(view.state().zoom > 1, "wheel zoom");
    assert(!same(beforeZoom, pixels(gl)), "zoom changes the real GPU image");
    const beforeComposite = pixels(gl);
    view.setComposite(new Uint8Array(5 * 4 * 4).fill(70));
    assert(
      !same(beforeComposite, pixels(gl)),
      "selected composite can change without rebuilding heights",
    );

    const timings: number[] = [];
    for (let i = 0; i < 9; i++) {
      const start = performance.now();
      view.setProjection(i % 2 ? "front" : "oblique");
      gl.finish();
      timings.push(performance.now() - start);
    }
    timings.sort((x, y) => x - y);

    const extension = gl.getExtension("WEBGL_lose_context");
    assert(!!extension, "actual context-loss extension available");
    const lost = once(canvas, "webglcontextlost");
    extension!.loseContext();
    await lost;
    assert(
      view.state().status === "context-lost" && !view.draw(),
      "GPU loss is reported",
    );
    const after = confirmed();
    assert(
      same(before.rgba, after.rgba) && same(before.png, after.png),
      "confirmed CPU raster and PNG unchanged",
    );
    for (const [index, plane] of planeBefore.entries()) {
      const current = new Uint8Array(
        wasm.memory.buffer,
        wasm.shem_proof_plane_ptr(doc, index),
        plane.length,
      );
      assert(same(plane, current), "unchanged CPU plate " + index);
    }
    view.close();
    assert(
      messages.some((s) => s.status === "context-lost") &&
        view.state().status === "closed",
      "status listener and cleanup",
    );

    const without = display();
    without.getContext("2d");
    const unavailable = prepareReliefCanvas(without, input);
    assert(
      unavailable.state().status === "unavailable",
      "unavailable WebGL2 is reported",
    );
    unavailable.close();
    return {
      version,
      renderer,
      softwareRenderer,
      setupMs,
      updateMedianMs: timings[4],
      samples: timings.length,
      pngBytes: after.png.length,
      planes: 4,
      separations,
      proofSetupMs,
      proofCpuMedianMs: cpu[4],
      proofGpuMedianMs: gpu[4],
    };
  } finally {
    wasm.shem_close(doc);
  }
}
