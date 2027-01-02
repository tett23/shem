/// <reference lib="dom" />
import {
  type BookPdfExports,
  openBookPreviewPdf,
  type PreviewPage,
} from "./book-pdf.ts";
import { type BookPreviewInput, mountBookPreview } from "./book-view.ts";

export type ViewerSettings = Readonly<{
  binding: "left" | "right";
  dpi: number;
  spineMm?: number;
  bodyThicknessUm?: number;
  coverThicknessUm?: number;
  leftGutterMm?: number;
  rightGutterMm?: number;
  openingDegrees: number;
}>;

export type PdfHandle = Readonly<{
  pages: readonly PreviewPage[];
  close(): void;
}>;

export type PreviewHandle = Readonly<{
  ready: Promise<void>;
  close(): void;
}>;

export type BookPreviewControllerDeps = Readonly<{
  openPdf: (wasm: BookPdfExports, pdf: Uint8Array, dpi: number) => PdfHandle;
  mount: (host: HTMLElement, input: BookPreviewInput) => PreviewHandle;
  defaultWasm: () => Promise<BookPdfExports>;
  loadWasmBytes?: (bytes: Uint8Array) => Promise<BookPdfExports>;
  host: HTMLElement;
  status: HTMLElement;
}>;

export type BookPreviewUpdate = Readonly<{
  bodyBytes?: Uint8Array | null;
  coverBytes?: Uint8Array | null;
  wasmBytes?: Uint8Array | null;
  settings: ViewerSettings;
}>;

function requireOptionalPositive(
  value: number | undefined,
  label: string,
): number | undefined {
  if (value === undefined) return undefined;
  if (!Number.isFinite(value) || value <= 0) {
    throw new RangeError(`${label} must be finite and positive.`);
  }
  return value;
}

function requireOptionalGutter(
  value: number | undefined,
  label: string,
): number | undefined {
  if (value === undefined) return undefined;
  if (!Number.isFinite(value) || value < 0 || value > 100) {
    throw new RangeError(`${label} must be between 0 and 100.`);
  }
  return value;
}

function validateSettings(settings: ViewerSettings) {
  if (
    !Number.isSafeInteger(settings.dpi) ||
    settings.dpi < 1 ||
    settings.dpi > 1200
  ) {
    throw new RangeError("DPI must be an integer from 1 to 1200.");
  }
  if (
    !Number.isFinite(settings.openingDegrees) ||
    settings.openingDegrees < 0 ||
    settings.openingDegrees > 180
  ) {
    throw new RangeError("Opening angle must be between 0 and 180.");
  }
  requireOptionalPositive(settings.spineMm, "Spine width");
  requireOptionalPositive(settings.bodyThicknessUm, "Body thickness");
  requireOptionalPositive(settings.coverThicknessUm, "Cover thickness");
  requireOptionalGutter(settings.leftGutterMm, "Left gutter");
  requireOptionalGutter(settings.rightGutterMm, "Right gutter");
}

async function instantiateWasm(bytes: Uint8Array): Promise<BookPdfExports> {
  const copy = new Uint8Array(bytes.byteLength);
  copy.set(bytes);
  const { instance } = await WebAssembly.instantiate(copy, {
    shem: { stop: () => 0 },
  });
  return instance.exports as unknown as BookPdfExports;
}

