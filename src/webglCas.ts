// WebGL2 Realtime Video Enhancement Pipeline (2-Pass Anti-Aliased):
//   Pass 1 (Enhance -> FBO):
//     1. Mitchell-Netravali Bicubic upscaling (B=1/3, C=1/3: smooth diagonals, no stair-step)
//     2. Edge-preserving bilateral denoise (cleans compression blocks on flat areas)
//     3. Smooth luma edge-tightening (no hard min/max snapping)
//     4. FidelityFX CAS (Contrast Adaptive Sharpening)
//     5. Vibrance + Contrast + Brightness
//   Pass 2 (FXAA Edge-Tangent Anti-Aliasing -> Screen):
//     Smooths any remaining diagonal jaggedness along edge tangents.

const VERT_ENHANCE = `#version 300 es
in vec2 a_pos;
out vec2 v_uv;
void main() {
  v_uv = vec2(a_pos.x * 0.5 + 0.5, 0.5 - a_pos.y * 0.5);
  gl_Position = vec4(a_pos, 0.0, 1.0);
}`;

const VERT_SCREEN = `#version 300 es
in vec2 a_pos;
out vec2 v_uv;
void main() {
  v_uv = a_pos * 0.5 + 0.5;
  gl_Position = vec4(a_pos, 0.0, 1.0);
}`;

