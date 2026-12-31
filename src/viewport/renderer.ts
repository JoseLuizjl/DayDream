import {
  BufferAttribute, BufferGeometry, Color, DepthTexture, GLSL3, Matrix4, Mesh, NearestFilter, NoColorSpace, NoToneMapping, LinearSRGBColorSpace,
  LinearFilter, LinearMipmapLinearFilter, OrthographicCamera, RepeatWrapping, Scene, ShaderMaterial, SRGBColorSpace, Texture, UnsignedIntType,
  UnsignedByteType, Vector3, WebGLRenderer, WebGLRenderTarget, ClampToEdgeWrapping, type Camera as ThreeCamera,
} from "three";
import type { Lighting } from "../backend/types";
import type { Uniforms } from "./head";
import { resolveLights } from "./lights";
import { MAX_LIGHTS } from "./shaders/lighting";

const BACKDROP = {
  vertex: /* glsl */ `out vec2 vUv; void main() { vUv = position.xy * 0.5 + 0.5; gl_Position = vec4(position.xy, 1.0, 1.0); }`,
  fragment: /* glsl */ `precision highp float; in vec2 vUv; uniform vec3 uCenter; uniform vec3 uEdge; out vec4 outColor;
void main() {
  float d = smoothstep(0.0, 0.95, length((vUv - vec2(0.5, 0.56)) * vec2(1.15, 1.0)));
  float grain = fract(52.9829189 * fract(dot(gl_FragCoord.xy, vec2(0.06711056, 0.00583715)))) - 0.5;
  outColor = vec4(mix(uCenter, uEdge, d) + grain / 255.0, 1.0);
}`,
};

const SHADOW_EXTENT = 0.27;

/** Owns the WebGL context, the key light shadow map and image capture. */
export class Renderer {
  readonly gl: WebGLRenderer;
  readonly scene = new Scene();
  readonly shadowScene = new Scene();
  readonly lights: Uniforms;
  readonly adapter: string;
  private readonly shadowCamera = new OrthographicCamera(-SHADOW_EXTENT, SHADOW_EXTENT, SHADOW_EXTENT, -SHADOW_EXTENT, 0.05, 1.6);
  private shadowTarget: WebGLRenderTarget;
  private shadowDirty = true;
  private castsShadow = true;
  private taps = 12;

  constructor(readonly canvas: HTMLCanvasElement) {
    this.gl = new WebGLRenderer({ canvas, antialias: true, powerPreference: "high-performance", alpha: false });
    // Shaders write display-ready color, so screen and capture match exactly.
    this.gl.toneMapping = NoToneMapping;
    this.gl.outputColorSpace = LinearSRGBColorSpace;
    this.gl.autoClear = false;
    const context = this.gl.getContext();
    const info = context.getExtension("WEBGL_debug_renderer_info");
    this.adapter = String(context.getParameter(info ? info.UNMASKED_RENDERER_WEBGL : context.RENDERER));
    this.shadowTarget = this.makeShadowTarget(2048);
    this.lights = {
      uLightCount: { value: 0 },
      uLightDir: { value: Array.from({ length: MAX_LIGHTS }, () => new Vector3(0, 0, 1)) },
      uLightColor: { value: Array.from({ length: MAX_LIGHTS }, () => new Color()) },
      uLightSharp: { value: new Array<number>(MAX_LIGHTS).fill(8) },
      uSky: { value: new Color() },
      uGround: { value: new Color() },
      uExposure: { value: 1 },
      uShadowMap: { value: this.shadowTarget.depthTexture },
      uShadowMatrix: { value: new Matrix4() },
      uShadowTexel: { value: 1 / 2048 },
      uShadowTaps: { value: 0 },
      uPixel: { value: 0.0003 },
      uShadowPixel: { value: 0.0003 },
    };
    const triangle = new BufferGeometry().setAttribute("position", new BufferAttribute(new Float32Array([-1, -1, 0, 3, -1, 0, -1, 3, 0]), 3));
    const backdrop = new Mesh(triangle, new ShaderMaterial({
      glslVersion: GLSL3, vertexShader: BACKDROP.vertex, fragmentShader: BACKDROP.fragment, depthTest: false, depthWrite: false,
      uniforms: { uCenter: { value: new Vector3(0.235, 0.236, 0.243) }, uEdge: { value: new Vector3(0.094, 0.095, 0.100) } },
    }));
    backdrop.frustumCulled = false;
    backdrop.renderOrder = -10;
    this.scene.add(backdrop);
  }

  private makeShadowTarget(size: number): WebGLRenderTarget {
    const target = new WebGLRenderTarget(size, size, { minFilter: NearestFilter, magFilter: NearestFilter });
    target.depthTexture = new DepthTexture(size, size, UnsignedIntType);
    target.depthTexture.minFilter = target.depthTexture.magFilter = NearestFilter;
    return target;
  }

  setQuality(high: boolean) {
    const size = high ? 2048 : 1024;
    if (this.shadowTarget.width !== size) {
      this.shadowTarget.dispose();
      this.shadowTarget = this.makeShadowTarget(size);
      this.lights.uShadowMap.value = this.shadowTarget.depthTexture;
      this.lights.uShadowTexel.value = 1 / size;
    }
    this.lights.uShadowPixel.value = (2 * SHADOW_EXTENT) / size;
    this.taps = high ? 12 : 5;
    this.shadowDirty = true;
  }

