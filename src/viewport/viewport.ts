import { Vector2, Vector3 } from "three";
import { api } from "../backend/api";
import { Bundle, type GeometryPacket } from "../backend/bundle";
import type { Camera, HandleInfo, Hit, Ray, Snapshot } from "../backend/types";
import { OrbitCamera } from "./camera";
import { Follower } from "./follower";
import { HeadMesh, type ModelMeta } from "./head";
import { drawOverlay, gizmoAt, markerAt, type Marker, type OverlayState } from "./overlay";
import { encodePng, loadTexture, Renderer } from "./renderer";
import { Hair, RootedStrands, type HairMeta } from "./strands";

export type Quality = "high" | "low";

export interface FrameStats {
  frames: number;
  fps: number;
  median: number;
  p95: number;
  width: number;
  height: number;
}

/** How much of the scalp a hairstyle leaves to the painted base. */
const SCALP: Record<string, number> = { none: 0, buzz: 0.55, crop: 0.8, side_part: 0.8, bob: 0.9, long: 0.9, bun: 0.95, curls: 0.9 };

export class Viewport {
  readonly renderer: Renderer;
  readonly camera = new OrbitCamera();
  overlay: OverlayState = { markers: null, active: null, hover: null, brush: null, gizmo: true };
  onStats: (s: { ms: number }) => void = () => {};

  private readonly head: HeadMesh;
  private readonly follower: Follower;
  private readonly lashes: RootedStrands;
  private readonly brows = new Map<string, RootedStrands>();
  private hair: Hair | null = null;
  private wantedHair = "none";
  private readonly template: Float32Array;
  private readonly handles: { info: HandleInfo; vertex: number }[];
  private snapshot: Snapshot | null = null;
  private weights: Float32Array;
  private target: Float32Array;
  private gaze: [number, number] = [0, 0];
  private easing = 0;
  private quality: Quality = "high";
  private frame = 0;
  private width = 1;
  private height = 1;
  private readonly context: CanvasRenderingContext2D;

  static async create(canvas: HTMLCanvasElement, overlay: HTMLCanvasElement, handles: HandleInfo[]): Promise<Viewport> {
    const renderer = new Renderer(canvas);
    const map = (name: string, flip = true, repeat = false) => api.texture(name).then((b) => loadTexture(b, { flip, repeat }));
    const [model, ...maps] = await Promise.all([
      api.model().then((b) => new Bundle<ModelMeta>(b)),
      map("skin_tissue"), map("skin_surface"), map("skin_normal"),
      map("bust_tissue"), map("bust_surface"), map("bust_normal"),
      map("pores", false, true), map("iris", false),
    ]);
    const [a, b, c, d, e, f, pores, iris] = maps;
    const head = new HeadMesh(model, renderer.lights, { skin: [a, b, c], bust: [d, e, f], pores, iris });
    return new Viewport(renderer, model, head, overlay, handles);
  }

  private constructor(renderer: Renderer, private readonly model: Bundle<ModelMeta>, head: HeadMesh, private readonly overlayCanvas: HTMLCanvasElement, handles: HandleInfo[]) {
    this.renderer = renderer;
    this.head = head;
    this.context = overlayCanvas.getContext("2d")!;
    this.template = model.f32("template");
    const { meta } = model;
    this.weights = new Float32Array(meta.shapes.length);
    this.target = new Float32Array(meta.shapes.length);
    this.handles = handles.map((info) => ({ info, vertex: meta.handles.find((h) => h.id === info.id)!.vertex }));
    const followed = [...this.handles.map((h) => h.vertex), ...meta.strands.flatMap((s) => [...model.u16(`${s.id}.root`)])];
    this.follower = new Follower(model, followed, head);
    renderer.scene.add(head.group);
    renderer.shadowScene.add(head.shadow);
    const strands = (id: string) => {
      const s = new RootedStrands(model, meta.strands.find((x) => x.id === id)!, this.follower, renderer.lights);
      renderer.scene.add(s.ribbons.mesh);
      return s;
    };
    this.lashes = strands("lashes");
    (this.lashes.ribbons.uniforms.uColor.value as Vector3).set(0.008, 0.006, 0.005);
    for (const s of meta.strands) if (s.kind === "brows") this.brows.set(s.id, strands(s.id));
    renderer.setQuality(true);
  }

