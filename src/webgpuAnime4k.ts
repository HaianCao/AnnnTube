import { ModeA } from "anime4k-webgpu";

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
  return textureSample(tex, samp, uv);
}
`;

export class WebGPUAnime4KRenderer {
  private device: GPUDevice;
  private context: GPUCanvasContext;
  private inputTexture: GPUTexture;
  private preset: ModeA;
  private pipeline: GPURenderPipeline;
  private bindGroup: GPUBindGroup;
  private srcW: number;
  private srcH: number;
  private destroyed = false;

  private constructor(
    device: GPUDevice,
    context: GPUCanvasContext,
    inputTexture: GPUTexture,
    preset: ModeA,
    pipeline: GPURenderPipeline,
    bindGroup: GPUBindGroup,
    srcW: number,
    srcH: number,
  ) {
    this.device = device;
    this.context = context;
    this.inputTexture = inputTexture;
    this.preset = preset;
    this.pipeline = pipeline;
    this.bindGroup = bindGroup;
    this.srcW = srcW;
    this.srcH = srcH;
  }

  static async create(
    video: HTMLVideoElement,
    canvas: HTMLCanvasElement,
    isAlive: () => boolean,
  ): Promise<WebGPUAnime4KRenderer | null> {
    if (!("gpu" in navigator)) {
      throw new Error("WebGPU not supported");
    }
    const adapter = await navigator.gpu.requestAdapter({ powerPreference: "high-performance" });
    if (!adapter) {
      throw new Error("No WebGPU adapter");
    }
    if (!isAlive()) return null;

    const device = await adapter.requestDevice();
    if (!isAlive()) {
      device.destroy();
      return null;
    }

    const context = canvas.getContext("webgpu");
    if (!context) {
      device.destroy();
      throw new Error("Failed to get WebGPU canvas context");
    }

    const srcW = video.videoWidth;
    const srcH = video.videoHeight;
    // Uniform scale capped by 1920x1080 so non-16:9 (ultrawide/vertical) videos never stretch!
    const scale = Math.max(1, Math.min(2, 1920 / srcW, 1080 / srcH));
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

    const preset = new ModeA({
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
    );
  }

  renderFrame(video: HTMLVideoElement): boolean {
    if (this.destroyed) return false;
    if (video.readyState < 2 || video.seeking || video.videoWidth === 0 || video.videoHeight === 0) {
      return false;
    }
    return this.renderSource(video);
  }

  renderSource(source: HTMLVideoElement | HTMLCanvasElement): boolean {
    if (this.destroyed) return false;
    try {
      this.device.queue.copyExternalImageToTexture(
        { source },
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
      return true;
    } catch {
      return false;
    }
  }

  destroy(): void {
    if (this.destroyed) return;
    this.destroyed = true;
    try { this.inputTexture.destroy(); } catch { /* ignore */ }
    try { this.device.destroy(); } catch { /* ignore */ }
  }
}