const FRAG_ENHANCE = `#version 300 es
precision highp float;

uniform sampler2D u_tex;
uniform vec2 u_srcSize;
uniform vec2 u_srcTexel;
uniform vec2 u_outTexel;
uniform float u_denoise;
uniform float u_deblur;
uniform float u_sharp;
uniform float u_contrast;
uniform float u_vibrance;
uniform float u_brightness;

in vec2 v_uv;
out vec4 fragColor;

float luma(vec3 c) {
  return dot(c, vec3(0.2126, 0.7152, 0.0722));
}

// Mitchell-Netravali cubic filter (B = 1/3, C = 1/3)
// Eliminates Catmull-Rom ringing & diagonal stair-stepping while staying crisp.
float mitchell1D(float x) {
  const float B = 1.0 / 3.0;
  const float C = 1.0 / 3.0;
  x = abs(x);
  float x2 = x * x;
  float x3 = x2 * x;
  if (x < 1.0) {
    return ((12.0 - 9.0*B - 6.0*C)*x3 + (-18.0 + 12.0*B + 6.0*C)*x2 + (6.0 - 2.0*B)) / 6.0;
  } else if (x < 2.0) {
    return ((-B - 6.0*C)*x3 + (6.0*B + 30.0*C)*x2 + (-12.0*B - 48.0*C)*x + (8.0*B + 24.0*C)) / 6.0;
  }
  return 0.0;
}

vec3 sampleMitchell(vec2 uv) {
  vec2 pos = uv * u_srcSize - 0.5;
  vec2 f = fract(pos);
  vec2 base = (floor(pos) + 0.5) * u_srcTexel;

  vec4 wx = vec4(mitchell1D(1.0 + f.x), mitchell1D(f.x), mitchell1D(1.0 - f.x), mitchell1D(2.0 - f.x));
  vec4 wy = vec4(mitchell1D(1.0 + f.y), mitchell1D(f.y), mitchell1D(1.0 - f.y), mitchell1D(2.0 - f.y));
  wx /= (wx.x + wx.y + wx.z + wx.w);
  wy /= (wy.x + wy.y + wy.z + wy.w);

  vec3 res = vec3(0.0);
  for (int j = -1; j <= 2; j++) {
    float y = base.y + float(j) * u_srcTexel.y;
    vec3 row =
      texture(u_tex, vec2(base.x - u_srcTexel.x, y)).rgb * wx.x +
      texture(u_tex, vec2(base.x,                y)).rgb * wx.y +
      texture(u_tex, vec2(base.x + u_srcTexel.x, y)).rgb * wx.z +
      texture(u_tex, vec2(base.x + 2.0 * u_srcTexel.x, y)).rgb * wx.w;
    float wj = (j == -1) ? wy.x : (j == 0) ? wy.y : (j == 1) ? wy.z : wy.w;
    res += row * wj;
  }
  return clamp(res, 0.0, 1.0);
}

vec3 bilateralDenoise(vec2 uv, vec3 center, float strength) {
  float sigmaColor = mix(0.03, 0.08, strength);
  float inv2Sigma2 = 1.0 / (2.0 * sigmaColor * sigmaColor);
  vec3 sum = center;
  float wSum = 1.0;

  for (int j = -1; j <= 1; j++) {
    for (int i = -1; i <= 1; i++) {
      if (i == 0 && j == 0) continue;
      vec3 s = texture(u_tex, uv + vec2(float(i), float(j)) * u_srcTexel).rgb;
      vec3 d = s - center;
      float w = exp(-dot(d, d) * inv2Sigma2) * (i == 0 || j == 0 ? 0.75 : 0.5);
      sum += s * w;
      wSum += w;
    }
  }
  return sum / wSum;
}

void main() {
  // 1. Mitchell-Netravali Bicubic upscale
  vec3 c = sampleMitchell(v_uv);

  // 2. Edge-preserving denoise on flat regions
  if (u_denoise > 0.001) {
    c = mix(c, bilateralDenoise(v_uv, c, u_denoise), u_denoise);
  }

  // 3. Smooth contrast-clamped edge deblur (continuous tanh-like curve, no hard stair-step)
  if (u_deblur > 0.001) {
    vec3 n = texture(u_tex, v_uv + vec2(0.0, -u_srcTexel.y)).rgb;
    vec3 s = texture(u_tex, v_uv + vec2(0.0,  u_srcTexel.y)).rgb;
    vec3 w = texture(u_tex, v_uv + vec2(-u_srcTexel.x, 0.0)).rgb;
    vec3 e = texture(u_tex, v_uv + vec2( u_srcTexel.x, 0.0)).rgb;
    vec3 avg = (n + s + w + e) * 0.25;
    vec3 mn = min(c, min(min(n, s), min(w, e)));
    vec3 mx = max(c, max(max(n, s), max(w, e)));
    vec3 diff = c - avg;
    // Softly boost micro-contrast but clamp strictly inside [mn, mx] to avoid halos/jaggies
    c = clamp(c + diff * (u_deblur * 0.55), mn, mx);
  }

  // 4. FidelityFX CAS at output resolution
  if (u_sharp > 0.001) {
    vec3 cn = texture(u_tex, v_uv + vec2(0.0, -u_outTexel.y)).rgb;
    vec3 cs = texture(u_tex, v_uv + vec2(0.0,  u_outTexel.y)).rgb;
    vec3 cw = texture(u_tex, v_uv + vec2(-u_outTexel.x, 0.0)).rgb;
    vec3 ce = texture(u_tex, v_uv + vec2( u_outTexel.x, 0.0)).rgb;

    vec3 mn = min(c, min(min(cn, cs), min(cw, ce)));
    vec3 mx = max(c, max(max(cn, cs), max(cw, ce)));
    vec3 amp = clamp(min(mn, 1.0 - mx) / max(mx, vec3(1e-5)), 0.0, 1.0);
    amp = sqrt(amp);

    float peak = -1.0 / mix(8.5, 5.5, clamp(u_sharp, 0.0, 1.0));
    vec3 weight = amp * peak;
    c = (c + (cn + cs + cw + ce) * weight) / (1.0 + 4.0 * weight);
  }

  // 5. Contrast, brightness & smart vibrance
  c = (c - 0.5) * u_contrast + 0.5;
  c *= u_brightness;
  float mxC = max(c.r, max(c.g, c.b));
  float mnC = min(c.r, min(c.g, c.b));
  float sat = mxC - mnC;
  float l = luma(c);
  float vibAmount = 1.0 + (u_vibrance - 1.0) * (1.0 - sat * 0.65);
  c = mix(vec3(l), c, vibAmount);

  fragColor = vec4(clamp(c, 0.0, 1.0), 1.0);
}`;

