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

/** Run from a browser with the built shem Wasm module. */
export async function runBookBrowserTest(module: WebAssembly.Module) {
  const wasm =
    (await WebAssembly.instantiate(module, { shem: { stop: () => 0 } }))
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

  await adr0130_i1_3d_rotation_drag_and_clamp(wasm);
  await adr0130_i2_flat_views_disable_rotation_and_view_switch_resets(wasm);
  await adr0130_i3_close_removes_listeners_and_viewer_releases_handles(wasm);
  await adr0130_i4_rotation_and_opening_avoid_canvas_recreation(wasm);
}

function findControl(
  host: HTMLElement,
  name: string,
): HTMLInputElement | HTMLSelectElement {
  const control = Array.from(host.querySelectorAll<HTMLLabelElement>("label"))
    .find((element) => element.firstChild?.textContent?.trim() === name)
    ?.lastElementChild;
  check(
    control instanceof HTMLInputElement ||
      control instanceof HTMLSelectElement,
    name,
  );
  return control;
}

function setControl(
  host: HTMLElement,
  name: string,
  value: string,
) {
  const control = findControl(host, name);
  control.value = value;
  control.dispatchEvent(new Event("input", { bubbles: true }));
}

function parseRotation(transform: string): { pitch: number; yaw: number } {
  const match = transform.match(
    /rotateX\(([-\d.eE+]+)deg\)\s+rotateY\(([-\d.eE+]+)deg\)/,
  );
  check(match, `expected rotateX/rotateY in transform: ${transform}`);
  return { pitch: Number(match[1]), yaw: Number(match[2]) };
}

function closeTo(actual: number, expected: number, label: string) {
  check(
    Math.abs(actual - expected) < 1e-6,
    `${label}: ${actual} != ${expected}`,
  );
}

function dragScene(
  scene: HTMLElement,
  startX: number,
  startY: number,
  dx: number,
  dy: number,
  pointerId = 1,
) {
  scene.dispatchEvent(
    new PointerEvent("pointerdown", {
      bubbles: true,
      cancelable: true,
      isPrimary: true,
      button: 0,
      pointerId,
      clientX: startX,
      clientY: startY,
      pointerType: "mouse",
    }),
  );
  const win = scene.ownerDocument.defaultView ?? globalThis;
  win.dispatchEvent(
    new PointerEvent("pointermove", {
      bubbles: true,
      cancelable: true,
      isPrimary: true,
      button: 0,
      pointerId,
      clientX: startX + dx,
      clientY: startY + dy,
      pointerType: "mouse",
    }),
  );
  win.dispatchEvent(
    new PointerEvent("pointerup", {
      bubbles: true,
      cancelable: true,
      isPrimary: true,
      button: 0,
      pointerId,
      clientX: startX + dx,
      clientY: startY + dy,
      pointerType: "mouse",
    }),
  );
}

async function adr0130_i1_3d_rotation_drag_and_clamp(wasm: BookPdfExports) {
  const body = openBookPreviewPdf(wasm, fixture(false), 72);
  const cover = openBookPreviewPdf(wasm, fixture(true), 72);
  const host = document.createElement("main");
  host.style.width = "720px";
  document.body.append(host);
  const preview = mountBookPreview(host, {
    pages: body.pages,
    cover: cover.pages[0],
    binding: "left",
    spineMm: 5 * 25.4 / 72,
  });
  try {
    await preview.ready;
    const scene = host.querySelector<HTMLElement>("[role=region]");
    check(scene, "scene region");
    for (const view of ["closed", "open"] as const) {
      if (view === "open") {
        setControl(host, "View", "open");
      }
      const root = await waitFor(() =>
        host.querySelector<HTMLElement>(`[data-view=${view}]`) ?? undefined
      );
      const rotate = findControl(host, "Rotate") as HTMLInputElement;
      const tilt = findControl(host, "Tilt") as HTMLInputElement;
      check(!rotate.closest("label")?.hidden, `${view}: Rotate visible`);
      check(!tilt.closest("label")?.hidden, `${view}: Tilt visible`);

      setControl(host, "Rotate", "42.5");
      setControl(host, "Tilt", "-21.5");
      let rot = parseRotation(root.style.transform);
      closeTo(rot.yaw, 42.5, `${view} slider yaw`);
      closeTo(rot.pitch, -21.5, `${view} slider pitch`);
      closeTo(Number(rotate.value), 42.5, `${view} Rotate value`);
      closeTo(Number(tilt.value), -21.5, `${view} Tilt value`);

      // Drag dx=+100 (+50 deg yaw -> 92.5), dy=-40 (+20 deg pitch -> -1.5)
      dragScene(scene, 100, 100, 100, -40);
      rot = parseRotation(root.style.transform);
      closeTo(rot.yaw, 92.5, `${view} drag yaw`);
      closeTo(rot.pitch, -1.5, `${view} drag pitch`);
      closeTo(Number(rotate.value), 92.5, `${view} drag Rotate value`);
      closeTo(Number(tilt.value), -1.5, `${view} drag Tilt value`);

      // Clamp to +180 / +85
      dragScene(scene, 100, 100, 500, -500);
      rot = parseRotation(root.style.transform);
      closeTo(rot.yaw, 180, `${view} clamp max yaw`);
      closeTo(rot.pitch, 85, `${view} clamp max pitch`);
      closeTo(Number(rotate.value), 180, `${view} clamp max Rotate`);
      closeTo(Number(tilt.value), 85, `${view} clamp max Tilt`);

      // Clamp to -180 / -85
      dragScene(scene, 100, 100, -1000, 1000);
      rot = parseRotation(root.style.transform);
      closeTo(rot.yaw, -180, `${view} clamp min yaw`);
      closeTo(rot.pitch, -85, `${view} clamp min pitch`);
      closeTo(Number(rotate.value), -180, `${view} clamp min Rotate`);
      closeTo(Number(tilt.value), -85, `${view} clamp min Tilt`);
    }
  } finally {
    preview.close();
    cover.close();
    body.close();
    host.remove();
  }
}

