import {
  AddEquation, ClampToEdgeWrapping, Color, CustomBlending, DepthTexture, GLSL3, HalfFloatType, LinearFilter, LinearMipmapLinearFilter,
  LinearSRGBColorSpace, Matrix4, Mesh, NearestFilter, NoColorSpace, NoToneMapping, OneMinusSrcAlphaFactor, OrthographicCamera, RepeatWrapping, Scene,
  ShaderMaterial, SRGBColorSpace, SrcAlphaFactor, Texture, UnsignedByteType, UnsignedIntType, Vector3, WebGLRenderer, WebGLRenderTarget,
  type Object3D, type PerspectiveCamera,
} from "three";
import type { Lighting } from "../backend/types";
import type { Uniforms } from "./head";
import { resolveLights, type ResolvedLights } from "./lights";
import { fill, TRIANGLE } from "./pass";
import { averageFragment, backdropFragment, displayFragment, screenVertex, undisplayed } from "./shaders/display";
import { MAX_LIGHTS, SHADOW_DEPTH } from "./shaders/lighting";

const SHADOW_EXTENT = 0.27;
const NEAR = 0.05;

/** Point `i` of a low-discrepancy sequence in the unit square. */
function halton(i: number): [number, number] {
  const digits = (base: number) => {
    let [f, r] = [1, 0];
    for (let n = i; n > 0; n = Math.floor(n / base)) r += (f /= base) * (n % base);
    return r;
  };
  return [digits(2), digits(3)];
}

/**
 * Offset of image `i` in pixels. It reaches into the neighbors with falling
 * weight: averaging over single pixels makes thin diagonal hairs look beaded.
 */
function jitter(i: number): [number, number] {
  const tent = (u: number) => 0.8 * (u < 0.5 ? Math.sqrt(2 * u) - 1 : 1 - Math.sqrt(2 - 2 * u));
  const [x, y] = halton(i);
  return i === 0 ? [0, 0] : [tent(x), tent(y)];
}

/**
 * Owns the WebGL context, the key light's shadow maps and image capture.
 *
 * Surfaces write squeezed linear color into a multisampled target. A still
 * view averages several jittered images; a last pass turns the average into
 * display color.
 */
export class Renderer {
  readonly gl: WebGLRenderer;
  readonly scene = new Scene();
  readonly shadowScene = new Scene();
  /** Hair as the key light sees it: the first strands, then all in layers. */
  readonly hairFront = new Scene();
  readonly hairLayers = new Scene();
  readonly lights: Uniforms;
  readonly adapter: string;
  /** Runs after the shadow maps change, for work that reads them. */
  onShadow: () => void = () => {};
  private readonly shadowCamera = new OrthographicCamera(-SHADOW_EXTENT, SHADOW_EXTENT, SHADOW_EXTENT, -SHADOW_EXTENT, NEAR, NEAR + SHADOW_DEPTH);
  private shadowTarget: WebGLRenderTarget;
  private frontTarget: WebGLRenderTarget;
  private layerTarget: WebGLRenderTarget;
  private frame: WebGLRenderTarget;
  private sum: WebGLRenderTarget;
  private shadowDirty = true;
  private castsShadow = true;
  private taps = 12;
  private resolved: ResolvedLights | null = null;
  private readonly average: ShaderMaterial;
  private readonly display: ShaderMaterial;
  private readonly toHead = new Matrix4();

  constructor(readonly canvas: HTMLCanvasElement) {
    this.gl = new WebGLRenderer({ canvas, antialias: false, depth: false, powerPreference: "high-performance", alpha: false });
    this.gl.toneMapping = NoToneMapping;
    this.gl.outputColorSpace = LinearSRGBColorSpace;
    this.gl.autoClear = false;
    const context = this.gl.getContext();
    if (!context.getExtension("EXT_color_buffer_float")) throw new Error("this graphics driver cannot draw to floating point images");
    const info = context.getExtension("WEBGL_debug_renderer_info");
    this.adapter = String(context.getParameter(info ? info.UNMASKED_RENDERER_WEBGL : context.RENDERER));
    this.shadowTarget = depthTarget(2048);
    this.frontTarget = depthTarget(1024);
    this.layerTarget = layers(1024);
    this.frame = frameTarget(1, 1, 4);
    this.sum = sumTarget(1, 1);
    this.lights = {
      uLightCount: { value: 0 },
      uLightDir: { value: Array.from({ length: MAX_LIGHTS }, () => new Vector3(0, 0, 1)) },
      uLightColor: { value: Array.from({ length: MAX_LIGHTS }, () => new Color()) },
      uLightSharp: { value: new Array<number>(MAX_LIGHTS).fill(8) },
      uSky: { value: new Color() },
      uGround: { value: new Color() },
      uUp: { value: new Vector3(0, 1, 0) },
      uExposure: { value: 1 },
      uNoise: { value: 0 },
      uShadowMap: { value: this.shadowTarget.depthTexture },
      uHairFront: { value: this.frontTarget.depthTexture },
      uHairLayers: { value: this.layerTarget.texture },
      uHairCasts: { value: 0 },
      uShadowMatrix: { value: new Matrix4() },
      uShadowTexel: { value: 1 / 2048 },
      uShadowTaps: { value: 0 },
      uPixel: { value: 0.0003 },
      uShadowPixel: { value: 0.0003 },
    };
    const screen = (fragmentShader: string, uniforms: Uniforms, extra: object = {}) =>
      new ShaderMaterial({ glslVersion: GLSL3, vertexShader: screenVertex, fragmentShader, uniforms, depthTest: false, depthWrite: false, ...extra });
    this.average = screen(averageFragment, { uImage: { value: null }, uShare: { value: 1 } }, {
      transparent: true, blending: CustomBlending, blendEquation: AddEquation, blendSrc: SrcAlphaFactor, blendDst: OneMinusSrcAlphaFactor,
    });
    this.display = screen(displayFragment, { uImage: { value: null } });
    const shown = (r: number, g: number, b: number) => new Vector3(undisplayed(r), undisplayed(g), undisplayed(b));
    const backdrop = new Mesh(TRIANGLE, screen(backdropFragment, {
      uCenter: { value: shown(0.235, 0.236, 0.243) }, uEdge: { value: shown(0.094, 0.095, 0.1) },
    }, { depthTest: true }));
    backdrop.frustumCulled = false;
    // At the far plane and last, to fill only what is left open.
    backdrop.renderOrder = 10;
    this.scene.add(backdrop);
  }