// Pass 2: FXAA-style Edge-Tangent Anti-Aliasing
const FRAG_FXAA = `#version 300 es
precision highp float;

uniform sampler2D u_enhanced;
uniform vec2 u_outTexel;
uniform float u_aa;

in vec2 v_uv;
out vec4 fragColor;

float luma(vec3 c) {
  return dot(c, vec3(0.299, 0.587, 0.114));
}

void main() {
  vec3 rgbM  = texture(u_enhanced, v_uv).rgb;
  if (u_aa <= 0.001) {
    fragColor = vec4(rgbM, 1.0);
    return;
  }

  vec3 rgbNW = texture(u_enhanced, v_uv + vec2(-1.0, -1.0) * u_outTexel).rgb;
  vec3 rgbNE = texture(u_enhanced, v_uv + vec2( 1.0, -1.0) * u_outTexel).rgb;
  vec3 rgbSW = texture(u_enhanced, v_uv + vec2(-1.0,  1.0) * u_outTexel).rgb;
  vec3 rgbSE = texture(u_enhanced, v_uv + vec2( 1.0,  1.0) * u_outTexel).rgb;

  float lumaNW = luma(rgbNW);
  float lumaNE = luma(rgbNE);
  float lumaSW = luma(rgbSW);
  float lumaSE = luma(rgbSE);
  float lumaM  = luma(rgbM);

  float lumaMin = min(lumaM, min(min(lumaNW, lumaNE), min(lumaSW, lumaSE)));
  float lumaMax = max(lumaM, max(max(lumaNW, lumaNE), max(lumaSW, lumaSE)));
  float range = lumaMax - lumaMin;

  // Skip flat areas; only smooth actual high-contrast edges
  if (range < max(0.05, lumaMax * 0.125)) {
    fragColor = vec4(rgbM, 1.0);
    return;
  }

  vec2 dir;
  dir.x = -((lumaNW + lumaNE) - (lumaSW + lumaSE));
  dir.y =  ((lumaNW + lumaSW) - (lumaNE + lumaSE));

  float dirReduce = max((lumaNW + lumaNE + lumaSW + lumaSE) * 0.03125, 1.0 / 128.0);
  float rcpDirMin = 1.0 / (min(abs(dir.x), abs(dir.y)) + dirReduce);
  dir = clamp(dir * rcpDirMin, vec2(-6.0), vec2(6.0)) * u_outTexel;

  vec3 rgbA = 0.5 * (
    texture(u_enhanced, v_uv + dir * (1.0 / 3.0 - 0.5)).rgb +
    texture(u_enhanced, v_uv + dir * (2.0 / 3.0 - 0.5)).rgb
  );
  vec3 rgbB = rgbA * 0.5 + 0.25 * (
    texture(u_enhanced, v_uv + dir * -0.5).rgb +
    texture(u_enhanced, v_uv + dir *  0.5).rgb
  );

  float lumaB = luma(rgbB);
  vec3 aaColor = (lumaB < lumaMin || lumaB > lumaMax) ? rgbA : rgbB;
  vec3 outCol = mix(rgbM, aaColor, u_aa);
  // Subtle Interleaved Gradient Noise dither to break 8-bit color banding
  float ign = fract(52.9829189 * fract(dot(gl_FragCoord.xy, vec2(0.06711056, 0.00583715))));
  outCol += (ign - 0.5) / 255.0;
  fragColor = vec4(clamp(outCol, 0.0, 1.0), 1.0);
}`;

export interface CasParams {
  denoise: number;    // 0..1
  deblur: number;     // 0..1
  sharp: number;      // 0..1
  contrast: number;   // 1.0 = neutral
  vibrance: number;   // 1.0 = neutral
  brightness: number; // 1.0 = neutral
  aa?: number;        // 0..1 FXAA edge smoothing
}