async function adr0130_i2_flat_views_disable_rotation_and_view_switch_resets(
  wasm: BookPdfExports,
) {
  const body = openBookPreviewPdf(wasm, fixture(false), 72);
  const cover = openBookPreviewPdf(wasm, fixture(true), 72);
  const host = document.createElement("main");
  host.style.width = "720px";
  document.body.append(host);
  const preview = mountBookPreview(host, {
    pages: body.pages,
    cover: cover.pages[0],
    binding: "left",
    spineMm: 5 * 25.4 / 72,
  });
  try {
    await preview.ready;
    const scene = host.querySelector<HTMLElement>("[role=region]");
    check(scene, "scene region");

    // Switch to open, rotate, then check same-view changes keep rotation
    setControl(host, "View", "open");
    let openRoot = await waitFor(() =>
      host.querySelector<HTMLElement>("[data-view=open]") ?? undefined
    );
    let rot = parseRotation(openRoot.style.transform);
    closeTo(rot.pitch, 13, "open default pitch");
    closeTo(rot.yaw, 0, "open default yaw");

    setControl(host, "Rotate", "55");
    setControl(host, "Tilt", "-30");
    setControl(host, "Spread", "2");
    openRoot = await waitFor(() =>
      host.querySelector<HTMLElement>(
        "[data-view=open] [data-side=left][data-page='2']",
      )?.parentElement ?? undefined
    );
    rot = parseRotation(openRoot.style.transform);
    closeTo(rot.yaw, 55, "open Spread keeps yaw");
    closeTo(rot.pitch, -30, "open Spread keeps pitch");

    setControl(host, "Opening angle", "75");
    rot = parseRotation(openRoot.style.transform);
    closeTo(rot.yaw, 55, "open Opening angle keeps yaw");
    closeTo(rot.pitch, -30, "open Opening angle keeps pitch");

    setControl(host, "Binding", "right");
    openRoot = await waitFor(() =>
      host.querySelector<HTMLElement>(
        "[data-view=open] [data-side=left][data-page='3']",
      )?.parentElement ?? undefined
    );
    rot = parseRotation(openRoot.style.transform);
    closeTo(rot.yaw, 55, "open Binding keeps yaw");
    closeTo(rot.pitch, -30, "open Binding keeps pitch");

    // Flat views hide sliders and ignore drag
    for (const flat of ["cover", "spread"] as const) {
      setControl(host, "View", flat);
      const flatRoot = await waitFor(() =>
        host.querySelector<HTMLElement>(`[data-view=${flat}]`) ?? undefined
      );
      check(
        findControl(host, "Rotate").closest("label")?.hidden === true,
        `${flat}: Rotate hidden`,
      );
      check(
        findControl(host, "Tilt").closest("label")?.hidden === true,
        `${flat}: Tilt hidden`,
      );
      const before = flatRoot.style.transform;
      check(!/rotate[XY]/.test(before), `${flat}: no rotateX/rotateY`);
      dragScene(scene, 50, 50, 80, 40);
      check(
        flatRoot.style.transform === before,
        `${flat}: drag does not change transform`,
      );
    }

    // Switching back to closed resets to default angle (right binding -> +35)
    setControl(host, "View", "closed");
    const closedRoot = await waitFor(() =>
      host.querySelector<HTMLElement>("[data-view=closed]") ?? undefined
    );
    rot = parseRotation(closedRoot.style.transform);
    closeTo(rot.pitch, -16, "closed reset pitch");
    closeTo(rot.yaw, 35, "closed reset yaw (right binding)");
  } finally {
    preview.close();
    cover.close();
    body.close();
    host.remove();
  }
}

