import { Vector2, Vector3 } from "three";
import { api } from "../backend/api";
import { Bundle, type GeometryPacket } from "../backend/bundle";
import type { Camera, HairGroup, HandleInfo, Hit, Ray, Snapshot } from "../backend/types";
import { OrbitCamera } from "./camera";
import { Follower } from "./follower";
import { HairStage } from "./hair/stage";
import { HeadMesh, type ModelMeta, type Undercoat } from "./head";
import { drawOverlay, gizmoAt, markerAt, type Marker, type OverlayState } from "./overlay";
import { encodePng, loadTexture, Renderer } from "./renderer";

export type Quality = "high" | "low";

export interface FrameStats {
  frames: number;
  fps: number;
  median: number;
  p95: number;
  width: number;
  height: number;
  /** Share of the hair that was drawn, 0 to 1. */
  effort: number;
}

/** Frame times in ms above which hair is thinned out, and below which it comes back. */
const SLOW = 26;
const FAST = 19;
/** Images averaged while nothing moves. */
const STILL_IMAGES = { high: 24, low: 8 } as const;
/** Images averaged for a capture, and for one of film quality. */
const CAPTURE_IMAGES = 16;
const FILM_IMAGES = 96;

export class Viewport {
  readonly renderer: Renderer;
  readonly camera = new OrbitCamera();
  overlay: OverlayState = { markers: null, active: null, hover: null, brush: null, gizmo: true };
  onStats: (s: { ms: number }) => void = () => {};