/** The longest and the shortest side the picture is drawn at. */
export const MAX_LONG_SIDE = 2560;
export const MAX_SHORT_SIDE = 1440;

/** The size to draw a video at: what its box shows of it, but not below the
 * video's own size nor past the limits, always in the video's proportions. */
export function outputSize(
  srcW: number,
  srcH: number,
  boxW: number,
  boxH: number,
): { width: number; height: number } {
  const shown = boxW > 0 && boxH > 0 ? Math.min(boxW / srcW, boxH / srcH) : 1;
  const most = Math.min(MAX_LONG_SIDE / Math.max(srcW, srcH), MAX_SHORT_SIDE / Math.min(srcW, srcH));
  const scale = Math.min(most, Math.max(1, shown));
  return { width: Math.max(1, Math.round(srcW * scale)), height: Math.max(1, Math.round(srcH * scale)) };
}

export class WebGLCasRenderer {
  private gl: WebGL2RenderingContext;
  private progEnhance: WebGLProgram;
  private progFxaa: WebGLProgram;
  private texOrig: WebGLTexture;
  private texFbo: WebGLTexture;
  private fbo: WebGLFramebuffer;
  private buf: WebGLBuffer;
  private fboW = 0;
  private fboH = 0;
  private fence: WebGLSync | null = null;

  private uSrcSize: WebGLUniformLocation | null;
  private uSrcTexel: WebGLUniformLocation | null;
  private uOutTexel: WebGLUniformLocation | null;
  private uDenoise: WebGLUniformLocation | null;
  private uDeblur: WebGLUniformLocation | null;
  private uSharp: WebGLUniformLocation | null;
  private uContrast: WebGLUniformLocation | null;
  private uVibrance: WebGLUniformLocation | null;
  private uBrightness: WebGLUniformLocation | null;

  private uFxaaEnhanced: WebGLUniformLocation | null;
  private uFxaaOutTexel: WebGLUniformLocation | null;
  private uFxaaAa: WebGLUniformLocation | null;

  /** `fastOnly` refuses a computer that draws without its graphics card. */
  constructor(canvas: HTMLCanvasElement, fastOnly = false) {
    const gl = canvas.getContext("webgl2", {
      alpha: false,
      antialias: false,
      depth: false,
      stencil: false,
      powerPreference: "high-performance",
      failIfMajorPerformanceCaveat: fastOnly,
      preserveDrawingBuffer: false,
    });
    if (!gl) throw new Error("WebGL2 not supported");
    this.gl = gl;

    this.progEnhance = this.link(VERT_ENHANCE, FRAG_ENHANCE);
    this.progFxaa = this.link(VERT_SCREEN, FRAG_FXAA);

    const buf = gl.createBuffer();
    if (!buf) throw new Error("Failed to create vertex buffer");
    this.buf = buf;
    gl.bindBuffer(gl.ARRAY_BUFFER, buf);
    gl.bufferData(
      gl.ARRAY_BUFFER,
      new Float32Array([-1, -1, 1, -1, -1, 1, 1, 1]),
      gl.STATIC_DRAW,
    );

    this.texOrig = this.makeTex(gl);
    this.texFbo = this.makeTex(gl);
    const fbo = gl.createFramebuffer();
    if (!fbo) throw new Error("Failed to create framebuffer");
    this.fbo = fbo;

    this.uSrcSize = gl.getUniformLocation(this.progEnhance, "u_srcSize");
    this.uSrcTexel = gl.getUniformLocation(this.progEnhance, "u_srcTexel");
    this.uOutTexel = gl.getUniformLocation(this.progEnhance, "u_outTexel");
    this.uDenoise = gl.getUniformLocation(this.progEnhance, "u_denoise");
    this.uDeblur = gl.getUniformLocation(this.progEnhance, "u_deblur");
    this.uSharp = gl.getUniformLocation(this.progEnhance, "u_sharp");
    this.uContrast = gl.getUniformLocation(this.progEnhance, "u_contrast");
    this.uVibrance = gl.getUniformLocation(this.progEnhance, "u_vibrance");
    this.uBrightness = gl.getUniformLocation(this.progEnhance, "u_brightness");

    this.uFxaaEnhanced = gl.getUniformLocation(this.progFxaa, "u_enhanced");
    this.uFxaaOutTexel = gl.getUniformLocation(this.progFxaa, "u_outTexel");
    this.uFxaaAa = gl.getUniformLocation(this.progFxaa, "u_aa");
  }