  get adapter(): string {
    return this.renderer.adapter;
  }

  resize(width: number, height: number) {
    this.width = Math.max(1, Math.round(width));
    this.height = Math.max(1, Math.round(height));
    const ratio = this.quality === "high" ? Math.min(devicePixelRatio, 2) : Math.min(devicePixelRatio, 1);
    this.renderer.resize(this.width, this.height, ratio);
    this.overlayCanvas.width = this.width * devicePixelRatio;
    this.overlayCanvas.height = this.height * devicePixelRatio;
    this.camera.apply(this.width / this.height);
    // Setting the size clears the canvas; draw before the browser presents it.
    this.draw(performance.now());
  }

  setQuality(q: Quality) {
    this.quality = q;
    this.renderer.setQuality(q === "high");
    this.head.setDetail(q === "high");
    this.hair?.setDensity(q === "high" ? 1 : 0.5);
    this.resize(this.width, this.height);
  }

  /** Bring the scene to a new state. `ease` animates expression changes. */
  apply(s: Snapshot, geometry: GeometryPacket, ease: boolean) {
    const last = this.snapshot;
    this.snapshot = s;
    const moved = this.head.applyGeometry(geometry);
    this.target = Float32Array.from(s.weights);
    if (!last || !ease) {
      this.weights.set(this.target);
      this.gaze = [...s.document.expression.gaze];
      this.easing = 0;
    } else if (this.target.some((w, i) => Math.abs(w - this.weights[i]) > 1e-4) || s.document.expression.gaze.some((g, i) => Math.abs(g - this.gaze[i]) > 0.01)) {
      this.easing = performance.now();
    }
    if (!last || last.document.configuration !== s.document.configuration) this.head.setConfiguration(s.document.configuration);
    if (!last || last.view.shading !== s.view.shading) this.head.setShading(s.view.shading);
    if (!last || JSON.stringify(last.view.lighting) !== JSON.stringify(s.view.lighting)) this.renderer.setLighting(s.view.lighting);
    if (!last) this.camera.go(s.view.camera, 0, false);
    this.applyLook(s);
    if (moved) this.hair?.follow(this.head);
    this.pose();
    this.invalidate();
  }

  private applyLook(s: Snapshot) {
    const look = s.document.appearance;
    const real = s.view.shading === "realistic";
    this.head.setAppearance(s, real ? (SCALP[look.hair_style] ?? 0.9) : 0);
    this.lashes.ribbons.mesh.visible = real && look.lash_length > 0;
    for (const [id, b] of this.brows) {
      b.ribbons.mesh.visible = real && id === `brow_${look.brow_style}` && look.brow_density > 0;
      b.ribbons.mesh.geometry.instanceCount = Math.floor(b.ribbons.count * look.brow_density);
      (b.ribbons.uniforms.uColor.value as Vector3).fromArray(s.hairColor).multiplyScalar(0.8);
      b.ribbons.uniforms.uGray.value = look.hair_gray * 0.6;
      b.ribbons.uniforms.uOpacity.value = 0.85;
    }
    if (look.hair_style !== this.wantedHair) {
      this.wantedHair = look.hair_style;
      void this.loadHair(look.hair_style);
    }
    if (this.hair) {
      const u = this.hair.ribbons.uniforms;
      (u.uColor.value as Vector3).fromArray(s.hairColor);
      u.uGray.value = look.hair_gray;
      this.hair.ribbons.mesh.visible = this.hair.ribbons.shadow.visible = real && this.hair.id === look.hair_style;
      this.renderer.invalidateShadow();
    }
  }