  setQuality(high: boolean) {
    const size = high ? 2048 : 1024;
    if (this.shadowTarget.width !== size) {
      for (const t of [this.shadowTarget, this.frontTarget, this.layerTarget]) t.dispose();
      this.shadowTarget = depthTarget(size);
      this.frontTarget = depthTarget(size / 2);
      this.layerTarget = layers(size / 2);
      this.lights.uShadowMap.value = this.shadowTarget.depthTexture;
      this.lights.uHairFront.value = this.frontTarget.depthTexture;
      this.lights.uHairLayers.value = this.layerTarget.texture;
      this.lights.uShadowTexel.value = 1 / size;
    }
    this.lights.uShadowPixel.value = SHADOW_EXTENT / this.frontTarget.width;
    this.taps = high ? 12 : 6;
    this.shadowDirty = true;
  }

  setLighting(l: Lighting) {
    this.resolved = resolveLights(l, MAX_LIGHTS);
    const [r, u] = [this.resolved, this.lights];
    u.uLightCount.value = r.count;
    u.uLightColor.value = r.colors;
    u.uLightSharp.value = r.sharpness;
    u.uSky.value = r.sky;
    u.uGround.value = r.ground;
    u.uExposure.value = r.exposure;
    this.castsShadow = r.shadow;
    this.aim();
  }

  /** Everything is drawn where the head rests; a moved head turns the lights. */
  setPlacement(head: Matrix4) {
    this.toHead.copy(head).invert();
    this.aim();
  }

  /** `offset` moves the key light within its softbox. */
  private aim(offset?: [number, number]) {
    if (!this.resolved) return;
    const directions = this.resolved.directions.map((d) => d.clone().transformDirection(this.toHead));
    const key = directions[0].clone();
    if (offset) {
      const side = new Vector3().crossVectors(new Vector3(0, 1, 0), key).normalize();
      const spread = 0.8 / Math.sqrt(this.resolved.sharpness[0]);
      key.addScaledVector(side, offset[0] * spread).addScaledVector(new Vector3().crossVectors(key, side), offset[1] * spread).normalize();
    }
    this.lights.uLightDir.value = directions;
    (this.lights.uUp.value as Vector3).set(0, 1, 0).transformDirection(this.toHead);
    const target = new Vector3(0, 0.25, 0.01);
    this.shadowCamera.position.copy(key).multiplyScalar(0.8).add(target);
    this.shadowCamera.lookAt(target);
    this.shadowCamera.updateMatrixWorld();
    (this.lights.uShadowMatrix.value as Matrix4).multiplyMatrices(this.shadowCamera.projectionMatrix, this.shadowCamera.matrixWorldInverse);
    this.shadowDirty = true;
  }

  /** Compile the shaders of an object that is about to be drawn. */
  prepare(object: Object3D) {
    this.gl.compile(object, this.shadowCamera, this.scene);
  }

  invalidateShadow() {
    this.shadowDirty = true;
  }

  private updateShadow() {
    if (!this.shadowDirty) return;
    this.shadowDirty = false;
    const hair = this.castsShadow && this.hairFront.children.some((m) => m.visible);
    const draw = (scene: Scene, target: WebGLRenderTarget) => {
      this.gl.setRenderTarget(target);
      this.gl.setClearColor(0, 0);
      this.gl.clear();
      this.gl.render(scene, this.shadowCamera);
      this.gl.setRenderTarget(null);
    };
    if (this.castsShadow) draw(this.shadowScene, this.shadowTarget);
    if (hair) {
      draw(this.hairFront, this.frontTarget);
      draw(this.hairLayers, this.layerTarget);
    }
    this.lights.uShadowTaps.value = this.castsShadow ? this.taps : 0;
    this.lights.uHairCasts.value = hair ? 1 : 0;
    this.onShadow();
  }