async function adr0130_i3_close_removes_listeners_and_viewer_releases_handles(
  wasm: BookPdfExports,
) {
  const body = openBookPreviewPdf(wasm, fixture(false), 72);
  const cover = openBookPreviewPdf(wasm, fixture(true), 72);
  const host = document.createElement("main");
  host.style.width = "720px";
  document.body.append(host);
  const preview = mountBookPreview(host, {
    pages: body.pages,
    cover: cover.pages[0],
    binding: "left",
    spineMm: 5 * 25.4 / 72,
  });
  try {
    await preview.ready;
    const root = await waitFor(() =>
      host.querySelector<HTMLElement>("[data-view=closed]") ?? undefined
    );
    const scene = host.querySelector<HTMLElement>("[role=region]");
    check(scene, "scene region");
    const transformBefore = root.style.transform;
    const hostChildrenBefore = host.childElementCount;
    check(hostChildrenBefore === 1, "mounted");

    preview.close();
    check(host.childElementCount === 0, "unmounted on close");

    dragScene(scene, 100, 100, 90, -40);
    check(
      root.style.transform === transformBefore,
      "I3: closed preview ignores pointer events",
    );
    check(host.childElementCount === 0, "I3: DOM unchanged after close");
  } finally {
    preview.close();
    cover.close();
    body.close();
    host.remove();
  }
}

async function adr0130_i4_rotation_and_opening_avoid_canvas_recreation(
  wasm: BookPdfExports,
) {
  const body = openBookPreviewPdf(wasm, fixture(false), 72);
  const cover = openBookPreviewPdf(wasm, fixture(true), 72);
  let imageCalls = 0;
  const spyPages = body.pages.map((p) => ({
    geometry: p.geometry,
    image: (stock?: Parameters<typeof p.image>[0]) => {
      imageCalls++;
      return p.image(stock);
    },
  }));
  const origCover = cover.pages[0];
  const spyCover = {
    geometry: origCover.geometry,
    image: (stock?: Parameters<typeof origCover.image>[0]) => {
      imageCalls++;
      return origCover.image(stock);
    },
  };
  const host = document.createElement("main");
  host.style.width = "720px";
  document.body.append(host);
  const preview = mountBookPreview(host, {
    pages: spyPages,
    cover: spyCover,
    binding: "left",
    spineMm: 5 * 25.4 / 72,
  });
  try {
    await preview.ready;
    await waitFor(() =>
      host.querySelector<HTMLElement>("[data-view=closed]") ?? undefined
    );
    const scene = host.querySelector<HTMLElement>("[role=region]");
    check(scene, "scene region");
    const closedCanvases = Array.from(scene.querySelectorAll("canvas"));
    check(closedCanvases.length > 0, "closed canvases rendered");
    const callsAfterClosed = imageCalls;

    setControl(host, "Rotate", "15");
    setControl(host, "Tilt", "-10");
    dragScene(scene, 50, 50, 40, -20);
    const closedCanvasesAfter = Array.from(scene.querySelectorAll("canvas"));
    check(
      closedCanvasesAfter.length === closedCanvases.length &&
        closedCanvasesAfter.every((c, i) => c === closedCanvases[i]),
      "I4: closed rotation keeps same canvas elements",
    );
    check(
      imageCalls === callsAfterClosed,
      "I4: closed rotation does not call image()",
    );

    setControl(host, "View", "open");
    setControl(host, "Spread", "2");
    await waitFor(() =>
      host.querySelector<HTMLElement>(
        "[data-view=open] [data-side=left][data-page='2'] canvas",
      ) ?? undefined
    );
    const openCanvases = Array.from(scene.querySelectorAll("canvas"));
    check(openCanvases.length > 0, "open canvases rendered");
    const callsAfterOpen = imageCalls;

    setControl(host, "Rotate", "25");
    setControl(host, "Tilt", "5");
    dragScene(scene, 50, 50, -30, 15);
    setControl(host, "Opening angle", "95");
    setControl(host, "Opening angle", "120");
    const openCanvasesAfter = Array.from(scene.querySelectorAll("canvas"));
    check(
      openCanvasesAfter.length === openCanvases.length &&
        openCanvasesAfter.every((c, i) => c === openCanvases[i]),
      "I4: open rotation and opening angle keep same canvas elements",
    );
    check(
      imageCalls === callsAfterOpen,
      "I4: open rotation and opening angle do not call image()",
    );
  } finally {
    preview.close();
    cover.close();
    body.close();
    host.remove();
  }
}
