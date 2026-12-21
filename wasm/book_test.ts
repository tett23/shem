import { type BookPageGeometry, layoutBookPreview, pageFrame } from "./book.ts";

function assert(ok: unknown, message: string): asserts ok {
  if (!ok) throw new Error(message);
}

function close(actual: number, expected: number) {
  assert(Math.abs(actual - expected) < 1e-7, `${actual} != ${expected}`);
}

const pt = (mm: number) => mm * 72 / 25.4;
const q = (n: number) => Math.round(n * 2 ** 32).toString();
function page(
  index: number,
  widthMm = 100,
  heightMm = 150,
): BookPageGeometry {
  return {
    pdfSha256: "a".repeat(64),
    page: index,
    width: Math.ceil(pt(widthMm)),
    height: Math.ceil(pt(heightMm)),
    box: ["0", "0", q(pt(widthMm)), q(pt(heightMm))],
    boxSource: "TrimBox",
    userUnit: q(1),
    dpi: 72,
    rotate: 0,
    matrix: [q(1), "0", "0", q(-1), "0", q(pt(heightMm))],
  };
}

const pages = (n: number) => Array.from({ length: n }, (_, i) => page(i + 1));

Deno.test("adr0111_i1_body_stack_and_spine_width", () => {
  const bodyPaper = {
    thickness: { micrometers: 120, source: "measured" as const },
  };
  const base = { bodyPaper, binding: "left" as const };
  const even = layoutBookPreview({ ...base, pages: pages(100) });
  assert(even.leaves === 50 && even.bodyThicknessMm === 6, "even body");
  assert(even.spineMm === 6 && even.spineSource === "body", "inferred spine");
  const odd = layoutBookPreview({
    ...base,
    pages: pages(101),
    cover: page(1, 207),
    coverPaper: { thickness: { micrometers: 240, source: "manufacturer" } },
    spineMm: 7,
  });
  assert(odd.leaves === 51 && odd.bodyThicknessMm === 6.12, "odd body");
  assert(
    odd.spineMm === 7 && odd.spineSource === "specified",
    "specified spine",
  );
  assert(odd.coverThicknessMm === 0.24, "separate cover");
  assert(odd.spreads.at(-1)?.left?.blank, "terminal blank");
  const unknown = layoutBookPreview({ pages: pages(1), binding: "left" });
  assert(unknown.bodyThicknessMm === null && unknown.spineMm === null, "unset");
});

Deno.test("adr0111_i2_binding_direction_and_gutter", () => {
  for (const binding of ["left", "right"] as const) {
    const layout = layoutBookPreview({
      pages: pages(4),
      spineMm: 6,
      binding,
      gutterMm: { left: 3, right: 5 },
    });
    const { spreads, coverPanels } = layout;
    assert(
      spreads[0][binding === "left" ? "right" : "left"]?.page === 1,
      "first page",
    );
    assert(spreads[0][binding] === null, "first page is alone");
    assert(spreads[1][binding]?.page === 2, "earlier page");
    assert(spreads[1].left?.gutterEdge === "right", "left inner edge");
    assert(spreads[1].right?.gutterEdge === "left", "right inner edge");
    assert(spreads[1].left?.gutterMm === 3, "left guide width");
    assert(spreads[1].right?.gutterMm === 5, "right guide width");
    assert(
      coverPanels?.map((p) => p.role).join(",") ===
        (binding === "left" ? "back,spine,front" : "front,spine,back"),
      "mirrored cover",
    );
  }
});

Deno.test("adr0111_i3_cover_mismatch_does_not_rescale", () => {
  const layout = layoutBookPreview({
    pages: pages(2),
    cover: page(1, 204),
    binding: "left",
    spineMm: 6,
  });
  assert(layout.coverArtwork && layout.coverDifferenceMm, "cover comparison");
  close(layout.coverDifferenceMm.width, -2);
  close(layout.coverArtwork.xMm, 1);
  close(layout.coverArtwork.widthMm, 204);
  assert(layout.coverArtwork.scale === 1, "original artwork scale");
});

Deno.test("geometry-v1 rotation, UserUnit and fractional outer edge", () => {
  const frame = pageFrame({
    pdfSha256: "b".repeat(64),
    page: 1,
    width: 5,
    height: 7,
    box: [q(10), q(-3), q(14), q(0)],
    boxSource: "CropBox",
    userUnit: q(1.5),
    dpi: 80,
    rotate: 90,
    matrix: ["0", q(5 / 3), q(5 / 3), "0", q(5), q(-50 / 3)],
  });
  close(frame.widthMm, 4.5 * 25.4 / 72);
  close(frame.heightMm, 6 * 25.4 / 72);
  close(frame.image.width, 5);
  close(frame.image.height, 20 / 3);
  assert(frame.boxSource === "CropBox", "show the selected box");
});