  private makeTex(gl: WebGL2RenderingContext): WebGLTexture {
    const tex = gl.createTexture();
    if (!tex) throw new Error("Failed to create texture");
    gl.bindTexture(gl.TEXTURE_2D, tex);
    gl.texParameteri(gl.TEXTURE_2D, gl.TEXTURE_MIN_FILTER, gl.LINEAR);
    gl.texParameteri(gl.TEXTURE_2D, gl.TEXTURE_MAG_FILTER, gl.LINEAR);
    gl.texParameteri(gl.TEXTURE_2D, gl.TEXTURE_WRAP_S, gl.CLAMP_TO_EDGE);
    gl.texParameteri(gl.TEXTURE_2D, gl.TEXTURE_WRAP_T, gl.CLAMP_TO_EDGE);
    return tex;
  }

  private link(vsSrc: string, fsSrc: string): WebGLProgram {
    const gl = this.gl;
    const vs = this.compile(gl.VERTEX_SHADER, vsSrc);
    const fs = this.compile(gl.FRAGMENT_SHADER, fsSrc);
    const prog = gl.createProgram();
    if (!prog) throw new Error("Failed to create WebGL2 program");
    gl.attachShader(prog, vs);
    gl.attachShader(prog, fs);
    gl.linkProgram(prog);
    if (!gl.getProgramParameter(prog, gl.LINK_STATUS)) {
      const info = gl.getProgramInfoLog(prog);
      gl.deleteProgram(prog);
      throw new Error("WebGL2 link error: " + info);
    }
    gl.deleteShader(vs);
    gl.deleteShader(fs);
    return prog;
  }

  private compile(type: number, src: string): WebGLShader {
    const gl = this.gl;
    const s = gl.createShader(type);
    if (!s) throw new Error("Failed to create shader");
    gl.shaderSource(s, src);
    gl.compileShader(s);
    if (!gl.getShaderParameter(s, gl.COMPILE_STATUS)) {
      const info = gl.getShaderInfoLog(s);
      gl.deleteShader(s);
      throw new Error("Shader compile error: " + info);
    }
    return s;
  }

  private bindQuad(prog: WebGLProgram): void {
    const gl = this.gl;
    gl.bindBuffer(gl.ARRAY_BUFFER, this.buf);
    const aPos = gl.getAttribLocation(prog, "a_pos");
    gl.enableVertexAttribArray(aPos);
    gl.vertexAttribPointer(aPos, 2, gl.FLOAT, false, 0, 0);
  }