  setLighting(l: Lighting) {
    const r = resolveLights(l, MAX_LIGHTS);
    const u = this.lights;
    u.uLightCount.value = r.count;
    u.uLightDir.value = r.directions;
    u.uLightColor.value = r.colors;
    u.uLightSharp.value = r.sharpness;
    u.uSky.value = r.sky;
    u.uGround.value = r.ground;
    u.uExposure.value = r.exposure;
    this.castsShadow = r.shadow;
    const target = new Vector3(0, 0.25, 0.01);
    this.shadowCamera.position.copy(r.directions[0]).multiplyScalar(0.8).add(target);
    this.shadowCamera.lookAt(target);
    this.shadowCamera.updateMatrixWorld();
    (u.uShadowMatrix.value as Matrix4).multiplyMatrices(this.shadowCamera.projectionMatrix, this.shadowCamera.matrixWorldInverse);
    this.shadowDirty = true;
  }

  invalidateShadow() {
    this.shadowDirty = true;
  }

  private updateShadow() {
    this.lights.uShadowTaps.value = 0;
    if (this.castsShadow && this.shadowDirty) {
      this.gl.setRenderTarget(this.shadowTarget);
      this.gl.clear();
      this.gl.render(this.shadowScene, this.shadowCamera);
      this.gl.setRenderTarget(null);
    }
    this.shadowDirty = false;
    this.lights.uShadowTaps.value = this.castsShadow ? this.taps : 0;
  }

  resize(width: number, height: number, ratio: number) {
    this.gl.setPixelRatio(ratio);
    this.gl.setSize(width, height, false);
  }

  private pixelAngle(camera: ThreeCamera, height: number): number {
    return 1 / (camera.projectionMatrix.elements[5] * height);
  }

  render(camera: ThreeCamera) {
    this.updateShadow();
    this.lights.uPixel.value = this.pixelAngle(camera, this.canvas.height);
    this.gl.clear();
    this.gl.render(this.scene, camera);
  }

  /** Render off screen and return top-down RGBA rows. */
  capture(camera: ThreeCamera, width: number, height: number): Uint8ClampedArray<ArrayBuffer> {
    this.updateShadow();
    // Twice the size plus multisampling keeps hair and wrinkles clean.
    const scale = Math.max(width, height) <= 2048 ? 2 : 1;
    const [w, h] = [width * scale, height * scale];
    const target = new WebGLRenderTarget(w, h, { samples: 4, type: UnsignedByteType, minFilter: NearestFilter, magFilter: NearestFilter });
    const pixels = new Uint8Array(w * h * 4);
    this.lights.uPixel.value = this.pixelAngle(camera, h);
    try {
      this.gl.setRenderTarget(target);
      this.gl.clear();
      this.gl.render(this.scene, camera);
      this.gl.readRenderTargetPixels(target, 0, 0, w, h, pixels);
    } finally {
      this.gl.setRenderTarget(null);
      target.dispose();
    }
    const out = new Uint8ClampedArray(width * height * 4);
    for (let y = 0; y < height; y++) {
      for (let x = 0; x < width; x++) {
        const to = (y * width + x) * 4;
        for (let c = 0; c < 3; c++) {
          let sum = 0;
          for (let j = 0; j < scale; j++) for (let i = 0; i < scale; i++) sum += pixels[((h - 1 - (y * scale + j)) * w + x * scale + i) * 4 + c];
          out[to + c] = sum / (scale * scale);
        }
        out[to + 3] = 255;
      }
    }
    return out;
  }
}

/** Decode a map without letting the browser touch its values. */
export async function loadTexture(bytes: ArrayBuffer, options: { flip: boolean; repeat?: boolean }): Promise<Texture> {
  const image = await createImageBitmap(new Blob([bytes], { type: "image/png" }), {
    imageOrientation: options.flip ? "flipY" : "none",
    premultiplyAlpha: "none",
    colorSpaceConversion: "none",
  });
  const t = new Texture(image as unknown as HTMLImageElement);
  t.flipY = false;
  t.colorSpace = NoColorSpace;
  t.wrapS = RepeatWrapping;
  t.wrapT = options.repeat ? RepeatWrapping : ClampToEdgeWrapping;
  t.minFilter = LinearMipmapLinearFilter;
  t.magFilter = LinearFilter;
  t.anisotropy = 8;
  t.needsUpdate = true;
  return t;
}

export async function encodePng(pixels: Uint8ClampedArray<ArrayBuffer>, width: number, height: number, draw?: (g: OffscreenCanvasRenderingContext2D) => void) {
  const canvas = new OffscreenCanvas(width, height);
  const g = canvas.getContext("2d", { colorSpace: SRGBColorSpace as PredefinedColorSpace });
  if (!g) throw new Error("2D canvas is unavailable");
  g.putImageData(new ImageData(pixels, width, height), 0, 0);
  draw?.(g);
  return new Uint8Array(await (await canvas.convertToBlob({ type: "image/png" })).arrayBuffer());
}
