/// <reference lib="dom" />
import { createReliefRenderer } from "./relief-gl.ts";
import type { ProofExports } from "./proof.ts";

export type ReliefPage = Readonly<{
  width: number;
  height: number;
  dpi: number;
  maxUm: number;
  samples: Uint16Array;
  varnish?: Uint16Array;
  /** Confirmed display pixels in page order, if the caller supplies them. */
  rgba?: Uint8Array;
  /** The CPU's TAC states in page order: 0 within, 1 above, 2 invalid. */
  tac?: Uint8Array;
}>;

export type ReliefTile = Readonly<{
  x: number;
  y: number;
  width: number;
  height: number;
  indices: Uint32Array;
}>;

type Projection = "front" | "oblique" | "custom";
type DeviceState = "ready" | "unavailable" | "context-lost" | "closed";
type Vector = readonly [number, number, number];

export type ReliefState = Readonly<{
  status: DeviceState;
  reason?: string;
  projection: Projection;
  heightMultiplier: number;
  actualProportions: boolean;
  zoom: number;
}>;

/** Matches the CPU preview's one-pixel halo, page coordinates and diagonals. */
export function buildReliefTiles(
  width: number,
  height: number,
  limit: number,
): ReliefTile[] {
  if (
    ![width, height, limit].every((value) =>
      Number.isSafeInteger(value) && value > 0
    )
  ) {
    throw new Error("Relief tile dimensions must be positive integers.");
  }
  const side = width <= limit && height <= limit ? limit : limit - 2;
  if (side <= 0) {
    throw new Error("WebGL2 cannot hold a relief tile and its halo.");
  }
  const tiles: ReliefTile[] = [];
  const indexCache = new Map<string, Uint32Array>();
  const points = width === 1 || height === 1;
  for (let row = 0; row < height; row += side) {
    const bottom = Math.min(row + side, height);
    const top = Math.max(row - 1, 0);
    const tileHeight = Math.min(bottom + 1, height) - top;
    for (let column = 0; column < width; column += side) {
      const right = Math.min(column + side, width);
      const left = Math.max(column - 1, 0);
      const tileWidth = Math.min(right + 1, width) - left;
      const startX = column - left;
      const startY = row - top;
      const endX = Math.min(right, width - (points ? 0 : 1)) - left;
      const endY = Math.min(bottom, height - (points ? 0 : 1)) - top;
      const key = [tileWidth, startX, startY, endX, endY].join(",");
      let indices = indexCache.get(key);
      if (!indices) {
        indices = new Uint32Array(
          (endX - startX) * (endY - startY) * (points ? 1 : 6),
        );
        let next = 0;
        for (let y = startY; y < endY; y++) {
          for (let x = startX; x < endX; x++) {
            const tl = y * tileWidth + x;
            if (points) {
              indices[next++] = tl;
            } else {
              const bl = tl + tileWidth;
              indices[next++] = tl;
              indices[next++] = tl + 1;
              indices[next++] = bl + 1;
              indices[next++] = tl;
              indices[next++] = bl + 1;
              indices[next++] = bl;
            }
          }
        }
        indexCache.set(key, indices);
      }
      tiles.push({
        x: left,
        y: top,
        width: tileWidth,
        height: tileHeight,
        indices,
      });
    }
  }
  return tiles;
}

/** Copies height and optional varnish from an already-separated proof page.
 * Plate names are the lowercase hexadecimal byte names in the proof manifest.
 */
export function readProofRelief(
  wasm: ProofExports,
  doc: number,
  heightPlate: string,
  maxUm: number,
  varnishPlate?: string,
): ReliefPage {
  const ptr = wasm.shem_proof_manifest_ptr(doc);
  const len = wasm.shem_proof_manifest_len(doc);
  if (!ptr || !len) {
    throw new Error("Prepare the proof page before reading relief.");
  }
  const metadata = JSON.parse(
    new TextDecoder().decode(new Uint8Array(wasm.memory.buffer, ptr, len)),
  ) as { width: number; height: number; dpi: number; plates: string[] };
  const plane = (name: string) => {
    const index = metadata.plates.indexOf(name);
    const ptr = index < 0 ? 0 : wasm.shem_proof_plane_ptr(doc, index);
    if (!ptr) throw new Error("The requested relief plate is missing.");
    return new Uint16Array(
      wasm.memory.buffer,
      ptr,
      metadata.width * metadata.height,
    ).slice();
  };
  return {
    width: metadata.width,
    height: metadata.height,
    dpi: metadata.dpi,
    maxUm,
    samples: plane(heightPlate),
    varnish: varnishPlate === undefined ? undefined : plane(varnishPlate),
  };
}

function validate(page: ReliefPage): void {
  const size = page.width * page.height;
  if (
    ![page.width, page.height, page.dpi, size].every((n) =>
      Number.isSafeInteger(n) && n > 0
    ) ||
    !Number.isSafeInteger(page.maxUm) || page.maxUm <= 0 ||
    page.samples.length !== size ||
    (page.varnish !== undefined && page.varnish.length !== size) ||
    (page.rgba !== undefined && page.rgba.length !== size * 4) ||
    (page.tac !== undefined && page.tac.length !== size)
  ) {
    throw new Error("The relief page has invalid dimensions or samples.");
  }
}

/** Displays the relief on its own Canvas. It never prepares a PDF or changes
 * a proof generation. The status callback supplies the scale and GPU status
 * for the caller's display, including after loss and restoration.
 */