  private readonly head: HeadMesh;
  private readonly follower: Follower;
  readonly hair: HairStage;
  private readonly template: Float32Array;
  private readonly handles: { info: HandleInfo; vertex: number }[];
  private snapshot: Snapshot | null = null;
  private weights: Float32Array;
  private target: Float32Array;
  private gaze: [number, number] = [0, 0];
  private easing = 0;
  private quality: Quality = "high";
  private frame = 0;
  /** Images averaged so far of what is on screen. */
  private images = 0;
  /** Share of the hair drawn while the picture changes on every frame. */
  private effort = 1;
  /** Do not try a higher effort before this time. */
  private patience = 0;
  private lastTick = 0;
  /** Frames in a row that showed something new, and when the last one did. */
  private streak = 0;
  private changed = 0;
  private resting = true;
  /** A capture uses the shadow maps and strand poses of the scene. */
  private capturing = false;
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
    this.follower = new Follower(model, this.handles.map((h) => h.vertex), head);
    renderer.scene.add(head.group);
    renderer.shadowScene.add(head.shadow);
    this.hair = new HairStage(renderer, model, head);
    this.hair.onChange = () => {
      this.place();
      this.invalidate();
    };
    renderer.onShadow = () => this.hair.light();
    renderer.setQuality(true);
  }

  get adapter(): string {
    return this.renderer.adapter;
  }

  resize(width: number, height: number) {
    if (this.capturing) return void setTimeout(() => this.resize(width, height), 50);
    this.width = Math.max(1, Math.round(width));
    this.height = Math.max(1, Math.round(height));
    const ratio = this.quality === "high" ? Math.min(devicePixelRatio, 2) : Math.min(devicePixelRatio, 1);
    this.renderer.resize(this.width, this.height, ratio);
    this.overlayCanvas.width = this.width * devicePixelRatio;
    this.overlayCanvas.height = this.height * devicePixelRatio;
    this.camera.apply(this.width / this.height);
    this.images = 0;
    // Setting the size clears the canvas; draw before the browser presents it.
    this.draw(performance.now());
  }

  setQuality(q: Quality) {
    this.quality = q;
    this.renderer.setQuality(q === "high");
    this.head.setDetail(q === "high");
    this.hair.setQuality(q === "high");
    this.renderer.setSamples(q === "high" ? 4 : 2);
    this.resize(this.width, this.height);
  }

  /** Bring the scene to a new state. `ease` animates expression changes. */
  apply(s: Snapshot, geometry: GeometryPacket, ease: boolean) {
    const last = this.snapshot;
    this.snapshot = s;
    this.head.applyGeometry(geometry);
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
    this.pose();
    this.hair.sync(s);
    this.invalidate();
  }

  private applyLook(s: Snapshot) {
    const under = (area: HairGroup["area"], share: number): Undercoat => {
      const at = s.document.hair.findIndex((g) => g.area === area && g.visible);
      if (at < 0 || s.view.shading !== "realistic") return { cover: 0, color: [0, 0, 0] };
      const { shape, weave } = s.document.hair[at];
      // Braids and locks leave the scalp between them bare.
      return { cover: share * Math.min(1, shape.density) * (weave === "none" ? 1 : 0.35), color: s.hair[at].color };
    };
    this.head.setAppearance(s, under("scalp", 0.95), under("pelt", 0.8));
  }

  /** Turn camera and lights around a head that the motion preview moves. */
  private place() {
    if (this.camera.placement.equals(this.hair.placement)) return;
    this.camera.placement.copy(this.hair.placement);
    this.camera.apply();
    this.renderer.setPlacement(this.hair.placement);
  }

  /** Update everything that follows the expression. */
  private pose() {
    const { shapes } = this.model.meta;
    const weight = (name: string) => this.weights[shapes.indexOf(name)];
    this.head.setWeights(this.weights);
    this.head.setGaze(...this.gaze);
    const closed: [number, number] = [weight("eyes_closed_l"), weight("eyes_closed_r")];
    this.follower.update(this.weights, closed);
    this.hair.follow(this.weights, closed);
    const byId = new Map(this.handles.map((h) => [h.info.id, h.vertex]));
    this.head.setLids((id) => this.follower.at(byId.get(id)!));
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
    if (!hit && !this.overlay.brush) return;
    this.overlay.brush = hit ? { hit, radius, hardness, symmetric } : null;
    this.redrawOverlay();
  }

  setGroomCursor(groom: OverlayState["groom"]) {
    if (!groom && !this.overlay.groom) return;
    this.overlay.groom = groom;
    this.redrawOverlay();
  }

  /** Something changed: start a new image. */
  invalidate() {
    this.images = 0;
    this.changed = performance.now();
    this.schedule();
  }

  private schedule() {
    if (!this.frame) this.frame = requestAnimationFrame((now) => this.tick(now));
  }

  private tick(now: number) {
    this.frame = 0;
    if (this.capturing) return;
    const gliding = this.camera.tick(now);
    const easing = this.ease(now);
    if (gliding || easing) this.images = 0;
    this.hair.tick(now);
    this.pace(now, gliding || easing || this.hair.simulating);
    this.draw(now);
    if (!this.resting || this.images < STILL_IMAGES[this.quality]) this.schedule();
  }

  /**
   * Draw less hair while frames take too long. A single change is drawn in
   * full, and the full picture returns soon after things come to rest.
   */
  private pace(now: number, moving: boolean) {
    this.streak = this.images === 0 ? this.streak + 1 : now - this.changed < 180 ? this.streak : 0;
    const resting = !moving && this.streak < 3;
    if (resting && !this.resting) this.images = 0;
    this.resting = resting;
    if (!resting) this.adapt(now);
    this.lastTick = now;
  }

  private adapt(now: number) {
    const gap = now - this.lastTick;
    // Longer gaps are pauses, not slow frames.
    if (gap > 400) return;
    if (gap > SLOW) {
      this.effort = Math.max(0.35, this.effort * Math.max(0.7, 20 / gap));
      this.patience = now + 1500;
    } else if (gap < FAST && now > this.patience) {
      this.effort = Math.min(1, this.effort * 1.05);
    }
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
    this.poseHair(this.renderer.canvas.height, this.camera, 1, !this.resting);
    this.renderer.render(this.camera.three, this.images++, !this.resting);
    this.redrawOverlay();
    this.onStats({ ms: performance.now() - now });
  }

  private redrawOverlay() {
    const g = this.context;
    g.setTransform(devicePixelRatio, 0, 0, devicePixelRatio, 0, 0);
    g.clearRect(0, 0, this.width, this.height);
    drawOverlay(g, this.camera.three, this.overlay, this.width, this.height);
  }

  private poseHair(height: number, camera: OrbitCamera, boost: number, moving: boolean) {
    const distance = camera.three.position.distanceTo(HairStage.center);
    this.hair.update(2 * distance * this.renderer.pixelAngle(camera.three, height), boost, moving, moving ? this.effort : 1);
  }

  /**
   * Render the current state at any size, independent of the window. Film
   * quality draws every strand and averages many more images.
   */
  async capture(width: number, height: number, rig: boolean, film = false): Promise<Uint8Array> {
    await this.hair.ready();
    if (!this.snapshot) throw new Error("the viewport is not ready");
    if (this.easing) {
      this.weights.set(this.target);
      this.gaze = [...this.snapshot.document.expression.gaze];
      this.easing = 0;
      this.pose();
    }
    this.capturing = true;
    try {
      return await this.film(width, height, rig, film, this.snapshot.view.camera);
    } finally {
      this.capturing = false;
      this.invalidate();
    }
  }

  private async film(width: number, height: number, rig: boolean, film: boolean, view: Camera): Promise<Uint8Array> {
    const camera = new OrbitCamera();
    camera.state = view;
    camera.apply(width / height);
    camera.placement.copy(this.hair.placement);
    camera.apply();
    this.poseHair(height * 2, camera, film ? 4 : 2, false);
    const pixels = await this.renderer.capture(camera.three, width, height, film ? FILM_IMAGES : CAPTURE_IMAGES, film);
    const markers = rig ? this.markers() : null;
    return encodePng(pixels, width, height, (g) => {
      if (markers) drawOverlay(g, camera.three, { markers, active: null, hover: null, brush: null, gizmo: false }, width, height);
    });
  }

  /** Orbit for a while with the GPU kept in step and report frame times. */
  async measure(seconds: number): Promise<FrameStats> {
    const start = { ...this.camera.state };
    const gl = this.renderer.gl.getContext();
    const times: number[] = [];
    let effort = 0;
    this.resting = false;
    const pixel = new Uint8Array(4);
    const begun = performance.now();
    let last = await new Promise<number>(requestAnimationFrame);
    while (performance.now() - begun < seconds * 1000) {
      const now = await new Promise<number>(requestAnimationFrame);
      this.camera.state.azimuth = start.azimuth + Math.sin((now - begun) / 700) * 40;
      this.camera.apply();
      this.images = 0;
      this.hair.tick(now);
      this.lastTick = last;
      this.adapt(now);
      effort += this.effort;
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
    return { frames: sorted.length, fps: (sorted.length * 1000) / total, median: sorted[sorted.length >> 1], p95: sorted[Math.floor(sorted.length * 0.95)], width, height, effort: effort / times.length };
  }
}
