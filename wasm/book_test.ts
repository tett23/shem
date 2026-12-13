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