  private hairReady: Promise<void> = Promise.resolve();

  private loadHair(id: string): Promise<void> {
    this.hairReady = (async () => {
      const next = id === "none" ? null : new Hair(new Bundle<HairMeta>(await api.hair(id)), this.renderer.lights, this.template);
      if (this.wantedHair !== id) return next?.ribbons.dispose();
      if (this.hair) {
        this.renderer.scene.remove(this.hair.ribbons.mesh);
        this.renderer.shadowScene.remove(this.hair.ribbons.shadow);
        this.hair.ribbons.dispose();
      }
      this.hair = next;
      if (next) {
        next.setDensity(this.quality === "high" ? 1 : 0.5);
        next.follow(this.head);
        this.renderer.scene.add(next.ribbons.mesh);
        this.renderer.shadowScene.add(next.ribbons.shadow);
      }
      if (this.snapshot) this.applyLook(this.snapshot);
      this.renderer.invalidateShadow();
      this.invalidate();
    })();
    return this.hairReady;
  }

  /** Update everything that follows the expression. */
  private pose() {
    const { shapes } = this.model.meta;
    const weight = (name: string) => this.weights[shapes.indexOf(name)];
    this.head.setWeights(this.weights);
    this.head.setGaze(...this.gaze);
    this.follower.update(this.weights, [weight("eyes_closed_l"), weight("eyes_closed_r")]);
    const byId = new Map(this.handles.map((h) => [h.info.id, h.vertex]));
    this.head.setLids((id) => this.follower.at(byId.get(id)!));
    const look = this.snapshot!.document.appearance;
    this.lashes.update(look.lash_length);
    this.brows.get(`brow_${look.brow_style}`)?.update(1);
    this.renderer.invalidateShadow();
    if (this.overlay.markers) this.overlay.markers = this.markers();
  }

  markers(): Marker[] {
    return this.handles.map(({ info, vertex }) => {
      const position = this.follower.at(vertex);
      return { id: info.id, side: info.side, position, normal: this.normalAt(vertex, position) };
    });
  }

  private normalAt(vertex: number, p: Vector3): Vector3 {
    // Facing only needs a rough direction: away from the axis of the head.
    const t = this.template;
    return new Vector3(t[vertex * 3], t[vertex * 3 + 1], t[vertex * 3 + 2]).sub(new Vector3(0, p.y, 0.01)).setY(0).normalize();
  }

  showRig(on: boolean) {
    this.overlay.markers = on ? this.markers() : null;
    this.invalidate();
  }

  handlePosition(id: string): Vector3 {
    return this.follower.at(this.handles.find((h) => h.info.id === id)!.vertex);
  }

  lookFrom(camera: Camera, animate: boolean) {
    this.camera.go(camera, performance.now(), animate);
    this.invalidate();
  }

  rayAt(x: number, y: number): Ray {
    return this.camera.ray(new Vector2((x / this.width) * 2 - 1, 1 - (y / this.height) * 2));
  }

  handleAt(x: number, y: number): string | null {
    return this.overlay.markers ? markerAt(this.camera.three, this.overlay.markers, x, y, this.width, this.height) : null;
  }

  gizmoAt(x: number, y: number) {
    return this.overlay.gizmo ? gizmoAt(this.camera.three, x, y, this.width) : null;
  }

  /** World displacement of a pointer move in the camera plane through `at`. */
  dragVector(at: Vector3, dx: number, dy: number): Vector3 {
    const c = this.camera.three;
    const depth = -at.clone().applyMatrix4(c.matrixWorldInverse).z;
    const scale = (2 * depth * Math.tan((c.fov * Math.PI) / 360)) / this.height;
    const right = new Vector3().setFromMatrixColumn(c.matrixWorld, 0);
    const up = new Vector3().setFromMatrixColumn(c.matrixWorld, 1);
    return right.multiplyScalar(dx * scale).addScaledVector(up, -dy * scale);
  }