export function createBookPreviewController(deps: BookPreviewControllerDeps) {
  let bodyPdf: PdfHandle | null = null;
  let coverPdf: PdfHandle | null = null;
  let preview: PreviewHandle | null = null;
  let defaultWasmPromise: Promise<BookPdfExports> | null = null;
  let cachedWasmBytes: Uint8Array | null = null;
  let cachedCustomWasm: BookPdfExports | null = null;
  let generation = 0;
  let disposed = false;

  function releaseActive() {
    if (preview) {
      preview.close();
      preview = null;
    }
    if (coverPdf) {
      coverPdf.close();
      coverPdf = null;
    }
    if (bodyPdf) {
      bodyPdf.close();
      bodyPdf = null;
    }
  }

  async function resolveWasm(
    wasmBytes: Uint8Array | null | undefined,
  ): Promise<BookPdfExports> {
    if (wasmBytes && wasmBytes.length > 0) {
      if (cachedWasmBytes === wasmBytes && cachedCustomWasm) {
        return cachedCustomWasm;
      }
      const load = deps.loadWasmBytes ?? instantiateWasm;
      const loaded = await load(wasmBytes);
      cachedWasmBytes = wasmBytes;
      cachedCustomWasm = loaded;
      return loaded;
    }
    cachedWasmBytes = null;
    cachedCustomWasm = null;
    if (!defaultWasmPromise) {
      defaultWasmPromise = deps.defaultWasm();
    }
    try {
      return await defaultWasmPromise;
    } catch (error) {
      defaultWasmPromise = null;
      throw error;
    }
  }

  async function apply(update: BookPreviewUpdate): Promise<void> {
    if (disposed) return;
    const current = ++generation;
    releaseActive();

    if (!update.bodyBytes || update.bodyBytes.length === 0) {
      deps.status.textContent = "Select a body PDF to preview.";
      return;
    }

    try {
      validateSettings(update.settings);
      deps.status.textContent = "Loading PDF preview...";
      const wasm = await resolveWasm(update.wasmBytes);
      if (disposed || current !== generation) return;

      const nextBody = deps.openPdf(
        wasm,
        update.bodyBytes,
        update.settings.dpi,
      );
      if (disposed || current !== generation) {
        nextBody.close();
        return;
      }

      let nextCover: PdfHandle | null = null;
      if (update.coverBytes && update.coverBytes.length > 0) {
        try {
          nextCover = deps.openPdf(
            wasm,
            update.coverBytes,
            update.settings.dpi,
          );
        } catch (error) {
          nextBody.close();
          throw error;
        }
        if (disposed || current !== generation) {
          nextCover.close();
          nextBody.close();
          return;
        }
        if (nextCover.pages.length === 0) {
          nextCover.close();
          nextBody.close();
          throw new Error("Cover PDF has no pages.");
        }
      }

      bodyPdf = nextBody;
      coverPdf = nextCover;

      const {
        binding,
        spineMm,
        bodyThicknessUm,
        coverThicknessUm,
        leftGutterMm,
        rightGutterMm,
        openingDegrees,
      } = update.settings;

      const nextPreview = deps.mount(deps.host, {
        pages: nextBody.pages,
        cover: nextCover?.pages[0],
        binding,
        bodyPaper: bodyThicknessUm !== undefined
          ? {
            thickness: { micrometers: bodyThicknessUm, source: "manufacturer" },
          }
          : undefined,
        coverPaper: coverThicknessUm !== undefined
          ? {
            thickness: {
              micrometers: coverThicknessUm,
              source: "manufacturer",
            },
          }
          : undefined,
        spineMm,
        gutterMm: leftGutterMm !== undefined || rightGutterMm !== undefined
          ? { left: leftGutterMm, right: rightGutterMm }
          : undefined,
        openingDegrees,
      });
      preview = nextPreview;
      await nextPreview.ready;
      if (!disposed && current === generation) {
        deps.status.textContent = "";
      }
    } catch (error) {
      releaseActive();
      if (!disposed && current === generation) {
        deps.status.textContent = error instanceof Error
          ? error.message
          : String(error);
      }
    }
  }

  function dispose() {
    if (disposed) return;
    disposed = true;
    generation++;
    releaseActive();
  }

  return { apply, dispose };
}

function optionalNumber(
  input: HTMLInputElement,
  label: string,
): number | undefined {
  const raw = input.value.trim();
  if (raw === "") return undefined;
  const value = Number(raw);
  if (!Number.isFinite(value)) {
    throw new RangeError(`${label} must be a valid number.`);
  }
  return value;
}

function requiredNumber(input: HTMLInputElement, label: string): number {
  const raw = input.value.trim();
  if (raw === "") {
    throw new RangeError(`${label} is required.`);
  }
  const value = Number(raw);
  if (!Number.isFinite(value)) {
    throw new RangeError(`${label} must be a valid number.`);
  }
  return value;
}

