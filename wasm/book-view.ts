/// <reference lib="dom" />
import {
  type Binding,
  type BookLayoutInput,
  type BookPageFrame,
  type CoverPanel,
  layoutBookPreview,
  type SpreadPage,
} from "./book.ts";
import type { PreviewPage } from "./book-pdf.ts";
import type { PaperStock } from "./paper.ts";

export type BookViewProfileEntry = Readonly<{
  generation: number;
  view: "closed" | "open" | "cover" | "spread";
  domDrawMs: number;
  totalMs: number;
}>;

export type BookViewProfile = Readonly<{
  entries: readonly BookViewProfileEntry[];
  totalDomDrawMs: number;
}>;

export type BookPreviewInput = Omit<BookLayoutInput, "pages" | "cover"> & {
  pages: readonly PreviewPage[];
  cover?: PreviewPage;
  profile?: boolean;
};
type View = "closed" | "open" | "cover" | "spread";
type RotationState = Readonly<{
  yaw: number;
  pitch: number;
}>;
type DragState = Readonly<{
  pointerId: number;
  startX: number;
  startY: number;
  startYaw: number;
  startPitch: number;
}>;
type RectMm = { x: number; y: number; width: number; height: number };

function clamp(value: number, min: number, max: number): number {
  if (!Number.isFinite(value)) return min;
  return Math.min(max, Math.max(min, value));
}

function defaultRotation(view: View, binding: Binding): RotationState {
  if (view === "closed") {
    return { yaw: binding === "left" ? -35 : 35, pitch: -16 };
  }
  if (view === "open") {
    return { yaw: 0, pitch: 13 };
  }
  return { yaw: 0, pitch: 0 };
}

function rotationTransform(rotation: RotationState): string {
  return `rotateX(${rotation.pitch}deg) rotateY(${rotation.yaw}deg)`;
}

function div(style: Partial<CSSStyleDeclaration> = {}): HTMLDivElement {
  const node = document.createElement("div");
  Object.assign(node.style, style);
  return node;
}

function labeled(text: string, control: HTMLElement): HTMLLabelElement {
  const label = document.createElement("label");
  label.append(text, " ", control);
  return label;
}

function range(min: number, max: number, value: number): HTMLInputElement {
  const control = document.createElement("input");
  control.type = "range";
  control.min = String(min);
  control.max = String(max);
  control.value = String(value);
  return control;
}

function surface(width: number, height: number, label?: string) {
  const node = div({
    position: "absolute",
    top: "0",
    left: "0",
    width: `${width}px`,
    height: `${height}px`,
    transformOrigin: "center center",
    overflow: "hidden",
    background: "#faf8f1",
    boxShadow: "inset 0 0 0 1px #958e7c",
  });
  if (label) node.setAttribute("aria-label", label);
  return node;
}

function nameFace(face: HTMLElement, text: string) {
  const label = div({
    position: "absolute",
    inset: "40% 0 auto",
    textAlign: "center",
    color: "#50493c",
  });
  label.textContent = text;
  face.append(label);
}

function guide(
  parent: HTMLElement,
  x: number,
  width: number,
  style: "band" | "line",
) {
  const mark = div({
    position: "absolute",
    top: "0",
    bottom: "0",
    left: `${x}px`,
    width: `${width}px`,
    pointerEvents: "none",
    background: style === "line" ? "#a61f26" : "#cb44365c",
    borderLeft: "1px solid #a61f26",
    boxSizing: "border-box",
  });
  mark.dataset.guide = style;
  parent.append(mark);
}

function paint(
  face: HTMLElement,
  rendered: CanvasImageSource,
  frame: BookPageFrame,
  artwork: RectMm,
  region: RectMm,
  scale: number,
) {
  const x = Math.max(artwork.x, region.x);
  const y = Math.max(artwork.y, region.y);
  const width = Math.min(artwork.x + artwork.width, region.x + region.width) -
    x;
  const height =
    Math.min(artwork.y + artwork.height, region.y + region.height) - y;
  if (!(width > 0 && height > 0)) return;
  const { image } = frame;
  const mmToX = image.width / artwork.width;
  const mmToY = image.height / artwork.height;
  const bitmap = document.createElement("canvas");
  Object.assign(bitmap.style, {
    position: "absolute",
    left: `${(x - region.x) * scale}px`,
    top: `${(y - region.y) * scale}px`,
    width: `${width * scale}px`,
    height: `${height * scale}px`,
  });
  bitmap.width = Math.max(1, Math.ceil(width * scale * 2));
  bitmap.height = Math.max(1, Math.ceil(height * scale * 2));
  const context = bitmap.getContext("2d");
  if (!context) throw new Error("Canvas is unavailable.");
  context.drawImage(
    rendered,
    image.x + (x - artwork.x) * mmToX,
    image.y + (y - artwork.y) * mmToY,
    width * mmToX,
    height * mmToY,
    0,
    0,
    bitmap.width,
    bitmap.height,
  );
  face.append(bitmap);
}

