/// <reference lib="dom" />
import type { ReliefPage, ReliefTile } from "./relief.ts";

const vertexSource = `
#version 300 es
precision highp float;
precision highp int;
precision highp usampler2D;
uniform usampler2D heights;
uniform usampler2D nextColumn;
uniform usampler2D nextRow;
uniform ivec2 tileSize;
uniform ivec2 tileOrigin;
uniform ivec2 pageSize;
uniform float heightPixels;
uniform mat3 rotation;
uniform vec3 fit;
out vec3 normalView;
out vec2 localPoint;
out vec2 pagePoint;
float zAt(ivec2 point) {
  uint sampleValue;
  if (point.x == tileSize.x) {
    sampleValue = texelFetch(nextColumn, ivec2(0, point.y), 0).r;
  } else if (point.y == tileSize.y) {
    sampleValue = texelFetch(nextRow, ivec2(point.x, 0), 0).r;
  } else {
    sampleValue = texelFetch(heights, point, 0).r;
  }
  return float(sampleValue) / 65535.0 * heightPixels;
}
void main() {
  ivec2 p = ivec2(gl_VertexID % tileSize.x, gl_VertexID / tileSize.x);
  ivec2 lo = max(p - 1, ivec2(0));
  ivec2 hi = min(p + 1, pageSize - tileOrigin - 1);
  float dx = (zAt(ivec2(hi.x, p.y)) - zAt(ivec2(lo.x, p.y)))
    / float(max(1, hi.x - lo.x));
  float dy = (zAt(ivec2(p.x, hi.y)) - zAt(ivec2(p.x, lo.y)))
    / float(max(1, hi.y - lo.y));
  localPoint = vec2(p);
  pagePoint = vec2(tileOrigin) + localPoint;
  vec2 center = pagePoint + 0.5 - 0.5 * vec2(pageSize);
  vec3 position = rotation * vec3(center.x, -center.y, zAt(p));
  normalView = rotation * normalize(vec3(-dx, dy, 1.0));
  gl_Position = vec4(position * fit, 1.0);
  gl_PointSize = 2.0;
}
`.trimStart();

const fragmentSource = `
#version 300 es
precision highp float;
precision highp int;
precision highp usampler2D;
uniform sampler2D composite;
uniform usampler2D varnish;
uniform usampler2D tac;
uniform vec3 light;
in vec3 normalView;
in vec2 localPoint;
in vec2 pagePoint;
out vec4 color;
void main() {
  ivec2 p = ivec2(floor(localPoint + 0.5));
  vec3 base = texelFetch(composite, clamp(p, ivec2(0), textureSize(composite, 0) - 1), 0).rgb;
  float coat = float(texelFetch(varnish, clamp(p, ivec2(0), textureSize(varnish, 0) - 1), 0).r) / 65535.0;
  uint flag = texelFetch(tac, clamp(p, ivec2(0), textureSize(tac, 0) - 1), 0).r;
  vec3 n = normalize(normalView);
  vec3 halfSum = light + vec3(0.0, 0.0, 1.0);
  // Scale before normalization so near-opposite directions do not
  // underflow when the components of the half-vector are squared.
  float halfScale = max(max(abs(halfSum.x), abs(halfSum.y)), abs(halfSum.z));
  float highlight = 0.0;
  if (halfScale > 0.0) {
    vec3 halfDirection = normalize(halfSum / halfScale);
    highlight = coat * pow(max(dot(n, halfDirection), 0.0), 32.0);
  }
  float diffuse = max(dot(n, light), 0.0);
  vec3 rgb = base * (0.2 + 0.8 * diffuse) + highlight;
  if (flag == 1u && mod(floor(pagePoint.x + pagePoint.y), 8.0) < 3.0) {
    rgb = mix(rgb, vec3(1.0, 0.18, 0.025), 0.75);
  }
  if (flag == 2u && mod(floor(pagePoint.x), 4.0) == mod(floor(pagePoint.y), 4.0)) {
    rgb = mix(rgb, vec3(0.85, 0.15, 0.9), 0.85);
  }
  color = vec4(clamp(rgb, 0.0, 1.0), 1.0);
}
`.trimStart();

function program(gl: WebGL2RenderingContext): WebGLProgram {
  const program = gl.createProgram();
  if (!program) throw new Error("Unable to allocate the relief program.");
  try {
    for (
      const [type, source] of [
        [gl.VERTEX_SHADER, vertexSource],
        [gl.FRAGMENT_SHADER, fragmentSource],
      ] as const
    ) {
      const shader = gl.createShader(type);
      if (!shader) throw new Error("Unable to allocate a relief shader.");
      try {
        gl.shaderSource(shader, source);
        gl.compileShader(shader);
        if (!gl.getShaderParameter(shader, gl.COMPILE_STATUS)) {
          throw new Error(
            gl.getShaderInfoLog(shader) || "Cannot compile relief shader.",
          );
        }
        gl.attachShader(program, shader);
      } finally {
        gl.deleteShader(shader);
      }
    }
    gl.linkProgram(program);
    if (!gl.getProgramParameter(program, gl.LINK_STATUS)) {
      throw new Error(
        gl.getProgramInfoLog(program) || "Cannot link relief shader.",
      );
    }
    return program;
  } catch (error) {
    gl.deleteProgram(program);
    throw error;
  }
}