export function mountBookPreviewApp(doc: Document) {
  const byId = <T extends HTMLElement>(id: string): T => {
    const node = doc.getElementById(id);
    if (!node) throw new Error(`Missing element #${id}`);
    return node as T;
  };

  const bodyInput = byId<HTMLInputElement>("body-pdf");
  const coverInput = byId<HTMLInputElement>("cover-pdf");
  const clearCover = byId<HTMLButtonElement>("clear-cover");
  const wasmInput = byId<HTMLInputElement>("wasm-file");
  const clearWasm = byId<HTMLButtonElement>("clear-wasm");
  const bindingSelect = byId<HTMLSelectElement>("binding");
  const dpiInput = byId<HTMLInputElement>("dpi");
  const spineInput = byId<HTMLInputElement>("spine-mm");
  const bodyUmInput = byId<HTMLInputElement>("body-um");
  const coverUmInput = byId<HTMLInputElement>("cover-um");
  const leftGutterInput = byId<HTMLInputElement>("left-gutter-mm");
  const rightGutterInput = byId<HTMLInputElement>("right-gutter-mm");
  const openingInput = byId<HTMLInputElement>("opening-degrees");
  const status = byId<HTMLElement>("viewer-status");
  const host = byId<HTMLElement>("preview-host");
  const form = byId<HTMLElement>("viewer-settings");

  let bodyBytes: Uint8Array | null = null;
  let coverBytes: Uint8Array | null = null;
  let wasmBytes: Uint8Array | null = null;

  const controller = createBookPreviewController({
    host,
    status,
    openPdf: openBookPreviewPdf,
    mount: mountBookPreview,
    defaultWasm: async () => {
      const response = await fetch("./shem.wasm");
      if (!response.ok) {
        throw new Error(`Failed to load shem.wasm (${response.status}).`);
      }
      const bytes = new Uint8Array(await response.arrayBuffer());
      return instantiateWasm(bytes);
    },
  });

  function readSettings(): ViewerSettings {
    return {
      binding: bindingSelect.value === "right" ? "right" : "left",
      dpi: requiredNumber(dpiInput, "DPI"),
      spineMm: optionalNumber(spineInput, "Spine width"),
      bodyThicknessUm: optionalNumber(bodyUmInput, "Body thickness"),
      coverThicknessUm: optionalNumber(coverUmInput, "Cover thickness"),
      leftGutterMm: optionalNumber(leftGutterInput, "Left gutter"),
      rightGutterMm: optionalNumber(rightGutterInput, "Right gutter"),
      openingDegrees: requiredNumber(openingInput, "Opening angle"),
    };
  }

  function refresh() {
    try {
      const settings = readSettings();
      void controller.apply({
        bodyBytes,
        coverBytes,
        wasmBytes,
        settings,
      });
    } catch (error) {
      controller.dispose();
      status.textContent = error instanceof Error
        ? error.message
        : String(error);
    }
  }

  async function onBodyChange() {
    const file = bodyInput.files?.[0];
    bodyBytes = file ? new Uint8Array(await file.arrayBuffer()) : null;
    refresh();
  }

  async function onCoverChange() {
    const file = coverInput.files?.[0];
    coverBytes = file ? new Uint8Array(await file.arrayBuffer()) : null;
    refresh();
  }

  function onClearCover() {
    coverInput.value = "";
    coverBytes = null;
    refresh();
  }

  async function onWasmChange() {
    const file = wasmInput.files?.[0];
    wasmBytes = file ? new Uint8Array(await file.arrayBuffer()) : null;
    refresh();
  }

  function onClearWasm() {
    wasmInput.value = "";
    wasmBytes = null;
    refresh();
  }

  const win = doc.defaultView ?? globalThis;
  function onPageHide() {
    bodyInput.removeEventListener("change", onBodyChange);
    coverInput.removeEventListener("change", onCoverChange);
    clearCover.removeEventListener("click", onClearCover);
    wasmInput.removeEventListener("change", onWasmChange);
    clearWasm.removeEventListener("click", onClearWasm);
    form.removeEventListener("change", refresh);
    win.removeEventListener("pagehide", onPageHide);
    controller.dispose();
  }

  bodyInput.addEventListener("change", onBodyChange);
  coverInput.addEventListener("change", onCoverChange);
  clearCover.addEventListener("click", onClearCover);
  wasmInput.addEventListener("change", onWasmChange);
  clearWasm.addEventListener("click", onClearWasm);
  form.addEventListener("change", refresh);
  win.addEventListener("pagehide", onPageHide);

  return { dispose: onPageHide };
}

if (
  typeof document !== "undefined" && document.getElementById("book-preview-app")
) {
  mountBookPreviewApp(document);
}