const faceName = { front: "Front cover", back: "Back cover", spine: "Spine" };
const thicknessSource = {
  measured: "measured",
  manufacturer: "specified by manufacturer",
  "estimated-from-bulk": "estimated from bulk",
  "estimated-default-bulk": "estimated from basis weight",
  unset: "unset",
};

/** Mount a recoverable, display-only view. The caller keeps ownership of PDFs. */
export function mountBookPreview(host: HTMLElement, input: BookPreviewInput) {
  const settings = {
    ...input,
    pages: input.pages.map(({ geometry }) => geometry),
    cover: input.cover?.geometry,
  };
  let binding: Binding = input.binding;
  let layout = layoutBookPreview(settings);
  const profileEntries: BookViewProfileEntry[] | undefined =
    input.profile === true ? [] : undefined;
  const book = div({ display: "grid", gap: "8px" });
  const controls = div({
    display: "flex",
    alignItems: "center",
    flexWrap: "wrap",
    gap: "8px 14px",
  });
  const selector = document.createElement("select");
  for (
    const [value, text] of [
      ["closed", "Closed book"],
      ["open", "Open book"],
      ["cover", "Flat cover"],
      ["spread", "Flat spread"],
    ]
  ) {
    selector.add(new Option(text, value));
  }
  const direction = document.createElement("select");
  direction.add(new Option("Left binding", "left"));
  direction.add(new Option("Right binding", "right"));
  direction.value = binding;
  const yaw = range(-180, 180, input.binding === "left" ? -35 : 35);
  yaw.step = "any";
  const pitch = range(-85, 85, -16);
  pitch.step = "any";
  const angle = range(0, 180, layout.openingDegrees);
  angle.step = "any";
  const spread = range(1, layout.spreads.length, 1);
  const guides = document.createElement("input");
  guides.type = "checkbox";
  guides.checked = true;
  const scene = div({
    position: "relative",
    perspective: "950px",
    overflow: "hidden",
    height: "380px",
    background: "#e9e6df",
    userSelect: "none",
    touchAction: "none",
  });
  scene.setAttribute("role", "region");
  scene.setAttribute("aria-label", "Book preview");
  const status = div({ fontVariantNumeric: "tabular-nums" });
  status.setAttribute("role", "status");
  const viewLabel = labeled("View", selector);
  const yawLabel = labeled("Rotate", yaw);
  const pitchLabel = labeled("Tilt", pitch);
  const angleLabel = labeled("Opening angle", angle);
  const turnLabel = labeled("Spread", spread);
  const guidesLabel = labeled("Guides", guides);
  controls.append(
    viewLabel,
    labeled("Binding", direction),
    yawLabel,
    pitchLabel,
    angleLabel,
    turnLabel,
    guidesLabel,
  );
  book.append(controls, scene, status);
  host.append(book);

  const { widthMm: w, heightMm: h } = layout;
  const cache = new Map<number | "cover", Promise<CanvasImageSource>>();
  let generation = 0;
  let closed = false;
  let currentView: View = "closed";
  let rotation: RotationState = defaultRotation("closed", binding);
  let drag: DragState | null = null;
  let activeFrame: HTMLElement | null = null;
  let openFaces: { left?: HTMLElement; right?: HTMLElement } | null = null;
  let rafId: number | null = null;

  function picture(
    key: number | "cover",
    page: PreviewPage,
    stock?: PaperStock,
  ): Promise<CanvasImageSource> {
    let pending = cache.get(key);
    if (pending) {
      cache.delete(key);
    } else {
      pending = Promise.resolve().then(() => page.image(stock));
      pending.catch(() => {
        if (cache.get(key) === pending) cache.delete(key);
      });
    }
    cache.set(key, pending);
    if (cache.size > 16) {
      const oldest = cache.keys().next().value;
      if (oldest !== undefined) cache.delete(oldest);
    }
    return pending;
  }

  function bodyImage(item: SpreadPage | null) {
    if (!item || item.blank) return undefined;
    return picture(item.index, input.pages[item.index], input.bodyPaper);
  }

  function describe(view: View, index: number): string {
    const mm = (n: number) =>
      `${n.toLocaleString(undefined, { maximumFractionDigits: 3 })} mm`;
    const { bodyThicknessMm, spineMm, coverDifferenceMm, coverFrame } = layout;
    const values = [
      bodyThicknessMm === null
        ? "Body thickness unset"
        : `Body ${mm(bodyThicknessMm)} (${
          thicknessSource[layout.bodyThicknessSource]
        })`,
      spineMm === null
        ? "Spine width unset"
        : `Spine ${mm(spineMm)} (${
          layout.spineSource === "specified" ? "specified" : "estimated"
        })`,
    ];
    if ((view === "closed" || view === "cover") && coverFrame) {
      values.push(`Cover ${coverFrame.boxSource}`);
      if (
        coverDifferenceMm &&
        (coverDifferenceMm.width || coverDifferenceMm.height)
      ) {
        values.push(
          `Cover size difference ${mm(coverDifferenceMm.width)} × ${
            mm(coverDifferenceMm.height)
          }`,
        );
      }
    }
    if (view === "open" || view === "spread") {
      const sides = layout.spreads[index];
      const pageName = (entry: SpreadPage | null) =>
        !entry
          ? "absent"
          : entry.blank
          ? "blank"
          : `page ${entry.page} (${layout.frames[entry.index].boxSource})`;
      values.push(
        `Left ${pageName(sides.left)}, right ${pageName(sides.right)}`,
      );
      if (view === "open") values.push(`Opening ${angle.value}°`);
    }
    return values.join(" · ");
  }

  function layers(width: number, height: number, transform: string) {
    return div({
      position: "absolute",
      top: "50%",
      left: "50%",
      width: `${width}px`,
      height: `${height}px`,
      transformStyle: "preserve-3d",
      transform: `translate(-50%, -50%) ${transform}`,
    });
  }

  function closedBook(scale: number, rendered: CanvasImageSource | undefined) {
    const sw = layout.spineMm ?? 0;
    const body = layout.bodyThicknessMm ?? sw;
    const skin = layout.coverThicknessMm ?? 0;
    const full = (body || sw) + 2 * skin;
    const book3d = layers(
      w * scale,
      h * scale,
      rotationTransform(rotation),
    );
    book3d.style.willChange = "transform";
    const spineOnLeft = binding === "left";
    const frame = layout.coverFrame;
    const art = layout.coverArtwork;
    let panels = layout.coverPanels;
    if (!panels) {
      panels = [
        { role: spineOnLeft ? "back" : "front", widthMm: w, xMm: 0 },
        { role: spineOnLeft ? "front" : "back", widthMm: w, xMm: w },
      ];
    }

    const artwork = (face: HTMLElement, panel: CoverPanel) => {
      if (rendered && frame && art && layout.coverPanels) {
        paint(
          face,
          rendered,
          frame,
          { x: art.xMm, y: art.yMm, width: art.widthMm, height: art.heightMm },
          { x: panel.xMm, y: 0, width: panel.widthMm, height: h },
          scale,
        );
      } else {
        nameFace(face, faceName[panel.role]);
      }
    };
    for (const panel of panels) {
      const face = surface(
        panel.widthMm * scale,
        h * scale,
        faceName[panel.role],
      );
      face.dataset.face = panel.role;
      face.style.backfaceVisibility = "hidden";
      if (panel.role === "spine") {
        const side = spineOnLeft ? 0 : w * scale;
        face.style.left = `${side - panel.widthMm * scale / 2}px`;
        face.style.transform = `rotateY(${spineOnLeft ? -90 : 90}deg)`;
      } else {
        const z = (panel.role === "back" ? -full : full) * scale / 2;
        face.style.transform = panel.role === "back"
          ? `translateZ(${z}px) rotateY(180deg)`
          : `translateZ(${z}px)`;
      }
      artwork(face, panel);
      book3d.append(face);
    }

    const foreEdge = surface(body * scale, h * scale, "Fore edge");
    foreEdge.style.left = `${
      (spineOnLeft ? w : 0) * scale - body * scale / 2
    }px`;
    foreEdge.style.transform = `rotateY(${spineOnLeft ? 90 : -90}deg)`;
    foreEdge.style.background =
      "repeating-linear-gradient(90deg,#fffdf5 0 2px,#d8d1be 2px 3px)";
    book3d.append(foreEdge);
    for (const side of [-1, 1]) {
      const edge = surface(
        w * scale,
        body * scale,
        side === -1 ? "Head" : "Tail",
      );
      edge.style.top = `${(side === -1 ? 0 : h) * scale - body * scale / 2}px`;
      edge.style.transform = `rotateX(${side === -1 ? 90 : -90}deg)`;
      edge.style.background =
        "repeating-linear-gradient(0deg,#fffdf5 0 2px,#d8d1be 2px 3px)";
      book3d.append(edge);
    }
    if (skin > 0) {
      for (const side of [-1, 1]) {
        const edge = surface(skin * scale, h * scale, "Cover edge");
        edge.style.left = `${
          (spineOnLeft ? w : 0) * scale - skin * scale / 2
        }px`;
        edge.style.transform = `translateZ(${
          side * (body + skin) * scale / 2
        }px) rotateY(${spineOnLeft ? 90 : -90}deg)`;
        edge.style.background = "#bdb5a1";
        book3d.append(edge);
      }
    }
    return book3d;
  }

  function flatCover(scale: number, rendered: CanvasImageSource | undefined) {
    const frame = layout.coverFrame;
    const art = layout.coverArtwork;
    const planWidth = layout.coverWidthMm ?? frame?.widthMm ?? (2 * w);
    const originX = Math.min(0, art?.xMm ?? 0);
    const originY = Math.min(0, art?.yMm ?? 0);
    const endX = Math.max(planWidth, (art?.xMm ?? 0) + (art?.widthMm ?? 0));
    const endY = Math.max(h, (art?.yMm ?? 0) + (art?.heightMm ?? 0));
    const strip = layers(
      (endX - originX) * scale,
      (endY - originY) * scale,
      "",
    );
    const plane = surface((endX - originX) * scale, (endY - originY) * scale);
    if (rendered && frame && art) {
      paint(
        plane,
        rendered,
        frame,
        { x: art.xMm, y: art.yMm, width: art.widthMm, height: art.heightMm },
        {
          x: originX,
          y: originY,
          width: endX - originX,
          height: endY - originY,
        },
        scale,
      );
    }
    const panels = div({
      position: "absolute",
      left: `${-originX * scale}px`,
      top: `${-originY * scale}px`,
      width: `${planWidth * scale}px`,
      height: `${h * scale}px`,
      pointerEvents: "none",
    });
    if (guides.checked && layout.coverPanels) {
      panels.style.outline = "1px solid #a61f26";
      for (const panel of layout.coverPanels) {
        if (panel.xMm > 0) guide(panels, panel.xMm * scale, 1, "line");
        const label = div({
          position: "absolute",
          left: `${panel.xMm * scale}px`,
          width: `${panel.widthMm * scale}px`,
          bottom: "-1.4em",
          textAlign: "center",
          whiteSpace: "nowrap",
          fontSize: "0.75em",
        });
        label.textContent = faceName[panel.role];
        panels.append(label);
      }
    }
    plane.style.overflow = "visible";
    plane.append(panels);
    strip.append(plane);
    return strip;
  }

  function spreadView(
    scale: number,
    view: "open" | "spread",
    spreadIndex: number,
    left: CanvasImageSource | undefined,
    right: CanvasImageSource | undefined,
  ): {
    frame: HTMLDivElement;
    faces: { left?: HTMLElement; right?: HTMLElement } | null;
  } {
    const open = view === "open";
    const bookOpen = layers(
      2 * w * scale,
      h * scale,
      open ? rotationTransform(rotation) : "",
    );
    if (open) bookOpen.style.willChange = "transform";
    const faces: { left?: HTMLElement; right?: HTMLElement } = {};
    const slant = (180 - angle.valueAsNumber) / 2;
    for (
      const [side, rendered] of [["left", left], ["right", right]] as const
    ) {
      const item = layout.spreads[spreadIndex][side];
      if (!item) continue;
      const face = surface(
        w * scale,
        h * scale,
        item.blank ? "Blank" : `Page ${item.page}`,
      );
      face.dataset.page = item.blank ? "blank" : String(item.page);
      face.dataset.side = side;
      const onLeft = side === "left";
      face.style.left = onLeft ? "0" : `${w * scale}px`;
      face.style.transformOrigin = onLeft ? "right center" : "left center";
      if (open) {
        face.style.willChange = "transform";
        face.style.transform = `rotateY(${onLeft ? slant : -slant}deg)`;
        faces[side] = face;
      }
      if (rendered) {
        const rect = { x: 0, y: 0, width: w, height: h };
        paint(face, rendered, layout.frames[item.index], rect, rect, scale);
      }
      const inner = item.gutterEdge === "right";
      const band = (item.gutterMm ?? 0) * scale;
      if (guides.checked) {
        if (band > 0) guide(face, inner ? w * scale - band : 0, band, "band");
        guide(face, inner ? w * scale - 1 : 0, 1, "line");
      }
      bookOpen.append(face);
    }
    return { frame: bookOpen, faces: open ? faces : null };
  }

  function applyRotation(nextYaw: number, nextPitch: number) {
    rotation = {
      yaw: clamp(nextYaw, -180, 180),
      pitch: clamp(nextPitch, -85, 85),
    };
    yaw.value = String(rotation.yaw);
    pitch.value = String(rotation.pitch);
    if (activeFrame && (currentView === "closed" || currentView === "open")) {
      activeFrame.style.transform = `translate(-50%, -50%) ${
        rotationTransform(rotation)
      }`;
    }
  }

  async function draw() {
    const totalStart = profileEntries ? performance.now() : 0;
    const current = ++generation;
    const view = selector.value as View;
    if (view !== currentView) {
      currentView = view;
      drag = null;
      if (view === "closed" || view === "open") {
        rotation = defaultRotation(view, direction.value as Binding);
        yaw.value = String(rotation.yaw);
        pitch.value = String(rotation.pitch);
      }
    }
    const index = spread.valueAsNumber - 1;
    const isFlat = view === "cover" || view === "spread";
    yawLabel.hidden = isFlat;
    pitchLabel.hidden = isFlat;
    angleLabel.hidden = view !== "open";
    turnLabel.hidden = view === "closed" || view === "cover";
    guidesLabel.hidden = view === "closed";
    try {
      const nextBinding = direction.value as Binding;
      if (nextBinding !== binding) {
        layout = layoutBookPreview({ ...settings, binding: nextBinding });
        binding = nextBinding;
      }
      const cover = view === "closed" || view === "cover";
      const pair = layout.spreads[index];
      const [art, left, right] = await Promise.all([
        cover && input.cover
          ? picture("cover", input.cover, input.coverPaper)
          : undefined,
        cover ? undefined : bodyImage(pair.left),
        cover ? undefined : bodyImage(pair.right),
      ]);
      if (closed || current !== generation) return;
      const domStart = profileEntries ? performance.now() : 0;
      const height = Math.max(h, layout.coverFrame?.heightMm ?? 0);
      const width = Math.max(
        layout.coverWidthMm ?? 2 * w,
        layout.coverFrame?.widthMm ?? 0,
      );
      const scale = Math.max(
        Number.EPSILON,
        Math.min(Math.max(1, scene.clientWidth - 32) / width, 300 / height),
      );
      let frame: HTMLDivElement;
      let nextOpenFaces: { left?: HTMLElement; right?: HTMLElement } | null =
        null;
      if (view === "closed") {
        frame = closedBook(scale, art);
      } else if (view === "cover") {
        frame = flatCover(scale, art);
      } else {
        const built = spreadView(scale, view, index, left, right);
        frame = built.frame;
        nextOpenFaces = built.faces;
      }
      frame.dataset.view = view;
      activeFrame = frame;
      openFaces = nextOpenFaces;
      scene.replaceChildren(frame);
      status.textContent = describe(view, index);
      if (profileEntries) {
        const now = performance.now();
        profileEntries.push({
          generation: current,
          view,
          domDrawMs: now - domStart,
          totalMs: now - totalStart,
        });
      }
    } catch (error) {
      if (!closed && current === generation) {
        activeFrame = null;
        openFaces = null;
        scene.replaceChildren();
        status.textContent = error instanceof Error
          ? error.message
          : String(error);
      }
    }
  }

  function onControlInput(event: Event) {
    if (closed) return;
    const target = event.target;
    if (target === yaw || target === pitch) {
      if (currentView !== "closed" && currentView !== "open") return;
      const nextYaw = Number.isFinite(yaw.valueAsNumber)
        ? yaw.valueAsNumber
        : Number(yaw.value);
      const nextPitch = Number.isFinite(pitch.valueAsNumber)
        ? pitch.valueAsNumber
        : Number(pitch.value);
      applyRotation(nextYaw, nextPitch);
      return;
    }
    if (
      target === angle &&
      currentView === "open" &&
      openFaces &&
      activeFrame?.dataset.view === "open"
    ) {
      const deg = Number.isFinite(angle.valueAsNumber)
        ? angle.valueAsNumber
        : Number(angle.value);
      const slant = (180 - deg) / 2;
      if (openFaces.left) {
        openFaces.left.style.transform = `rotateY(${slant}deg)`;
      }
      if (openFaces.right) {
        openFaces.right.style.transform = `rotateY(${-slant}deg)`;
      }
      status.textContent = describe("open", spread.valueAsNumber - 1);
      return;
    }
    void draw();
  }

  const win = scene.ownerDocument.defaultView ?? globalThis;

  function onPointerDown(event: PointerEvent) {
    if (closed) return;
    if (currentView !== "closed" && currentView !== "open") return;
    if (!event.isPrimary) return;
    if (event.pointerType === "mouse" && event.button !== 0) return;
    drag = {
      pointerId: event.pointerId,
      startX: event.clientX,
      startY: event.clientY,
      startYaw: rotation.yaw,
      startPitch: rotation.pitch,
    };
    try {
      scene.setPointerCapture(event.pointerId);
    } catch {
      // Synthetic pointer events in tests may not have an active pointer.
    }
  }

  function onPointerMove(event: PointerEvent) {
    if (closed || !drag || event.pointerId !== drag.pointerId) return;
    if (currentView !== "closed" && currentView !== "open") {
      drag = null;
      return;
    }
    const dx = event.clientX - drag.startX;
    const dy = event.clientY - drag.startY;
    applyRotation(drag.startYaw + dx * 0.5, drag.startPitch - dy * 0.5);
  }

  function onPointerEnd(event: PointerEvent) {
    if (!drag || event.pointerId !== drag.pointerId) return;
    drag = null;
    try {
      if (scene.hasPointerCapture?.(event.pointerId)) {
        scene.releasePointerCapture(event.pointerId);
      }
    } catch {
      // Ignore release errors for synthetic pointer events.
    }
  }

  function scheduleDraw() {
    if (closed || rafId !== null) return;
    rafId = requestAnimationFrame(() => {
      rafId = null;
      if (!closed) void draw();
    });
  }

  controls.addEventListener("input", onControlInput);
  scene.addEventListener("pointerdown", onPointerDown);
  win.addEventListener("pointermove", onPointerMove);
  win.addEventListener("pointerup", onPointerEnd);
  win.addEventListener("pointercancel", onPointerEnd);
  const resize = new ResizeObserver(scheduleDraw);
  const ready = draw().then(() => {
    if (!closed) resize.observe(scene);
  });
  return {
    get layout() {
      return layout;
    },
    ready,
    profile(): BookViewProfile | undefined {
      if (!profileEntries) return undefined;
      let totalDomDrawMs = 0;
      for (const entry of profileEntries) {
        totalDomDrawMs += entry.domDrawMs;
      }
      return {
        entries: profileEntries.slice(),
        totalDomDrawMs,
      };
    },
    close() {
      closed = true;
      drag = null;
      activeFrame = null;
      openFaces = null;
      if (rafId !== null) {
        cancelAnimationFrame(rafId);
        rafId = null;
      }
      controls.removeEventListener("input", onControlInput);
      scene.removeEventListener("pointerdown", onPointerDown);
      win.removeEventListener("pointermove", onPointerMove);
      win.removeEventListener("pointerup", onPointerEnd);
      win.removeEventListener("pointercancel", onPointerEnd);
      resize.disconnect();
      cache.clear();
      book.remove();
    },
  };
}
