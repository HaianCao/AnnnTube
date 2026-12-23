import { CNNM, ModeA, type Anime4KPipeline } from "anime4k-webgpu";

const BLIT_WGSL = `
struct VSOut {
  @builtin(position) pos: vec4f,
  @location(0) uv: vec2f,
};

@vertex
fn vert_main(@builtin(vertex_index) idx: u32) -> VSOut {
  var positions = array<vec2f, 6>(
    vec2f(-1.0, -1.0), vec2f( 1.0, -1.0), vec2f(-1.0,  1.0),
    vec2f(-1.0,  1.0), vec2f( 1.0, -1.0), vec2f( 1.0,  1.0)
  );
  var uvs = array<vec2f, 6>(
    vec2f(0.0, 1.0), vec2f(1.0, 1.0), vec2f(0.0, 0.0),
    vec2f(0.0, 0.0), vec2f(1.0, 1.0), vec2f(1.0, 0.0)
  );
  var out: VSOut;
  out.pos = vec4f(positions[idx], 0.0, 1.0);
  out.uv = uvs[idx];
  return out;
}

@group(0) @binding(1) var samp: sampler;
@group(0) @binding(2) var tex: texture_2d<f32>;

@fragment
fn frag_main(@location(0) uv: vec2f) -> @location(0) vec4f {
  let c = textureSample(tex, samp, uv);
  // Apply subtle brightness/contrast/saturation directly in WGSL (avoids extra Chromium CSS filter pass)
  var rgb = c.rgb * 1.02;
  rgb = (rgb - 0.5) * 1.08 + 0.5;
  let luma = dot(rgb, vec3f(0.2126, 0.7152, 0.0722));
  rgb = mix(vec3f(luma), rgb, 1.18);
  return vec4f(clamp(rgb, vec3f(0.0), vec3f(1.0)), 1.0);
}
`;

export class WebGPUAnime4KRenderer {
  private device: GPUDevice;
  private context: GPUCanvasContext;
  private inputTexture: GPUTexture;
  private preset: Anime4KPipeline;
  private pipeline: GPURenderPipeline;
  private bindGroup: GPUBindGroup;
  private srcW: number;
  private srcH: number;
  private destroyed = false;
  private inFlight = false;
  private slowStreak = 0;
  private onUnfit: (slow: boolean) => void;

  private constructor(
    device: GPUDevice,
    context: GPUCanvasContext,
    inputTexture: GPUTexture,
    preset: Anime4KPipeline,
    pipeline: GPURenderPipeline,
    bindGroup: GPUBindGroup,
    srcW: number,
    srcH: number,
    onUnfit: (slow: boolean) => void,
  ) {
    this.device = device;
    this.context = context;
    this.inputTexture = inputTexture;
    this.preset = preset;
    this.pipeline = pipeline;
    this.bindGroup = bindGroup;
    this.srcW = srcW;
    this.srcH = srcH;
    this.onUnfit = onUnfit;
    // Driver reset, graphics card unplugged: nothing more can be drawn.
    void device.lost.then(() => {
      if (!this.destroyed) this.onUnfit(false);
    });
  }

  /** Whether the video still has the picture size this was built for. */
  fits(video: HTMLVideoElement): boolean {
    return video.videoWidth === this.srcW && video.videoHeight === this.srcH;
  }

  /** Whether the last frame is still being drawn. */
  get busy(): boolean {
    return this.inFlight;
  }

  /** `onUnfit` runs when the device cannot keep up with the video (`slow`) or is
   * lost. `fastOnly` refuses a computer that draws without its graphics card. */
  static async create(
    video: HTMLVideoElement,
    canvas: HTMLCanvasElement,
    isAlive: () => boolean,
    onUnfit: (slow: boolean) => void,
    fastOnly = false,
  ): Promise<WebGPUAnime4KRenderer | null> {
    if (!("gpu" in navigator)) {
      throw new Error("WebGPU not supported");
    }
    const adapter = await navigator.gpu.requestAdapter({ powerPreference: "high-performance" });
    if (!adapter) {
      throw new Error("No WebGPU adapter");
    }
    if (fastOnly && adapter.info.isFallbackAdapter) throw new Error("Software WebGPU adapter");
    if (!isAlive()) return null;

    const device = await adapter.requestDevice();
    if (!isAlive()) {
      device.destroy();
      return null;
    }

    try {
      return WebGPUAnime4KRenderer.build(device, video, canvas, onUnfit);
    } catch (e) {
      device.destroy();
      throw e;
    }
  }

