/// <reference lib="dom" />
import type { BookPageGeometry } from "./book.ts";
import type { PaperStock } from "./paper.ts";
import { type PaperProofExports, preparePaperProofCanvas } from "./proof.ts";

export type BookPdfExports = {
  memory: WebAssembly.Memory;
  shem_alloc(len: number): number;
  shem_free(ptr: number): void;
  shem_open_book(ptr: number, len: number, dpi: number): number;
  shem_page_count(doc: number): number;
  shem_book_page_geometry(doc: number, page: number): number;
  shem_book_geometry_ptr(doc: number): number;
  shem_book_geometry_len(doc: number): number;
  shem_render(doc: number, page: number): number;
  shem_image_ptr(doc: number): number;
  shem_image_width(doc: number): number;
  shem_image_height(doc: number): number;
  shem_error_ptr(): number;
  shem_error_len(): number;
  shem_close(doc: number): void;
};

/** The existing proof adapter can be supplied here; its first frame is copied. */
export type BookPaperProof = (
  canvas: HTMLCanvasElement,
  doc: number,
  page: number,
  stock?: PaperStock,
) => { close(): void };

export type PreviewPage = Readonly<{
  geometry: BookPageGeometry;
  image(stock?: PaperStock): CanvasImageSource | Promise<CanvasImageSource>;
}>;

export type BookPdfProfileEntry = Readonly<{
  page: number;
  mode: "2d" | "webgl2";
  shemRenderMs: number;
  rgbaTransferMs: number;
  webgl2PrepareMs: number;
  totalMs: number;
}>;

export type BookPdfProfile = Readonly<{
  entries: readonly BookPdfProfileEntry[];
  totalShemRenderMs: number;
  totalRgbaTransferMs: number;
  totalWebgl2PrepareMs: number;
}>;

export type BookPdfOptions = Readonly<{
  profile?: boolean;
}>;

function decoded(wasm: BookPdfExports, ptr: number, len: number): string {
  return new TextDecoder().decode(new Uint8Array(wasm.memory.buffer, ptr, len));
}

function failure(wasm: BookPdfExports): Error {
  return new Error(
    decoded(wasm, wasm.shem_error_ptr(), wasm.shem_error_len()) ||
      "Book PDF preview failed.",
  );
}

function supportsPaperProof(
  wasm: BookPdfExports,
): wasm is BookPdfExports & PaperProofExports {
  return "shem_proof_has_media_white" in wasm &&
    typeof wasm.shem_proof_has_media_white === "function" &&
    "shem_proof_render_paper_xyz" in wasm &&
    typeof wasm.shem_proof_render_paper_xyz === "function";
}

