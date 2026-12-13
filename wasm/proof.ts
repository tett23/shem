/// <reference lib="dom" />
import { prepareApproximation } from "./proof-gpu.ts";

export type ProofExports = {
  memory: WebAssembly.Memory;
  shem_alloc(len: number): number;
  shem_free(ptr: number): void;
  shem_error_ptr(): number;
  shem_error_len(): number;
  shem_proof_approx_prepare(doc: number): number;
  shem_proof_approx_ptr(doc: number): number;
  shem_proof_approx_len(doc: number): number;
  shem_proof_plane_ptr(doc: number, plane: number): number;
  shem_proof_prepare(
    doc: number,
    page: number,
    profile: number,
    length: number,
  ): number;
  shem_proof_manifest_ptr(doc: number): number;
  shem_proof_manifest_len(doc: number): number;
  shem_proof_render(
    doc: number,
    ptr: number,
    len: number,
    flags: number,
    color: number,
  ): number;
  shem_proof_encode(doc: number, generation: number): number;
  shem_proof_bytes_ptr(doc: number, generation: number, png: number): number;
  shem_proof_bytes_len(doc: number, generation: number, png: number): number;
};

type DisplaySpace = "srgb" | "display-p3";

export type ProofSettings = Readonly<{
  visible: readonly boolean[];
  paperWhite: boolean;
  blackInk: boolean;
  displaySpace: DisplaySpace;
}>;

type Manifest = {
  width: number;
  height: number;
  page: number;
  dpi: number;
  pdfSha256: string;
  profileSha256: string;
  plates: string[];
};

const vertexShader = `#version 300 es
void main() {
  vec2 xy = vec2((gl_VertexID << 1) & 2, gl_VertexID & 2);
  gl_Position = vec4(2.0 * xy - 1.0, 0.0, 1.0);
}
`;

const fragmentShader = `#version 300 es
precision highp float;
precision highp sampler2D;
uniform sampler2D frame;
out vec4 pixel;
void main() {
  ivec2 point = ivec2(gl_FragCoord.xy);
  point.y = textureSize(frame, 0).y - 1 - point.y;
  pixel = texelFetch(frame, point, 0);
}
`;

const decoder = new TextDecoder();

function failure(wasm: ProofExports): Error {
  const message = new Uint8Array(
    wasm.memory.buffer,
    wasm.shem_error_ptr(),
    wasm.shem_error_len(),
  );
  return new Error(
    decoder.decode(message) || "The soft-proof operation failed.",
  );
}

function useBytes<T>(
  wasm: ProofExports,
  bytes: Uint8Array,
  run: (ptr: number) => T,
): T {
  const ptr = wasm.shem_alloc(bytes.length);
  if (!ptr) throw failure(wasm);
  try {
    new Uint8Array(wasm.memory.buffer, ptr, bytes.length).set(bytes);
    return run(ptr);
  } finally {
    wasm.shem_free(ptr);
  }
}

function shader(
  gl: WebGL2RenderingContext,
  type: number,
  source: string,
): WebGLShader {
  const shader = gl.createShader(type);
  if (!shader) throw new Error("Unable to allocate a WebGL shader.");
  gl.shaderSource(shader, source);
  gl.compileShader(shader);
  if (!gl.getShaderParameter(shader, gl.COMPILE_STATUS)) {
    const error = gl.getShaderInfoLog(shader);
    gl.deleteShader(shader);
    throw new Error(error || "Unable to compile a WebGL shader.");
  }
  return shader;
}

function program(
  gl: WebGL2RenderingContext,
  fragment = fragmentShader,
): WebGLProgram {
  const program = gl.createProgram();
  if (!program) throw new Error("Unable to allocate a WebGL program.");
  try {
    for (
      const [type, source] of [
        [gl.VERTEX_SHADER, vertexShader],
        [gl.FRAGMENT_SHADER, fragment],
      ] as const
    ) {
      const part = shader(gl, type, source);
      gl.attachShader(program, part);
      gl.deleteShader(part);
    }
    gl.linkProgram(program);
    if (!gl.getProgramParameter(program, gl.LINK_STATUS)) {
      throw new Error(
        gl.getProgramInfoLog(program) || "Unable to link the WebGL program.",
      );
    }
    return program;
  } catch (error) {
    gl.deleteProgram(program);
    throw error;
  }
}

function setSpace(gl: WebGL2RenderingContext, space: DisplaySpace): void {
  if ("drawingBufferColorSpace" in gl) {
    gl.drawingBufferColorSpace = space;
    if (gl.drawingBufferColorSpace === space) return;
  } else if (space === "srgb") {
    return;
  }
  throw new Error(`The WebGL drawing buffer cannot use ${space}.`);
}

/**
 * Separates a zero-based page of an open Wasm document once and draws it on the
 * supplied Canvas. Use preview during a gesture and confirm for exact RGBA.
 * The caller owns the Wasm document and closes it after using the view.
 */