export function prepareReliefCanvas(
  canvas: HTMLCanvasElement,
  page: ReliefPage,
  options: {
    maxTileSide?: number;
    onState?: (state: ReliefState) => void;
  } = {},
) {
  validate(page);
  const source: ReliefPage = {
    ...page,
    samples: page.samples.slice(),
    varnish: page.varnish?.slice(),
    tac: page.tac?.slice(),
    rgba: undefined,
  };
  let rgba = page.rgba?.slice();
  let render: ReturnType<typeof createReliefRenderer> | undefined;
  let status: DeviceState = "unavailable";
  let reason: string | undefined;
  let projection: Projection = "front";
  let pitch = 0;
  let yaw = 0;
  let zoom = 1;
  let heightMultiplier = 1;
  let light: Vector = [-0.36, 0.48, 0.8];
  let pointer: { id: number; x: number; y: number } | undefined;
  const state = (): ReliefState => ({
    status,
    reason,
    projection,
    heightMultiplier,
    actualProportions: heightMultiplier === 1,
    zoom,
  });
  const report = () => options.onState?.(state());

  function draw(): boolean {
    if (!render || status !== "ready") return false;
    return render.draw({ pitch, yaw, zoom, heightMultiplier, light });
  }

  function update(): void {
    draw();
    report();
  }

  function start() {
    try {
      const gl = canvas.getContext("webgl2", {
        alpha: false,
        depth: true,
        antialias: false,
        preserveDrawingBuffer: true,
      });
      if (!gl || gl.isContextLost() || !gl.getContextAttributes()?.depth) {
        throw new Error("WebGL2 with a depth buffer is unavailable.");
      }
      const limit = Math.min(
        gl.getParameter(gl.MAX_TEXTURE_SIZE) as number,
        options.maxTileSide ?? 1024,
      );
      render = createReliefRenderer(
        gl,
        source,
        buildReliefTiles(page.width, page.height, limit),
      );
      render.setComposite(rgba);
      status = "ready";
      reason = undefined;
      if (gl.drawingBufferWidth && gl.drawingBufferHeight && !draw()) {
        throw new Error("WebGL2 could not draw the relief.");
      }
    } catch (error) {
      render?.close();
      render = undefined;
      status = "unavailable";
      reason = error instanceof Error ? error.message : String(error);
    }
    report();
  }

  const down = (event: PointerEvent) => {
    if (event.button !== 0 || pointer || status !== "ready") return;
    pointer = { id: event.pointerId, x: event.clientX, y: event.clientY };
    if (event.isTrusted) canvas.setPointerCapture(event.pointerId);
  };
  const move = (event: PointerEvent) => {
    if (!pointer || event.pointerId !== pointer.id) return;
    yaw = (yaw + (event.clientX - pointer.x) * 0.01) % (2 * Math.PI);
    pitch = Math.max(
      -Math.PI * 0.49,
      Math.min(Math.PI * 0.49, pitch + (event.clientY - pointer.y) * 0.01),
    );
    pointer = { id: event.pointerId, x: event.clientX, y: event.clientY };
    projection = "custom";
    update();
  };
  const up = (event: PointerEvent) => {
    if (event.pointerId === pointer?.id) pointer = undefined;
  };
  const wheel = (event: WheelEvent) => {
    if (status !== "ready") return;
    event.preventDefault();
    const unit = event.deltaMode === 1
      ? 16
      : event.deltaMode === 2
      ? canvas.height
      : 1;
    zoom = Math.min(
      64,
      Math.max(0.125, zoom * Math.exp(-event.deltaY * unit * 0.002)),
    );
    update();
  };
  const lost = (event: Event) => {
    event.preventDefault();
    render = undefined;
    pointer = undefined;
    status = "context-lost";
    reason = "The WebGL2 relief context was lost.";
    report();
  };
  const restore = () => start();
  const listeners = {
    pointerdown: down,
    pointermove: move,
    pointerup: up,
    pointercancel: up,
    lostpointercapture: up,
    wheel,
    webglcontextlost: lost,
    webglcontextrestored: restore,
  };
  for (const [name, listener] of Object.entries(listeners)) {
    canvas.addEventListener(
      name,
      listener as EventListener,
      name === "wheel" ? { passive: false } : undefined,
    );
  }
  start();

  return {
    state,
    draw,
    setProjection(next: "front" | "oblique") {
      projection = next;
      [pitch, yaw] = next === "front" ? [0, 0] : [Math.PI / 5, -Math.PI / 9];
      update();
    },
    setHeightMultiplier(next: number) {
      if (
        !(next > 0) ||
        !Number.isFinite(Math.fround(next * page.maxUm / (25400 / page.dpi)))
      ) {
        throw new Error(
          "The height multiplier must be positive and representable.",
        );
      }
      heightMultiplier = next;
      update();
    },
    setLight(next: Vector) {
      const length = Math.hypot(...next);
      if (!Number.isFinite(length) || length === 0) {
        throw new Error("The light direction must be finite and nonzero.");
      }
      light = [next[0] / length, next[1] / length, next[2] / length];
      update();
    },
    setComposite(next?: Uint8Array) {
      if (next && next.length !== page.width * page.height * 4) {
        throw new Error("The composite must cover the page.");
      }
      rgba = next?.slice();
      render?.setComposite(rgba);
      update();
    },
    close() {
      if (status === "closed") return;
      for (const [key, listener] of Object.entries(listeners)) {
        canvas.removeEventListener(key, listener as EventListener);
      }
      render?.close();
      render = undefined;
      pointer = undefined;
      status = "closed";
      reason = undefined;
      report();
    },
  };
}
