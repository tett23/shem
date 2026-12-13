/// <reference lib="dom" />
import type { ProofExports, ProofSettings } from "./proof.ts";

const GRID = 17;
const CUBE = GRID ** 3;
const REVERSE_GRID = 33;
const REVERSE_VALUES = 4 * REVERSE_GRID ** 3;
const SPOT_STEPS = 257;
const Q32_SCALE = 2 ** 32;

const fragment = `#version 300 es
precision highp float;
precision highp int;
precision highp usampler2D;
precision highp usampler2DArray;
precision highp isampler3D;
precision highp usampler3D;
precision highp sampler2D;

uniform usampler2DArray ink;
uniform usampler2D shown;
uniform sampler2D attenuation;
uniform isampler3D xyzHi0;
uniform usampler3D xyzLo0;
uniform isampler3D xyzHi1;
uniform usampler3D xyzLo1;
uniform int interval;
uniform int spots;
uniform int simulation;
uniform vec3 white;
uniform vec3 blackPoint;
uniform vec3 paper;
uniform mat3 display;
out vec4 pixel;

uint sampleInk(ivec2 point, int plate) {
  if (texelFetch(shown, ivec2(plate, 0), 0).r == 0u) return 0u;
  return texelFetch(ink, ivec3(point, plate), 0).r;
}

vec3 vertex(ivec4 cmyk) {
  ivec3 point = cmyk.zyx;
  vec3 high;
  vec3 low;
  if (cmyk.w == interval) {
    high = vec3(texelFetch(xyzHi0, point, 0).rgb);
    low = vec3(texelFetch(xyzLo0, point, 0).rgb);
  } else {
    high = vec3(texelFetch(xyzHi1, point, 0).rgb);
    low = vec3(texelFetch(xyzLo1, point, 0).rgb);
  }
  return high + low * (1.0 / 4294967296.0);
}

vec3 simplex(ivec4 lower, vec4 fractions) {
  int order[4] = int[4](0, 1, 2, 3);
  for (int i = 1; i < 4; ++i) {
    for (int j = i; j > 0; --j) {
      if (fractions[order[j - 1]] >= fractions[order[j]]) break;
      int swap = order[j - 1];
      order[j - 1] = order[j];
      order[j] = swap;
    }
  }
  vec3 xyz = vertex(lower) * (1.0 - fractions[order[0]]);
  for (int i = 0; i < 4; ++i) {
    int axis = order[i];
    lower[axis] += 1;
    float next = i < 3 ? fractions[order[i + 1]] : 0.0;
    xyz += vertex(lower) * (fractions[axis] - next);
  }
  return xyz;
}

float encode(float value) {
  return value <= 0.0031308 ? 12.92 * value : 1.055 * pow(value, 1.0 / 2.4) - 0.055;
}

void main() {
  ivec2 point = ivec2(gl_FragCoord.xy);
  point.y = textureSize(ink, 0).y - point.y - 1;
  vec4 cmyk = vec4(
    float(sampleInk(point, 0)), float(sampleInk(point, 1)),
    float(sampleInk(point, 2)), float(sampleInk(point, 3))
  );
  vec4 grid = cmyk * (16.0 / 65535.0);
  ivec4 lower = min(ivec4(grid), ivec4(15));
  if (lower.w != interval) discard;
  vec3 xyz = all(equal(cmyk, vec4(0.0))) ? white : simplex(lower, grid - vec4(lower));
  for (int spot = 0; spot < spots; ++spot) {
    uint amount = sampleInk(point, spot + 4);
    if (amount == 0u) continue;
    float index = float(amount) * (256.0 / 65535.0);
    int left = min(int(index), 255);
    vec3 a = texelFetch(attenuation, ivec2(left, spot), 0).rgb;
    vec3 b = texelFetch(attenuation, ivec2(left + 1, spot), 0).rgb;
    xyz *= mix(a, b, index - float(left));
  }
  if ((simulation & 1) != 0) {
    xyz *= paper / white;
  } else if ((simulation & 2) == 0) {
    xyz = (xyz - blackPoint) * white / (white - blackPoint);
  }
  vec3 linear = clamp(display * xyz, 0.0, 1.0);
  pixel = vec4(encode(linear.x), encode(linear.y), encode(linear.z), 1.0);
}
`;

type Page = { width: number; height: number; plates: readonly string[] };