export function prepareProofCanvas(
  wasm: ProofExports,
  canvas: HTMLCanvasElement,
  doc: number,
  page: number,
  profile?: Uint8Array,
) {
  const context = canvas.getContext("webgl2", {
    alpha: false,
    antialias: false,
    preserveDrawingBuffer: true,
  });
  if (!context) throw new Error("WebGL2 is unavailable.");
  const gl = context;
  const prepare = (ptr: number) =>
    wasm.shem_proof_prepare(doc, page, ptr, profile?.length ?? 0);
  if (!(profile ? useBytes(wasm, profile, prepare) : prepare(0))) {
    throw failure(wasm);
  }
  const manifest = JSON.parse(decoder.decode(
    new Uint8Array(
      wasm.memory.buffer,
      wasm.shem_proof_manifest_ptr(doc),
      wasm.shem_proof_manifest_len(doc),
    ),
  )) as Manifest;
  const { width, height } = manifest;
  const maxSize = gl.getParameter(gl.MAX_TEXTURE_SIZE) as number;
  if (width > maxSize || height > maxSize) {
    throw new Error("The page exceeds the WebGL2 texture size.");
  }
  canvas.width = width;
  canvas.height = height;
  const output = program(gl);
  const texture = gl.createTexture();
  if (!texture) {
    gl.deleteProgram(output);
    throw new Error("Unable to allocate a WebGL texture.");
  }
  let generationCounter = 0;
  let latest: { id: number; wasm: number } | undefined;
  let candidate: { id: number; settings: ProofSettings } | undefined;
  let approximation: ReturnType<typeof prepareApproximation> | undefined;
  let closed = false;
  const snapshot = (settings: ProofSettings) => ({
    ...settings,
    visible: Array.from(settings.visible),
  });

  function confirmed(settings: ProofSettings, id: number) {
    latest = undefined;
    candidate = undefined;
    if (closed || gl.isContextLost()) {
      throw new Error("The WebGL2 proof view is unavailable.");
    }
    setSpace(gl, settings.displaySpace);
    const visible = Uint8Array.from(settings.visible, (show) => +show);
    const flags = (settings.paperWhite ? 1 : 0) + (settings.blackInk ? 2 : 0);
    const generation = useBytes(wasm, visible, (ptr) =>
      wasm.shem_proof_render(
        doc,
        ptr,
        visible.length,
        flags,
        settings.displaySpace === "srgb" ? 0 : 1,
      ));
    if (!generation) throw failure(wasm);
    const ptr = wasm.shem_proof_bytes_ptr(doc, generation, 0);
    const len = wasm.shem_proof_bytes_len(doc, generation, 0);
    if (!ptr || len !== width * height * 4) {
      throw new Error("The confirmed RGBA frame is unavailable.");
    }
    const rgba = new Uint8Array(wasm.memory.buffer, ptr, len);
    gl.viewport(0, 0, width, height);
    gl.disable(gl.DITHER);
    gl.pixelStorei(gl.UNPACK_COLORSPACE_CONVERSION_WEBGL, gl.NONE);
    gl.useProgram(output);
    gl.activeTexture(gl.TEXTURE0);
    gl.bindTexture(gl.TEXTURE_2D, texture);
    gl.texParameteri(gl.TEXTURE_2D, gl.TEXTURE_MIN_FILTER, gl.NEAREST);
    gl.texParameteri(gl.TEXTURE_2D, gl.TEXTURE_MAG_FILTER, gl.NEAREST);
    gl.texImage2D(
      gl.TEXTURE_2D,
      0,
      gl.RGBA8,
      width,
      height,
      0,
      gl.RGBA,
      gl.UNSIGNED_BYTE,
      rgba,
    );
    gl.drawArrays(gl.TRIANGLES, 0, 3);
    if (gl.isContextLost() || gl.getError() !== gl.NO_ERROR) {
      throw new Error("WebGL2 could not draw the confirmed proof.");
    }
    latest = { id, wasm: generation };
    return {
      ...manifest,
      generation: id,
      settings: snapshot(settings),
      quality: "confirmed" as const,
      approximatesSpots: settings.visible.slice(4).some(Boolean),
    };
  }

  function draw(settings: ProofSettings) {
    return confirmed(settings, ++generationCounter);
  }

  function preview(settings: ProofSettings) {
    latest = undefined;
    candidate = undefined;
    if (closed || gl.isContextLost()) {
      throw new Error("The WebGL2 proof view is unavailable.");
    }
    setSpace(gl, settings.displaySpace);
    approximation ??= prepareApproximation(
      gl,
      wasm,
      doc,
      manifest,
      (fragment) => program(gl, fragment),
      () => failure(wasm),
    );
    approximation.preview(settings);
    const id = ++generationCounter;
    candidate = { id, settings: snapshot(settings) };
    return {
      ...manifest,
      generation: id,
      settings: snapshot(settings),
      quality: "approximate" as const,
      approximatesSpots: settings.visible.slice(4).some(Boolean),
    };
  }

  function confirm(id = candidate?.id) {
    if (!candidate || id !== candidate.id) {
      throw new Error("The requested approximate preview is unavailable.");
    }
    return confirmed(candidate.settings, candidate.id);
  }

  function png(generation = latest?.id): Uint8Array {
    if (closed || gl.isContextLost() || !latest || generation !== latest.id) {
      throw new Error("The requested confirmed proof is unavailable.");
    }
    if (!wasm.shem_proof_encode(doc, latest.wasm)) throw failure(wasm);
    return new Uint8Array(
      wasm.memory.buffer,
      wasm.shem_proof_bytes_ptr(doc, latest.wasm, 1),
      wasm.shem_proof_bytes_len(doc, latest.wasm, 1),
    ).slice();
  }

  function close(): void {
    if (!closed) {
      approximation?.close();
      gl.deleteTexture(texture);
      gl.deleteProgram(output);
      closed = true;
      latest = undefined;
      candidate = undefined;
    }
  }

  const initial: ProofSettings = {
    visible: manifest.plates.map(() => true),
    paperWhite: false,
    blackInk: false,
    displaySpace: "srgb",
  };
  try {
    return { draw, preview, confirm, png, close, firstFrame: draw(initial) };
  } catch (error) {
    close();
    throw error;
  }
}
