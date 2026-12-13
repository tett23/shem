/// <reference lib="dom" />
import { type BookPdfExports, openBookPreviewPdf } from "./book-pdf.ts";
import { mountBookPreview } from "./book-view.ts";

function fixture(isCover: boolean): Uint8Array {
  const contents = isCover
    ? [
      "0 0 0 1 k BT /F1 3 Tf 56 40 Td (SPINE) Tj ET 54 21 1 66 re f 60 21 1 66 re f",
    ]
    : [
      "0 0 0 1 k 10 45 51 1 re f",
      "0 0 0 1 k 10 45 51 1 re f",
      "0 0 0 1 k 10 45 51 1 re f",
    ];
  const count = contents.length;
  const objects = [
    "<< /Type /Catalog /Pages 2 0 R >>",
    `<< /Type /Pages /Count ${count} /Kids [${
      contents.map((_, i) => `${i + 4} 0 R`).join(" ")
    }] >>`,
    "<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica >>",
    ...contents.map((_, i) =>
      `<< /Type /Page /Parent 2 0 R /MediaBox [0 0 125 100] /TrimBox [10 20 ${
        isCover ? 115 : 60
      } 90] /Resources << /Font << /F1 3 0 R >> >> /Contents ${
        i + 4 + count
      } 0 R >>`
    ),
    ...contents.map((c) =>
      `<< /Length ${c.length} >>\nstream\n${c}\nendstream`
    ),
  ];
  let pdf = "%PDF-1.7\n";
  const positions = objects.map((object, i) => {
    const at = pdf.length;
    pdf += `${i + 1} 0 obj\n${object}\nendobj\n`;
    return at;
  });
  const offset = pdf.length;
  pdf += `xref\n0 ${1 + positions.length}\n0000000000 65535 f \n`;
  for (const at of positions) {
    pdf += `${String(at).padStart(10, "0")} 00000 n \n`;
  }
  pdf += `trailer\n<< /Size ${
    1 + positions.length
  } /Root 1 0 R >>\nstartxref\n${offset}\n%%EOF\n`;
  return new TextEncoder().encode(pdf);
}

function check(ok: unknown, message: string): asserts ok {
  if (!ok) throw new Error(message);
}

async function waitFor<T>(read: () => T | undefined): Promise<T> {
  for (let i = 0; i < 60; i++) {
    const value = read();
    if (value !== undefined) return value;
    await new Promise((done) => requestAnimationFrame(done));
  }
  throw new Error("The preview did not update.");
}

/** Run from a browser with the built, import-free shem Wasm module. */
export async function runBookBrowserTest(module: WebAssembly.Module) {
  const wasm = (await WebAssembly.instantiate(module, {}))
    .exports as unknown as BookPdfExports;
  let rejectedContext: WebGL2RenderingContext | null = null;
  const unavailableProof = openBookPreviewPdf(
    wasm,
    fixture(false),
    113,
    (canvas) => {
      rejectedContext = canvas.getContext("webgl2");
      throw new Error("No output profile.");
    },
  );
  try {
    const ordinary = await unavailableProof.pages[0].image();
    check(
      ordinary instanceof HTMLCanvasElement && ordinary.width > 0,
      "trim render fallback",
    );
    if (rejectedContext) {
      await waitFor(
        () => (rejectedContext?.isContextLost() ? true : undefined),
      );
    }
  } finally {
    unavailableProof.close();
  }
  const body = openBookPreviewPdf(wasm, fixture(false), 113);
  const cover = openBookPreviewPdf(wasm, fixture(true), 113);
  const host = document.createElement("main");
  host.style.width = "720px";
  document.body.append(host);
  const preview = mountBookPreview(host, {
    pages: body.pages,
    cover: cover.pages[0],
    binding: "left",
    bodyPaper: { thickness: { micrometers: 120, source: "manufacturer" } },
    spineMm: 5 * 25.4 / 72,
    gutterMm: { left: 2, right: 2 },
  });
  const label = (name: string) => {
    const control = Array.from(host.querySelectorAll<HTMLLabelElement>("label"))
      .find((element) => element.firstChild?.textContent?.trim() === name)
      ?.lastElementChild;
    check(
      control instanceof HTMLInputElement ||
        control instanceof HTMLSelectElement,
      name,
    );
    return control;
  };
  const apply = (name: string, value: string) => {
    const control = label(name);
    control.value = value;
    control.dispatchEvent(new Event("input", { bubbles: true }));
  };
  try {
    await preview.ready;
    const closed = await waitFor(() =>
      host.querySelector<HTMLElement>("[data-view=closed]") ?? undefined
    );
    const spine = closed.querySelector("[data-face=spine] canvas");
    check(spine instanceof HTMLCanvasElement, "A1: actual spine artwork");
    const rgba = spine.getContext("2d")?.getImageData(
      0,
      0,
      spine.width,
      spine.height,
    ).data;
    check(
      rgba?.some((value, i) => i % 4 !== 3 && value < 128),
      "A1: dark artwork on spine",
    );
    const transform = closed.style.transform;
    apply("Rotate", "130");
    await waitFor(() => {
      const current = host.querySelector<HTMLElement>("[data-view=closed]");
      return current && current.style.transform !== transform
        ? current
        : undefined;
    });

    apply("View", "cover");
    await waitFor(() => host.querySelector("[data-view=cover]") ?? undefined);
    check(
      host.querySelectorAll("[data-view=cover] [data-guide=line]").length === 2,
      "A1: spine lines",
    );
    check(
      host.querySelector("[role=status]")?.textContent?.includes("Spine"),
      "A1: spine dimension",
    );

    apply("View", "open");
    apply("Spread", "2");
    const left = await waitFor(() =>
      host.querySelector<HTMLElement>(
        "[data-view=open] [data-side=left][data-page='2']",
      ) ?? undefined
    );
    const angle = left.style.transform;
    apply("Opening angle", "85");
    await waitFor(() => {
      const page = host.querySelector<HTMLElement>(
        "[data-view=open] [data-side=left]",
      );
      return page && page.style.transform !== angle ? page : undefined;
    });

    apply("View", "spread");
    const flat = await waitFor(() =>
      host.querySelector("[data-view=spread]") ?? undefined
    );
    check(
      flat.querySelector("[data-side=left][data-page='2'] canvas"),
      "A2: same left-page artwork",
    );
    check(
      flat.querySelector("[data-side=right][data-page='3'] canvas"),
      "A2: same right-page artwork",
    );
    check(
      flat.querySelectorAll("[data-guide=band]").length === 2,
      "A2: both gutter bands",
    );
    apply("Binding", "right");
    await waitFor(() =>
      host.querySelector(
        "[data-view=spread] [data-side=left][data-page='3']",
      ) ?? undefined
    );
    check(
      host.querySelector("[data-view=spread] [data-side=right][data-page='2']"),
      "I2: interactive right binding",
    );
    const guides = label("Guides");
    check(guides instanceof HTMLInputElement, "guide control");
    guides.checked = false;
    guides.dispatchEvent(new Event("input", { bubbles: true }));
    await waitFor(() => {
      const current = host.querySelector("[data-view=spread]");
      return current && !current.querySelector("[data-guide]")
        ? current
        : undefined;
    });
  } finally {
    preview.close();
    cover.close();
    body.close();
    host.remove();
  }
}
