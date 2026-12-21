import {
  type BookPreviewControllerDeps,
  createBookPreviewController,
} from "./book-preview.ts";
import type { BookPdfExports } from "./book-pdf.ts";
import type { BookPageGeometry } from "./book.ts";

function assert(ok: unknown, message: string): asserts ok {
  if (!ok) throw new Error(message);
}

const pt = (mm: number) => mm * 72 / 25.4;
const q = (n: number) => Math.round(n * 2 ** 32).toString();

function stubGeometry(page: number): BookPageGeometry {
  return {
    pdfSha256: "a".repeat(64),
    page,
    width: Math.ceil(pt(100)),
    height: Math.ceil(pt(150)),
    box: ["0", "0", q(pt(100)), q(pt(150))],
    boxSource: "TrimBox",
    userUnit: q(1),
    dpi: 72,
    rotate: 0,
    matrix: [q(1), "0", "0", q(-1), "0", q(pt(150))],
  };
}

Deno.test("adr0130_i3_close_removes_listeners_and_viewer_releases_handles", async () => {
  const closedPdfs: string[] = [];
  const closedPreviews: number[] = [];
  let pdfSeq = 0;
  let previewSeq = 0;

  const host = { textContent: "" } as unknown as HTMLElement;
  const status = { textContent: "" } as unknown as HTMLElement;
  const dummyWasm = {} as BookPdfExports;

  const deps: BookPreviewControllerDeps = {
    host,
    status,
    defaultWasm: () => Promise.resolve(dummyWasm),
    openPdf: (_wasm, bytes) => {
      const id = `pdf-${++pdfSeq}-len${bytes.length}`;
      return {
        pages: [{
          geometry: stubGeometry(1),
          image: () => {
            throw new Error("unused");
          },
        }],
        close() {
          closedPdfs.push(id);
        },
      };
    },
    mount: () => {
      const id = ++previewSeq;
      return {
        ready: Promise.resolve(),
        close() {
          closedPreviews.push(id);
        },
      };
    },
  };

  const controller = createBookPreviewController(deps);

  // 1. Load body + cover PDF
  await controller.apply({
    bodyBytes: new Uint8Array([1, 2, 3]),
    coverBytes: new Uint8Array([4, 5]),
    settings: { binding: "left", dpi: 72, openingDegrees: 110 },
  });
  assert(closedPdfs.length === 0, "initial PDFs stay open");
  assert(closedPreviews.length === 0, "initial preview stays open");

  // 2. Replace body PDF -> previous preview and previous PDFs must be closed
  await controller.apply({
    bodyBytes: new Uint8Array([1, 2, 3, 4]),
    coverBytes: new Uint8Array([4, 5]),
    settings: { binding: "left", dpi: 72, openingDegrees: 110 },
  });
  assert(
    JSON.stringify(closedPreviews) === "[1]",
    "previous preview closed on PDF replacement",
  );
  assert(
    closedPdfs.includes("pdf-1-len3") && closedPdfs.includes("pdf-2-len2"),
    "previous body and cover PDFs closed on replacement",
  );

  // 3. Invalid input (DPI out of range) -> closes active preview and PDFs, reports error
  await controller.apply({
    bodyBytes: new Uint8Array([1, 2, 3, 4]),
    coverBytes: null,
    settings: { binding: "left", dpi: 9999, openingDegrees: 110 },
  });
  assert(
    closedPreviews.includes(2),
    "active preview closed on validation error",
  );
  assert(
    closedPdfs.includes("pdf-3-len4") && closedPdfs.includes("pdf-4-len2"),
    "active PDFs closed on validation error",
  );
  assert(
    (status.textContent ?? "").includes("DPI"),
    `expected DPI diagnostic, got: ${status.textContent}`,
  );

  // 4. Valid load again, then dispose -> closes remaining handles and ignores later apply()
  await controller.apply({
    bodyBytes: new Uint8Array([9]),
    coverBytes: null,
    settings: { binding: "right", dpi: 72, openingDegrees: 90 },
  });
  const countBeforeDispose = closedPdfs.length;
  controller.dispose();
  assert(
    closedPreviews.includes(3),
    "active preview closed on dispose",
  );
  assert(
    closedPdfs.length === countBeforeDispose + 1,
    "active body PDF closed on dispose",
  );

  // Subsequent apply after dispose must be a no-op
  await controller.apply({
    bodyBytes: new Uint8Array([10]),
    coverBytes: null,
    settings: { binding: "left", dpi: 72, openingDegrees: 110 },
  });
  assert(
    closedPdfs.length === countBeforeDispose + 1 && previewSeq === 3,
    "no new handles or previews created after dispose",
  );
});