Deno.test("book dimensions and preview input diagnostics", () => {
  const typedError = (f: () => unknown, pattern: RegExp) => {
    try {
      f();
    } catch (error) {
      assert(pattern.test(String(error)), String(error));
      return;
    }
    throw new Error("expected invalid input");
  };
  typedError(
    () => layoutBookPreview({ pages: [], binding: "left" }),
    /at least one/,
  );
  typedError(
    () => layoutBookPreview({ pages: [page(1), page(7, 99)], binding: "left" }),
    /page 7.*different trim dimensions/,
  );
  layoutBookPreview({
    pages: pages(1),
    binding: "left",
    gutterMm: { left: 100 },
  });
  typedError(
    () =>
      layoutBookPreview({
        pages: pages(1),
        binding: "left",
        gutterMm: { left: 101 },
      }),
    /left gutter/,
  );
  typedError(
    () =>
      layoutBookPreview({
        pages: pages(1),
        binding: "left",
        openingDegrees: 181,
      }),
    /Opening angle/,
  );
});

Deno.test("adr0131_i1_i2_i3_wasm_preview_profiler", async () => {
  const { openBookPreviewPdf } = await import("./book-pdf.ts");
  const { mountBookPreview } = await import("./book-view.ts");

  type MockElement = {
    tag: string;
    width: number;
    height: number;
    value: string;
    valueAsNumber: number;
    checked: boolean;
    hidden: boolean;
    textContent: string | null;
    clientWidth: number;
    ownerDocument: { defaultView: null };
    style: Record<string, string>;
    dataset: Record<string, string>;
    children: MockElement[];
    append(...nodes: (MockElement | string)[]): void;
    replaceChildren(...nodes: MockElement[]): void;
    setAttribute(name: string, value: string): void;
    add(opt: { text: string; value: string }): void;
    addEventListener(): void;
    removeEventListener(): void;
    remove(): void;
    getContext(kind: string): Record<string, unknown> | null;
  };

  function makeEl(tag: string, webgl2: boolean): MockElement {
    const el: MockElement = {
      tag,
      width: 0,
      height: 0,
      value: "",
      valueAsNumber: 1,
      checked: false,
      hidden: false,
      textContent: "",
      clientWidth: 400,
      ownerDocument: { defaultView: null },
      style: {},
      dataset: {},
      children: [],
      append(...nodes) {
        for (const n of nodes) {
          if (typeof n !== "string") el.children.push(n);
        }
      },
      replaceChildren(...nodes) {
        el.children = [...nodes];
      },
      setAttribute() {},
      add(opt) {
        if (!el.value) el.value = opt.value;
      },
      addEventListener() {},
      removeEventListener() {},
      remove() {},
      getContext(kind: string) {
        if (kind === "2d") {
          return {
            putImageData(img: { data: Uint8ClampedArray }) {
              el.dataset.pixels = Array.from(img.data).join(",");
            },
            drawImage() {},
          };
        }
        if (kind === "webgl2" && webgl2) {
          return {
            getExtension() {
              return { loseContext() {} };
            },
          };
        }
        return null;
      },
    };
    return el;
  }

  const g = globalThis as unknown as {
    document: { createElement(tag: string): MockElement };
    Option: new (
      text: string,
      value: string,
    ) => { text: string; value: string };
    ImageData: new (data: Uint8ClampedArray, w: number, h: number) => {
      data: Uint8ClampedArray;
      width: number;
      height: number;
    };
    ResizeObserver: new (cb: () => void) => {
      observe(): void;
      disconnect(): void;
    };
  };
  const origDoc = g.document;
  const origOpt = g.Option;
  const origImg = g.ImageData;
  const origRo = g.ResizeObserver;
  const origNow = performance.now;

  let webgl2Enabled = false;
  let nowCalls = 0;
  let clock = 100;

  try {
    g.document = {
      createElement(tag: string) {
        return makeEl(tag, webgl2Enabled);
      },
    };
    g.Option = function (text: string, value: string) {
      return { text, value };
    } as unknown as typeof g.Option;
    g.ImageData = function (data: Uint8ClampedArray, w: number, h: number) {
      return { data, width: w, height: h };
    } as unknown as typeof g.ImageData;
    g.ResizeObserver = function () {
      return { observe() {}, disconnect() {} };
    } as unknown as typeof g.ResizeObserver;
    performance.now = () => {
      nowCalls += 1;
      clock += 0.5;
      return clock;
    };

    const memory = new WebAssembly.Memory({ initial: 1 });
    const rgbaOffset = 4096;
    new Uint8Array(memory.buffer, rgbaOffset, 16).set([
      10,
      20,
      30,
      255,
      40,
      50,
      60,
      255,
      70,
      80,
      90,
      255,
      100,
      110,
      120,
      255,
    ]);
    const geomJson = new TextEncoder().encode(JSON.stringify(page(1)));
    const geomOffset = 2048;
    new Uint8Array(memory.buffer, geomOffset, geomJson.length).set(geomJson);

    const wasm = {
      memory,
      shem_alloc: () => 512,
      shem_free: () => {},
      shem_open_book: () => 1,
      shem_page_count: () => 1,
      shem_book_page_geometry: () => 1,
      shem_book_geometry_ptr: () => geomOffset,
      shem_book_geometry_len: () => geomJson.length,
      shem_render: () => 1,
      shem_image_ptr: () => rgbaOffset,
      shem_image_width: () => 2,
      shem_image_height: () => 2,
      shem_error_ptr: () => 0,
      shem_error_len: () => 0,
      shem_close: () => {},
    };

    // 1. Disabled profiler: performance.now() must not be called, profile() is undefined
    const pdfOff = openBookPreviewPdf(
      wasm,
      new Uint8Array([1, 2, 3]),
      72,
      undefined,
      { profile: false },
    );
    const canvasOff = pdfOff.pages[0].image() as unknown as MockElement;
    assert(pdfOff.profile() === undefined, "disabled pdf profile()");
    const hostOff = makeEl("div", false);
    const viewOff = mountBookPreview(hostOff as unknown as HTMLElement, {
      pages: pdfOff.pages,
      binding: "left",
      profile: false,
    });
    await viewOff.ready;
    assert(viewOff.profile() === undefined, "disabled view profile()");
    assert(
      nowCalls === 0,
      `expected 0 performance.now() calls, got ${nowCalls}`,
    );
    viewOff.close();
    pdfOff.close();

    // 2. Enabled profiler (2D path)
    const pdfOn = openBookPreviewPdf(
      wasm,
      new Uint8Array([1, 2, 3]),
      72,
      undefined,
      { profile: true },
    );
    const canvasOn = pdfOn.pages[0].image() as unknown as MockElement;
    assert(
      canvasOff.dataset.pixels === canvasOn.dataset.pixels,
      "2D pixels must match",
    );
    const pdfProf = pdfOn.profile();
    assert(pdfProf !== undefined, "enabled pdf profile()");
    assert(pdfProf.entries.length === 1, "one 2d entry");
    assert(pdfProf.entries[0].mode === "2d", "mode 2d");
    assert(
      Number.isFinite(pdfProf.entries[0].shemRenderMs) &&
        pdfProf.entries[0].shemRenderMs >= 0,
      "shemRenderMs",
    );
    assert(
      Number.isFinite(pdfProf.entries[0].rgbaTransferMs) &&
        pdfProf.entries[0].rgbaTransferMs >= 0,
      "rgbaTransferMs",
    );
    assert(pdfProf.entries[0].webgl2PrepareMs === 0, "webgl2PrepareMs 0 in 2d");

    const hostOn = makeEl("div", false);
    const viewOn = mountBookPreview(hostOn as unknown as HTMLElement, {
      pages: pdfOn.pages,
      binding: "left",
      profile: true,
    });
    await viewOn.ready;
    const viewProf = viewOn.profile();
    assert(viewProf !== undefined, "enabled view profile()");
    assert(viewProf.entries.length >= 1, "at least one domDrawMs entry");
    assert(
      Number.isFinite(viewProf.entries[0].domDrawMs) &&
        viewProf.entries[0].domDrawMs >= 0,
      "domDrawMs",
    );
    viewOn.close();
    pdfOn.close();

    // 3. Enabled profiler (WebGL2 path)
    webgl2Enabled = true;
    const pdfGl = openBookPreviewPdf(
      wasm,
      new Uint8Array([1, 2, 3]),
      72,
      () => ({ close() {} }),
      { profile: true },
    );
    pdfGl.pages[0].image();
    const glProf = pdfGl.profile();
    assert(
      glProf !== undefined && glProf.entries[0].mode === "webgl2",
      "webgl2 mode",
    );
    assert(
      Number.isFinite(glProf.entries[0].webgl2PrepareMs) &&
        glProf.entries[0].webgl2PrepareMs >= 0,
      "webgl2PrepareMs",
    );
    pdfGl.close();
  } finally {
    g.document = origDoc;
    g.Option = origOpt;
    g.ImageData = origImg;
    g.ResizeObserver = origRo;
    performance.now = origNow;
  }
});