  private static build(
    device: GPUDevice,
    video: HTMLVideoElement,
    canvas: HTMLCanvasElement,
    onUnfit: (slow: boolean) => void,
  ): WebGPUAnime4KRenderer {
    const context = canvas.getContext("webgpu");
    if (!context) throw new Error("Failed to get WebGPU canvas context");

    const srcW = video.videoWidth;
    const srcH = video.videoHeight;
    const isHighRes = srcW * srcH >= 1280 * 720;

    // For HD/1080p streams, run fast single-stage CNNM Restore at native resolution (4-6x faster than ModeA).
    // For SD (<720p) videos, run ModeA Restore + 2x Upscale capped uniformly at 1920x1080.
    const scale = isHighRes ? 1 : Math.max(1, Math.min(2, 1920 / srcW, 1080 / srcH));
    const targetW = Math.max(1, Math.round(srcW * scale));
    const targetH = Math.max(1, Math.round(srcH * scale));
    canvas.width = targetW;
    canvas.height = targetH;

    const format = navigator.gpu.getPreferredCanvasFormat();
    context.configure({ device, format, alphaMode: "premultiplied" });

    const inputTexture = device.createTexture({
      size: [srcW, srcH, 1],
      format: "rgba16float",
      usage:
        GPUTextureUsage.TEXTURE_BINDING |
        GPUTextureUsage.COPY_DST |
        GPUTextureUsage.RENDER_ATTACHMENT,
    });

    const preset: Anime4KPipeline = isHighRes
      ? new CNNM({
          device,
          inputTexture,
        })
      : new ModeA({
          device,
          inputTexture,
          nativeDimensions: { width: srcW, height: srcH },
          targetDimensions: { width: targetW, height: targetH },
        });

    const shaderModule = device.createShaderModule({ code: BLIT_WGSL });
    const bindGroupLayout = device.createBindGroupLayout({
      entries: [
        { binding: 1, visibility: GPUShaderStage.FRAGMENT, sampler: {} },
        { binding: 2, visibility: GPUShaderStage.FRAGMENT, texture: {} },
      ],
    });
    const pipeline = device.createRenderPipeline({
      layout: device.createPipelineLayout({ bindGroupLayouts: [bindGroupLayout] }),
      vertex: { module: shaderModule, entryPoint: "vert_main" },
      fragment: { module: shaderModule, entryPoint: "frag_main", targets: [{ format }] },
      primitive: { topology: "triangle-list" },
    });
    const sampler = device.createSampler({ magFilter: "linear", minFilter: "linear" });
    const bindGroup = device.createBindGroup({
      layout: bindGroupLayout,
      entries: [
        { binding: 1, resource: sampler },
        { binding: 2, resource: preset.getOutputTexture().createView() },
      ],
    });

    return new WebGPUAnime4KRenderer(
      device,
      context,
      inputTexture,
      preset,
      pipeline,
      bindGroup,
      srcW,
      srcH,
      onUnfit,
    );
  }

  renderFrame(video: HTMLVideoElement): boolean {
    if (this.destroyed || this.inFlight) return false;
    if (video.readyState < 2 || video.seeking || video.videoWidth === 0 || video.videoHeight === 0) {
      return false;
    }
    this.inFlight = true;
    const t0 = performance.now();
    try {
      this.device.queue.copyExternalImageToTexture(
        { source: video },
        { texture: this.inputTexture },
        [this.srcW, this.srcH],
      );
      const encoder = this.device.createCommandEncoder();
      this.preset.pass(encoder);
      const pass = encoder.beginRenderPass({
        colorAttachments: [
          {
            view: this.context.getCurrentTexture().createView(),
            clearValue: { r: 0, g: 0, b: 0, a: 1 },
            loadOp: "clear",
            storeOp: "store",
          },
        ],
      });
      pass.setPipeline(this.pipeline);
      pass.setBindGroup(0, this.bindGroup);
      pass.draw(6);
      pass.end();
      this.device.queue.submit([encoder.finish()]);
      void this.device.queue
        .onSubmittedWorkDone()
        .then(() => {
          this.inFlight = false;
          if (this.destroyed) return;
          const dt = performance.now() - t0;
          if (dt > 50) {
            this.slowStreak += 1;
            if (this.slowStreak >= 12) {
              this.slowStreak = 0;
              this.onUnfit(true);
            }
          } else {
            this.slowStreak = 0;
          }
        })
        // Only fails with a lost device, which `lost` reports.
        .catch(() => undefined);
      return true;
    } catch {
      this.inFlight = false;
      return false;
    }
  }

  destroy(): void {
    if (this.destroyed) return;
    this.destroyed = true;
    this.inFlight = false;
    try { this.inputTexture.destroy(); } catch { /* ignore */ }
    try { this.device.destroy(); } catch { /* ignore */ }
  }
}