  setBrushCursor(hit: Hit | null, radius: number, hardness: number, symmetric: boolean) {
    this.overlay.brush = hit ? { hit, radius, hardness, symmetric } : null;
    this.invalidate();
  }

  invalidate() {
    if (!this.frame) this.frame = requestAnimationFrame((now) => this.tick(now));
  }

  private tick(now: number) {
    this.frame = 0;
    const gliding = this.camera.tick(now);
    const easing = this.ease(now);
    this.draw(now);
    if (gliding || easing) this.invalidate();
  }

  private ease(now: number): boolean {
    if (!this.easing) return false;
    const u = Math.min(1, Math.max(0, (now - this.easing) / 180));
    const k = u >= 1 ? 1 : 0.22 + 0.5 * u;
    this.weights.forEach((w, i) => (this.weights[i] = w + (this.target[i] - w) * k));
    const gaze = this.snapshot!.document.expression.gaze;
    this.gaze = [this.gaze[0] + (gaze[0] - this.gaze[0]) * k, this.gaze[1] + (gaze[1] - this.gaze[1]) * k];
    if (u >= 1) this.easing = 0;
    this.pose();
    return u < 1;
  }

  private draw(now: number) {
    if (!this.snapshot) return;
    this.renderer.render(this.camera.three);
    const g = this.context;
    g.setTransform(devicePixelRatio, 0, 0, devicePixelRatio, 0, 0);
    g.clearRect(0, 0, this.width, this.height);
    drawOverlay(g, this.camera.three, this.overlay, this.width, this.height);
    this.onStats({ ms: performance.now() - now });
  }

  /** Render the current state at any size, independent of the window. */
  async capture(width: number, height: number, rig: boolean): Promise<Uint8Array> {
    await this.hairReady;
    if (!this.snapshot) throw new Error("the viewport is not ready");
    if (this.easing) {
      this.weights.set(this.target);
      this.gaze = [...this.snapshot.document.expression.gaze];
      this.easing = 0;
      this.pose();
    }
    const camera = new OrbitCamera();
    camera.state = this.snapshot.view.camera;
    camera.apply(width / height);
    const pixels = this.renderer.capture(camera.three, width, height);
    const markers = rig ? this.markers() : null;
    this.invalidate();
    return encodePng(pixels, width, height, (g) => {
      if (markers) drawOverlay(g, camera.three, { markers, active: null, hover: null, brush: null, gizmo: false }, width, height);
    });
  }

  /** Orbit for a while with the GPU kept in step and report frame times. */
  async measure(seconds: number): Promise<FrameStats> {
    const start = { ...this.camera.state };
    const gl = this.renderer.gl.getContext();
    const times: number[] = [];
    const pixel = new Uint8Array(4);
    const begun = performance.now();
    let last = await new Promise<number>(requestAnimationFrame);
    while (performance.now() - begun < seconds * 1000) {
      const now = await new Promise<number>(requestAnimationFrame);
      this.camera.state.azimuth = start.azimuth + Math.sin((now - begun) / 700) * 40;
      this.camera.apply();
      this.draw(now);
      // Reading a pixel waits for the GPU, so slow frames are not hidden.
      gl.readPixels(0, 0, 1, 1, gl.RGBA, gl.UNSIGNED_BYTE, pixel);
      times.push(now - last);
      last = now;
    }
    this.camera.go(start, 0, false);
    this.invalidate();
    const sorted = times.slice(1).sort((a, b) => a - b);
    const total = sorted.reduce((a, b) => a + b, 0);
    const { width, height } = this.renderer.canvas;
    return { frames: sorted.length, fps: (sorted.length * 1000) / total, median: sorted[sorted.length >> 1], p95: sorted[Math.floor(sorted.length * 0.95)], width, height };
  }
}