  resize(width: number, height: number, ratio: number) {
    this.gl.setPixelRatio(ratio);
    this.gl.setSize(width, height, false);
    const { width: w, height: h } = this.canvas;
    this.frame.setSize(w, h);
    this.sum.setSize(w, h);
  }

  setSamples(samples: number) {
    if (this.frame.samples === samples) return;
    const { width, height } = this.frame;
    this.frame.dispose();
    this.frame = frameTarget(width, height, samples);
  }

  /** Half the width of a pixel at a distance of one meter. */
  pixelAngle(camera: PerspectiveCamera, height: number): number {
    return 1 / (camera.projectionMatrix.elements[5] * height);
  }

  /** Draw image `index` of a view. */
  private draw(camera: PerspectiveCamera, index: number, frame: WebGLRenderTarget, taps: number) {
    this.updateShadow();
    this.lights.uShadowTaps.value = this.castsShadow ? taps : 0;
    const { width, height } = frame;
    this.lights.uPixel.value = this.pixelAngle(camera, height);
    this.lights.uNoise.value = index % 64;
    const [x, y] = jitter(index);
    camera.setViewOffset(width, height, x, y, width, height);
    this.gl.setRenderTarget(frame);
    this.gl.clear();
    this.gl.render(this.scene, camera);
    this.gl.setRenderTarget(null);
    camera.clearViewOffset();
  }

  /** Add image `index` of a still view to the running average. */
  private accumulate(camera: PerspectiveCamera, index: number, frame: WebGLRenderTarget, sum: WebGLRenderTarget) {
    this.draw(camera, index, frame, this.taps);
    this.average.uniforms.uImage.value = frame.texture;
    this.average.uniforms.uShare.value = 1 / (index + 1);
    fill(this.gl, this.average, sum);
  }

  /**
   * Draw to the window. Each further `index` refines the same view; a moving
   * view is a single image with coarser shadows.
   */
  render(camera: PerspectiveCamera, index: number, moving: boolean) {
    if (moving) this.draw(camera, 0, this.frame, this.taps / 2);
    else this.accumulate(camera, index, this.frame, this.sum);
    this.display.uniforms.uImage.value = (moving ? this.frame : this.sum).texture;
    fill(this.gl, this.display, null);
  }

  /**
   * Render off screen and return top-down RGBA rows. `soft` spreads the key
   * light over its real size, for shadows that blur with distance. Nothing
   * else may draw until it is done.
   */
  async capture(camera: PerspectiveCamera, width: number, height: number, images: number, soft: boolean): Promise<Uint8ClampedArray<ArrayBuffer>> {
    const [frame, sum] = [frameTarget(width, height, 4), sumTarget(width, height)];
    const out = new WebGLRenderTarget(width, height, { type: UnsignedByteType, depthBuffer: false });
    const pixels = new Uint8Array(width * height * 4);
    try {
      for (let i = 0; i < images; i++) {
        if (soft) {
          const [x, y] = halton(i + 1);
          const [r, a] = [Math.sqrt(x), y * 2 * Math.PI];
          this.aim([r * Math.cos(a), r * Math.sin(a)]);
        }
        this.accumulate(camera, i, frame, sum);
        // Keep the window responsive during long captures.
        if (i % 8 === 7) await new Promise((done) => setTimeout(done));
      }
      this.display.uniforms.uImage.value = sum.texture;
      fill(this.gl, this.display, out);
      this.gl.readRenderTargetPixels(out, 0, 0, width, height, pixels);
    } finally {
      for (const t of [frame, sum, out]) t.dispose();
      if (soft) this.aim();
    }
    const rows = new Uint8ClampedArray(pixels.length);
    for (let y = 0; y < height; y++) rows.set(pixels.subarray((height - 1 - y) * width * 4, (height - y) * width * 4), y * width * 4);
    for (let i = 3; i < rows.length; i += 4) rows[i] = 255;
    return rows;
  }
}

function depthTarget(size: number): WebGLRenderTarget {
  const target = new WebGLRenderTarget(size, size, { minFilter: NearestFilter, magFilter: NearestFilter });
  target.depthTexture = new DepthTexture(size, size, UnsignedIntType);
  target.depthTexture.minFilter = target.depthTexture.magFilter = NearestFilter;
  return target;
}

const layers = (size: number) => new WebGLRenderTarget(size, size, { type: HalfFloatType, depthBuffer: false, minFilter: LinearFilter, magFilter: LinearFilter });

const frameTarget = (width: number, height: number, samples: number) =>
  new WebGLRenderTarget(width, height, { type: HalfFloatType, samples, minFilter: NearestFilter, magFilter: NearestFilter });

const sumTarget = (width: number, height: number) =>
  new WebGLRenderTarget(width, height, { type: HalfFloatType, depthBuffer: false, minFilter: NearestFilter, magFilter: NearestFilter });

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