function copyTile<T extends Uint8Array | Uint16Array>(
  pageWidth: number,
  tile: ReliefTile,
  channels: number,
  source: T,
  result: T,
): T {
  const stride = tile.width * channels;
  for (let i = 0; i < tile.height; i++) {
    const from = ((tile.y + i) * pageWidth + tile.x) * channels;
    result.set(source.subarray(from, from + stride), i * stride);
  }
  return result;
}

type Controls = {
  pitch: number;
  yaw: number;
  zoom: number;
  heightMultiplier: number;
  light: readonly [number, number, number];
};

export function createReliefRenderer(
  gl: WebGL2RenderingContext,
  page: ReliefPage,
  tiles: ReliefTile[],
) {
  const output = program(gl);
  const buffers = new Map<Uint32Array, WebGLBuffer>();
  const textures: WebGLTexture[] = [];
  const locations = Object.fromEntries(
    [
      "heights",
      "nextColumn",
      "nextRow",
      "varnish",
      "composite",
      "tac",
      "tileSize",
      "tileOrigin",
      "pageSize",
      "heightPixels",
      "rotation",
      "fit",
      "light",
    ].map((name) => [name, gl.getUniformLocation(output, name)]),
  );

  function texture() {
    const value = gl.createTexture();
    if (!value) throw new Error("Unable to allocate a relief texture.");
    textures.push(value);
    return value;
  }

  function upload(
    texture: WebGLTexture,
    size: readonly [number, number],
    encoding: readonly [number, number, number],
    bytes: Uint8Array | Uint16Array,
  ) {
    const [internal, format, type] = encoding;
    const [width, height] = size;
    gl.bindTexture(gl.TEXTURE_2D, texture);
    gl.texParameteri(gl.TEXTURE_2D, gl.TEXTURE_MIN_FILTER, gl.NEAREST);
    gl.texParameteri(gl.TEXTURE_2D, gl.TEXTURE_MAG_FILTER, gl.NEAREST);
    gl.pixelStorei(gl.UNPACK_ALIGNMENT, 1);
    gl.texImage2D(
      gl.TEXTURE_2D,
      0,
      internal,
      width,
      height,
      0,
      format,
      type,
      bytes,
    );
  }

  function index(tile: ReliefTile): WebGLBuffer {
    const existing = buffers.get(tile.indices);
    if (existing) return existing;
    const value = gl.createBuffer();
    if (!value) throw new Error("Unable to allocate relief indices.");
    buffers.set(tile.indices, value);
    gl.bindBuffer(gl.ELEMENT_ARRAY_BUFFER, value);
    gl.bufferData(gl.ELEMENT_ARRAY_BUFFER, tile.indices, gl.STATIC_DRAW);
    return value;
  }

  function close() {
    for (const value of textures) gl.deleteTexture(value);
    for (const value of buffers.values()) gl.deleteBuffer(value);
    gl.deleteProgram(output);
  }

  const ink16 = [gl.R16UI, gl.RED_INTEGER, gl.UNSIGNED_SHORT] as const;
  const ink8 = [gl.R8UI, gl.RED_INTEGER, gl.UNSIGNED_BYTE] as const;
  const color = [gl.RGBA8, gl.RGBA, gl.UNSIGNED_BYTE] as const;
  // Triangles at a tile's right or bottom can use the halo vertices.
  // Their central differences need the sample on the far side of that halo.
  function heightNeighbors(tile: ReliefTile, zero: WebGLTexture) {
    const x = tile.x + tile.width;
    const y = tile.y + tile.height;
    const nextColumn = x < page.width ? texture() : zero;
    const nextRow = y < page.height ? texture() : zero;
    if (nextColumn !== zero) {
      upload(
        nextColumn,
        [1, tile.height],
        ink16,
        Uint16Array.from(
          { length: tile.height },
          (_, index) => page.samples[(tile.y + index) * page.width + x],
        ),
      );
    }
    if (nextRow !== zero) {
      const start = y * page.width + tile.x;
      upload(
        nextRow,
        [tile.width, 1],
        ink16,
        page.samples.subarray(start, start + tile.width),
      );
    }
    return { nextColumn, nextRow };
  }

  let resources;
  try {
    const clearVarnish = texture();
    const clearTac = texture();
    upload(clearVarnish, [1, 1], ink16, new Uint16Array(1));
    upload(clearTac, [1, 1], ink8, new Uint8Array(1));
    resources = tiles.map((tile) => {
      const size = [tile.width, tile.height] as const;
      const count = tile.width * tile.height;
      const heights = texture();
      const varnish = page.varnish ? texture() : clearVarnish;
      const tac = page.tac ? texture() : clearTac;
      upload(
        heights,
        size,
        ink16,
        copyTile(page.width, tile, 1, page.samples, new Uint16Array(count)),
      );
      if (page.varnish) {
        upload(
          varnish,
          size,
          ink16,
          copyTile(page.width, tile, 1, page.varnish, new Uint16Array(count)),
        );
      }
      if (page.tac) {
        upload(
          tac,
          size,
          ink8,
          copyTile(page.width, tile, 1, page.tac, new Uint8Array(count)),
        );
      }
      return {
        tile,
        heights,
        ...heightNeighbors(tile, clearVarnish),
        varnish,
        tac,
        composite: texture(),
        indices: index(tile),
      };
    });
    if (gl.getError() !== gl.NO_ERROR) {
      throw new Error("Unable to upload relief tiles.");
    }
  } catch (error) {
    close();
    throw error;
  }
  const mesh = resources;

  function setComposite(rgba?: Uint8Array) {
    for (const { tile, composite } of mesh) {
      if (rgba) {
        const data = copyTile(
          page.width,
          tile,
          4,
          rgba,
          new Uint8Array(tile.width * tile.height * 4),
        );
        upload(composite, [tile.width, tile.height], color, data);
      } else {
        upload(composite, [1, 1], color, new Uint8Array([217, 216, 210, 255]));
      }
    }
  }

  function draw(controls: Controls): boolean {
    if (gl.isContextLost()) return false;
    const width = gl.drawingBufferWidth;
    const height = gl.drawingBufferHeight;
    if (width === 0 || height === 0) return false;
    const heightPixels = controls.heightMultiplier * page.maxUm /
      (25400 / page.dpi);
    const radius = Math.max(
      1,
      Math.hypot(
        (page.width - 1) / 2,
        (page.height - 1) / 2,
        heightPixels,
      ),
    );
    const scale = 0.9 * controls.zoom / radius;
    const c = Math.cos(controls.yaw);
    const s = Math.sin(controls.yaw);
    const cp = Math.cos(controls.pitch);
    const sp = Math.sin(controls.pitch);
    gl.viewport(0, 0, width, height);
    gl.enable(gl.DEPTH_TEST);
    gl.depthFunc(gl.LESS);
    gl.depthMask(true);
    gl.clearDepth(1);
    gl.clearColor(0.14, 0.16, 0.18, 1);
    gl.clear(gl.COLOR_BUFFER_BIT | gl.DEPTH_BUFFER_BIT);
    gl.useProgram(output);
    gl.uniform2i(locations.pageSize, page.width, page.height);
    gl.uniform1f(locations.heightPixels, heightPixels);
    gl.uniformMatrix3fv(locations.rotation, false, [
      c,
      cp * s,
      sp * s,
      -s,
      cp * c,
      sp * c,
      0,
      -sp,
      cp,
    ]);
    gl.uniform3f(
      locations.fit,
      scale * Math.min(1, height / width),
      scale * Math.min(1, width / height),
      -0.95 / radius,
    );
    gl.uniform3f(locations.light, ...controls.light);
    const mode = page.width === 1 || page.height === 1
      ? gl.POINTS
      : gl.TRIANGLES;
    for (
      const {
        tile,
        heights,
        nextColumn,
        nextRow,
        varnish,
        composite,
        tac,
        indices,
      } of mesh
    ) {
      for (
        const [unit, name, texture] of [
          [0, "heights", heights],
          [1, "varnish", varnish],
          [2, "composite", composite],
          [3, "tac", tac],
          [4, "nextColumn", nextColumn],
          [5, "nextRow", nextRow],
        ] as const
      ) {
        gl.activeTexture(gl.TEXTURE0 + unit);
        gl.bindTexture(gl.TEXTURE_2D, texture);
        gl.uniform1i(locations[name], unit);
      }
      gl.uniform2i(locations.tileSize, tile.width, tile.height);
      gl.uniform2i(locations.tileOrigin, tile.x, tile.y);
      gl.bindBuffer(gl.ELEMENT_ARRAY_BUFFER, indices);
      gl.drawElements(mode, tile.indices.length, gl.UNSIGNED_INT, 0);
    }
    return !gl.isContextLost() && gl.getError() === gl.NO_ERROR;
  }

  return { draw, setComposite, close };
}