/** Open a separate trim-box handle for the preview. Page indices here are zero-based. */
export function openBookPreviewPdf(
  wasm: BookPdfExports,
  pdf: Uint8Array,
  dpi: number,
  proof?: BookPaperProof,
  options?: BookPdfOptions,
): {
  pages: readonly PreviewPage[];
  close(): void;
  profile(): BookPdfProfile | undefined;
} {
  if (!Number.isSafeInteger(dpi) || dpi < 1 || dpi > 1200) {
    throw new RangeError("DPI must be an integer from 1 to 1200.");
  }
  const ptr = wasm.shem_alloc(pdf.length);
  if (!ptr) throw failure(wasm);
  let doc: number;
  try {
    new Uint8Array(wasm.memory.buffer, ptr, pdf.length).set(pdf);
    doc = wasm.shem_open_book(ptr, pdf.length, dpi);
  } finally {
    wasm.shem_free(ptr);
  }
  if (!doc) throw failure(wasm);
  let closed = false;
  const entries: BookPdfProfileEntry[] | undefined = options?.profile === true
    ? []
    : undefined;
  const renderProof = proof ??
    (supportsPaperProof(wasm)
      ? (canvas, document, page, stock) =>
        preparePaperProofCanvas(wasm, canvas, document, page, stock)
      : undefined);

  function image(page: number, stock?: PaperStock): HTMLCanvasElement {
    if (closed) throw new Error("The preview document is closed.");
    const totalStart = entries ? performance.now() : 0;
    if (renderProof) {
      const proofCanvas = document.createElement("canvas");
      // Acquire the context with the proof adapter's attributes so it can be
      // released even when preparation fails before returning a view.
      const proofGl = proofCanvas.getContext("webgl2", {
        alpha: false,
        antialias: false,
        preserveDrawingBuffer: true,
      });
      if (proofGl) {
        let view: { close(): void } | undefined;
        try {
          const glStart = entries ? performance.now() : 0;
          view = renderProof(proofCanvas, doc, page, stock);
          const copy = document.createElement("canvas");
          copy.width = proofCanvas.width;
          copy.height = proofCanvas.height;
          const context = copy.getContext("2d");
          if (!context) throw new Error("Canvas is unavailable.");
          context.drawImage(proofCanvas, 0, 0);
          if (entries) {
            const now = performance.now();
            entries.push({
              page,
              mode: "webgl2",
              shemRenderMs: 0,
              rgbaTransferMs: 0,
              webgl2PrepareMs: now - glStart,
              totalMs: now - totalStart,
            });
          }
          return copy;
        } catch {
          // Some PDFs cannot be separated or have no usable output profile.
          // The same trim-box handle still supplies their ordinary preview.
        } finally {
          try {
            view?.close();
          } finally {
            proofGl.getExtension("WEBGL_lose_context")?.loseContext();
          }
        }
      }
    }
    const renderStart = entries ? performance.now() : 0;
    if (!wasm.shem_render(doc, page)) throw failure(wasm);
    const renderEnd = entries ? performance.now() : 0;
    const width = wasm.shem_image_width(doc);
    const height = wasm.shem_image_height(doc);
    const rgba = new Uint8ClampedArray(
      wasm.memory.buffer,
      wasm.shem_image_ptr(doc),
      width * height * 4,
    ).slice();
    const canvas = document.createElement("canvas");
    canvas.width = width;
    canvas.height = height;
    const context = canvas.getContext("2d");
    if (!context) throw new Error("Canvas is unavailable.");
    context.putImageData(new ImageData(rgba, width, height), 0, 0);
    if (entries) {
      const now = performance.now();
      entries.push({
        page,
        mode: "2d",
        shemRenderMs: renderEnd - renderStart,
        rgbaTransferMs: now - renderEnd,
        webgl2PrepareMs: 0,
        totalMs: now - totalStart,
      });
    }
    return canvas;
  }

  function close() {
    if (closed) return;
    closed = true;
    wasm.shem_close(doc);
  }
  function profile(): BookPdfProfile | undefined {
    if (!entries) return undefined;
    let totalShemRenderMs = 0;
    let totalRgbaTransferMs = 0;
    let totalWebgl2PrepareMs = 0;
    for (const entry of entries) {
      totalShemRenderMs += entry.shemRenderMs;
      totalRgbaTransferMs += entry.rgbaTransferMs;
      totalWebgl2PrepareMs += entry.webgl2PrepareMs;
    }
    return {
      entries: entries.slice(),
      totalShemRenderMs,
      totalRgbaTransferMs,
      totalWebgl2PrepareMs,
    };
  }
  try {
    const pages = Array.from(
      { length: wasm.shem_page_count(doc) },
      (_, page) => {
        if (!wasm.shem_book_page_geometry(doc, page)) throw failure(wasm);
        const geometry = JSON.parse(decoded(
          wasm,
          wasm.shem_book_geometry_ptr(doc),
          wasm.shem_book_geometry_len(doc),
        )) as BookPageGeometry;
        return { geometry, image: (stock?: PaperStock) => image(page, stock) };
      },
    );
    return { pages, close, profile };
  } catch (error) {
    close();
    throw error;
  }
}