export function prepareApproximation(
  gl: WebGL2RenderingContext,
  wasm: ProofExports,
  doc: number,
  page: Page,
  program: (fragment: string) => WebGLProgram,
  wasmError: () => Error,
) {
  const { width, height } = page;
  const count = page.plates.length;
  if (count > (gl.getParameter(gl.MAX_ARRAY_TEXTURE_LAYERS) as number)) {
    throw new Error(
      "The separated page exceeds the texture array layer limit.",
    );
  }
  if (!wasm.shem_proof_approx_prepare(doc)) throw wasmError();
  const ptr = wasm.shem_proof_approx_ptr(doc);
  const len = wasm.shem_proof_approx_len(doc);
  const data = new DataView(wasm.memory.buffer, ptr, len);
  const reverseAt = (27 + 3 * CUBE * GRID) * 8;
  const factorsAt = reverseAt + 2 * REVERSE_VALUES;
  if (len !== factorsAt + 3 * SPOT_STEPS * (count - 4) * 8) {
    throw new Error("Unexpected proof LUT or calibration size.");
  }
  const real = (offset: number) => {
    const hi = data.getInt32(offset + 4, true);
    const lo = data.getUint32(offset, true);
    return hi + lo / Q32_SCALE;
  };
  const calibrate = new Float32Array(27);
  for (let i = 0; i < calibrate.length; i++) calibrate[i] = real(i * 8);
  const colMajor = (at: number) =>
    Float32Array.from(
      { length: 9 },
      (_, i) => calibrate[at + (i % 3) * 3 + Math.floor(i / 3)],
    );
  const matrices = [colMajor(9), colMajor(18)] as const;
  const draw = program(fragment);
  const textures: WebGLTexture[] = [];
  const texture = (target: number) => {
    const result = gl.createTexture();
    if (!result) {
      throw new Error("Unable to allocate a WebGL2 preview texture.");
    }
    textures.push(result);
    gl.bindTexture(target, result);
    gl.texParameteri(target, gl.TEXTURE_MIN_FILTER, gl.NEAREST);
    gl.texParameteri(target, gl.TEXTURE_MAG_FILTER, gl.NEAREST);
    return result;
  };
  function close() {
    textures.forEach((texture) => gl.deleteTexture(texture));
    gl.deleteProgram(draw);
  }
  const slices: Array<{ hi: WebGLTexture; lo: WebGLTexture }> = [];
  let ink: WebGLTexture;
  let shown: WebGLTexture;
  let attenuation: WebGLTexture;
  let xyzToCmyk: WebGLTexture;
  try {
    gl.activeTexture(gl.TEXTURE0);
    gl.pixelStorei(gl.UNPACK_ALIGNMENT, 1);
    ink = texture(gl.TEXTURE_2D_ARRAY);
    gl.texStorage3D(gl.TEXTURE_2D_ARRAY, 1, gl.R16UI, width, height, count);
    for (let layer = 0; layer < count; layer++) {
      const samples = wasm.shem_proof_plane_ptr(doc, layer);
      if (!samples) throw new Error("A proof plane is unavailable.");
      gl.texSubImage3D(
        gl.TEXTURE_2D_ARRAY,
        0,
        0,
        0,
        layer,
        width,
        height,
        1,
        gl.RED_INTEGER,
        gl.UNSIGNED_SHORT,
        new Uint16Array(wasm.memory.buffer, samples, width * height),
      );
    }
    shown = texture(gl.TEXTURE_2D);
    gl.texStorage2D(gl.TEXTURE_2D, 1, gl.R8UI, count, 1);
    attenuation = texture(gl.TEXTURE_2D);
    const factors = new Float32Array(3 * SPOT_STEPS * Math.max(1, count - 4));
    if (count > 4) {
      for (let i = 0; i < factors.length; i++) {
        factors[i] = real(factorsAt + i * 8);
      }
    }
    gl.texImage2D(
      gl.TEXTURE_2D,
      0,
      gl.RGB32F,
      SPOT_STEPS,
      Math.max(1, count - 4),
      0,
      gl.RGB,
      gl.FLOAT,
      factors,
    );
    const hi = new Int32Array(CUBE * 3);
    const lo = new Uint32Array(CUBE * 3);
    for (let k = 0; k < GRID; k++) {
      for (let i = 0; i < CUBE; i++) {
        for (let axis = 0; axis < 3; axis++) {
          const at = (27 + (i * GRID + k) * 3 + axis) * 8;
          hi[i * 3 + axis] = data.getInt32(at + 4, true);
          lo[i * 3 + axis] = data.getUint32(at, true);
        }
      }
      const hiTexture = texture(gl.TEXTURE_3D);
      gl.texImage3D(
        gl.TEXTURE_3D,
        0,
        gl.RGB32I,
        GRID,
        GRID,
        GRID,
        0,
        gl.RGB_INTEGER,
        gl.INT,
        hi,
      );
      const loTexture = texture(gl.TEXTURE_3D);
      gl.texImage3D(
        gl.TEXTURE_3D,
        0,
        gl.RGB32UI,
        GRID,
        GRID,
        GRID,
        0,
        gl.RGB_INTEGER,
        gl.UNSIGNED_INT,
        lo,
      );
      slices.push({ hi: hiTexture, lo: loTexture });
    }
    const reverse = Uint16Array.from(
      { length: REVERSE_VALUES },
      (_, i) => data.getUint16(reverseAt + i * 2, true),
    );
    xyzToCmyk = texture(gl.TEXTURE_3D);
    // Texture x, y and z correspond to PCS Z, Y and X respectively.
    gl.texImage3D(
      gl.TEXTURE_3D,
      0,
      gl.RGBA16UI,
      REVERSE_GRID,
      REVERSE_GRID,
      REVERSE_GRID,
      0,
      gl.RGBA_INTEGER,
      gl.UNSIGNED_SHORT,
      reverse,
    );
    if (gl.getError() !== gl.NO_ERROR) {
      throw new Error("WebGL2 rejected the preview textures.");
    }
  } catch (error) {
    close();
    throw error;
  }

  const uniform = (name: string) => gl.getUniformLocation(draw, name);

  function bind(unit: number, target: number, tex: WebGLTexture) {
    gl.activeTexture(gl.TEXTURE0 + unit);
    gl.bindTexture(target, tex);
  }

  function preview(settings: ProofSettings): void {
    if (settings.visible.length !== count) {
      throw new Error("One visibility setting is needed per plate.");
    }
    const paper = settings.paperColorXyzD50
      ? Float32Array.from(settings.paperColorXyzD50)
      : calibrate.subarray(3, 6);
    if (settings.paperWhite && !paper.every((point) => point > 0)) {
      throw new Error("The proof ICC profile has no usable media white.");
    }
    gl.useProgram(draw);
    gl.disable(gl.DITHER);
    gl.viewport(0, 0, width, height);
    gl.uniform1i(uniform("ink"), 0);
    gl.uniform1i(uniform("shown"), 1);
    gl.uniform1i(uniform("attenuation"), 2);
    gl.uniform1i(uniform("xyzHi0"), 3);
    gl.uniform1i(uniform("xyzLo0"), 4);
    gl.uniform1i(uniform("xyzHi1"), 5);
    gl.uniform1i(uniform("xyzLo1"), 6);
    gl.uniform1i(uniform("spots"), count - 4);
    gl.uniform1i(
      uniform("simulation"),
      (settings.paperWhite ? 1 : 0) + (settings.blackInk ? 2 : 0),
    );
    gl.uniform3fv(uniform("blackPoint"), calibrate.subarray(0, 3));
    gl.uniform3fv(uniform("paper"), paper);
    gl.uniform3fv(uniform("white"), calibrate.subarray(6, 9));
    gl.uniformMatrix3fv(
      uniform("display"),
      false,
      matrices[settings.displaySpace === "srgb" ? 0 : 1],
    );
    bind(0, gl.TEXTURE_2D_ARRAY, ink);
    bind(1, gl.TEXTURE_2D, shown);
    gl.texSubImage2D(
      gl.TEXTURE_2D,
      0,
      0,
      0,
      count,
      1,
      gl.RED_INTEGER,
      gl.UNSIGNED_BYTE,
      Uint8Array.from(settings.visible, (show) => +show),
    );
    bind(2, gl.TEXTURE_2D, attenuation);
    const interval = uniform("interval");
    // Draw one K interval at a time so each draw needs only two 3D K slices.
    for (let k = 0; k < GRID - 1; k++) {
      bind(3, gl.TEXTURE_3D, slices[k].hi);
      bind(4, gl.TEXTURE_3D, slices[k].lo);
      bind(5, gl.TEXTURE_3D, slices[k + 1].hi);
      bind(6, gl.TEXTURE_3D, slices[k + 1].lo);
      gl.uniform1i(interval, k);
      gl.drawArrays(gl.TRIANGLES, 0, 3);
    }
    if (gl.isContextLost() || gl.getError() !== gl.NO_ERROR) {
      throw new Error("WebGL2 could not draw the approximate proof.");
    }
  }
  return { preview, close, xyzToCmyk };
}