  /** Draws the current frame; false while there is none. Throws once the
   * graphics context is gone. */
  render(video: HTMLVideoElement, params: CasParams): boolean {
    const gl = this.gl;
    const canvas = gl.canvas as HTMLCanvasElement;
    if (gl.isContextLost()) throw new Error("WebGL2 context lost");
    if (video.readyState < 2 || video.videoWidth === 0 || video.videoHeight === 0) {
      return false;
    }

    const dpr = Math.min(window.devicePixelRatio || 1, 2);
    const rect = canvas.getBoundingClientRect();
    const { width: targetW, height: targetH } = outputSize(
      video.videoWidth,
      video.videoHeight,
      rect.width * dpr,
      rect.height * dpr,
    );
    if (canvas.width !== targetW || canvas.height !== targetH) {
      canvas.width = targetW;
      canvas.height = targetH;
    }

    if (this.fboW !== targetW || this.fboH !== targetH) {
      this.fboW = targetW;
      this.fboH = targetH;
      gl.bindTexture(gl.TEXTURE_2D, this.texFbo);
      gl.texImage2D(gl.TEXTURE_2D, 0, gl.RGBA, targetW, targetH, 0, gl.RGBA, gl.UNSIGNED_BYTE, null);
      gl.bindFramebuffer(gl.FRAMEBUFFER, this.fbo);
      gl.framebufferTexture2D(gl.FRAMEBUFFER, gl.COLOR_ATTACHMENT0, gl.TEXTURE_2D, this.texFbo, 0);
    }

    // Upload current video frame
    gl.activeTexture(gl.TEXTURE0);
    gl.bindTexture(gl.TEXTURE_2D, this.texOrig);
    gl.texImage2D(gl.TEXTURE_2D, 0, gl.RGBA, gl.RGBA, gl.UNSIGNED_BYTE, video);

    // Pass 1: Enhance -> FBO
    gl.bindFramebuffer(gl.FRAMEBUFFER, this.fbo);
    gl.viewport(0, 0, targetW, targetH);
    gl.useProgram(this.progEnhance);
    this.bindQuad(this.progEnhance);
    gl.uniform2f(this.uSrcSize, video.videoWidth, video.videoHeight);
    gl.uniform2f(this.uSrcTexel, 1 / video.videoWidth, 1 / video.videoHeight);
    gl.uniform2f(this.uOutTexel, 1 / targetW, 1 / targetH);
    gl.uniform1f(this.uDenoise, params.denoise);
    gl.uniform1f(this.uDeblur, params.deblur);
    gl.uniform1f(this.uSharp, params.sharp);
    gl.uniform1f(this.uContrast, params.contrast);
    gl.uniform1f(this.uVibrance, params.vibrance);
    gl.uniform1f(this.uBrightness, params.brightness);
    gl.drawArrays(gl.TRIANGLE_STRIP, 0, 4);

    // Pass 2: FXAA edge-tangent anti-aliasing -> Screen
    gl.bindFramebuffer(gl.FRAMEBUFFER, null);
    gl.viewport(0, 0, targetW, targetH);
    gl.useProgram(this.progFxaa);
    this.bindQuad(this.progFxaa);
    gl.activeTexture(gl.TEXTURE0);
    gl.bindTexture(gl.TEXTURE_2D, this.texFbo);
    gl.uniform1i(this.uFxaaEnhanced, 0);
    gl.uniform2f(this.uFxaaOutTexel, 1 / targetW, 1 / targetH);
    gl.uniform1f(this.uFxaaAa, params.aa ?? 0.85);
    gl.drawArrays(gl.TRIANGLE_STRIP, 0, 4);
    gl.deleteSync(this.fence);
    this.fence = gl.fenceSync(gl.SYNC_GPU_COMMANDS_COMPLETE, 0);
    return true;
  }

  /** Whether the graphics card is still at work on the last frame drawn. */
  behind(): boolean {
    const gl = this.gl;
    return !!this.fence && gl.getSyncParameter(this.fence, gl.SYNC_STATUS) === gl.UNSIGNALED;
  }

  destroy(): void {
    const gl = this.gl;
    gl.deleteSync(this.fence);
    this.fence = null;
    gl.deleteFramebuffer(this.fbo);
    gl.deleteTexture(this.texOrig);
    gl.deleteTexture(this.texFbo);
    gl.deleteBuffer(this.buf);
    gl.deleteProgram(this.progEnhance);
    gl.deleteProgram(this.progFxaa);
    // A browser keeps only so many at once. One whose canvas stays may still
    // be drawn on again.
    if (!(gl.canvas as HTMLCanvasElement).isConnected) gl.getExtension("WEBGL_lose_context")?.loseContext();
  }
}
