import { DataTexture, Matrix4, Vector3 } from "three";
import { api } from "../../backend/api";
import { Bundle } from "../../backend/bundle";
import type { Snapshot } from "../../backend/types";
import type { HeadMesh, ModelMeta } from "../head";
import type { Renderer } from "../renderer";
import { POINTS_WIDTH } from "../shaders/hair";
import { data, floats, StrandMesh, type HairMeta } from "./strands";

interface PoseMeta {
  revision: number;
  moving: boolean;
  placement: number[];
  groups: { id: string; offset: number; guides: number; per: number }[];
}

/** How much of the drawn strands each quality uses. */
const DETAIL = { high: { strands: 1, shadows: 0.5 }, low: { strands: 0.45, shadows: 0.2 } } as const;

/**
 * Keeps the hair on screen in step with the character. Strands of a group are
 * fetched when its settings change; guide poses arrive separately and more
 * often, so combing and motion show at once.
 */
export class HairStage {
  readonly meshes = new Map<string, StrandMesh>();
  readonly placement = new Matrix4();
  /** Called when something new should be drawn. */
  onChange: () => void = () => {};
  onError: (e: unknown) => void = () => {};

  private snapshot: Snapshot | null = null;
  private weights: ArrayLike<number> = [];
  private closed: [number, number] = [0, 0];
  private pose: DataTexture | null = null;
  private poseGroups: PoseMeta["groups"] = [];
  private poseRevision = -1;
  private fetching: Promise<void> | null = null;
  private posing: Promise<void> | null = null;
  /** The character changed while poses were on their way. */
  private stale = false;
  private lastStep = 0;
  private dirty = false;
  private detail: { strands: number; shadows: number } = DETAIL.high;
  private showGuides: string | null = null;
  /** Another motion frame would look different. */
  moving = false;

  constructor(private readonly renderer: Renderer, private readonly model: Bundle<ModelMeta>, private readonly head: HeadMesh) {}

  setQuality(high: boolean) {
    this.detail = high ? DETAIL.high : DETAIL.low;
  }

  /** Show the guides of one group, or none. */
  setGuides(id: string | null) {
    this.showGuides = id;
    this.show();
    this.onChange();
  }

  sync(s: Snapshot) {
    this.snapshot = s;
    for (const [id, mesh] of this.meshes) {
      if (!s.document.hair.some((g) => g.id === id)) {
        this.drop(mesh);
        this.meshes.delete(id);
      }
    }
    this.show();
    void this.fetch();
    if (this.posing) this.stale = true;
    else void this.advance(0);
  }

  private show() {
    const s = this.snapshot;
    if (!s) return;
    const real = s.view.shading === "realistic";
    s.document.hair.forEach((g, i) => {
      const mesh = this.meshes.get(g.id);
      if (!mesh) return;
      const on = real && g.visible && mesh.posable;
      mesh.setLook(g, s.hair[i]);
      mesh.mesh.visible = on;
      // Thin hair on the skin shades it too little to notice.
      mesh.front.visible = mesh.layers.visible = on && (g.area === "scalp" || g.area === "beard" || g.area === "mustache" || g.area === "pelt");
      mesh.guides.visible = this.showGuides === g.id && mesh.posable && g.attach !== "skin";
    });
    this.head.setShades([...this.meshes.values()].filter((m) => m.mesh.visible && m.shade.length).map((m) => m.shade));
    this.renderer.invalidateShadow();
  }

  /** Fetch strands that are out of date, one group at a time. */
  private fetch(): Promise<void> {
    this.fetching ??= (async () => {
      const failed = new Set<string>();
      for (;;) {
        const s = this.snapshot;
        // An agent may keep an edit open for long; only the pointer needs drafts.
        const draft = s?.status.editing != null && s.status.editor === "interface";
        const old = (id: string, key: string) => {
          const have = this.meshes.get(id)?.meta;
          return have?.key !== key || (have.draft && !draft);
        };
        const next = s?.document.hair.findIndex((g, i) => g.visible && !failed.has(g.id + s.hair[i].key) && old(g.id, s.hair[i].key)) ?? -1;
        if (!s || next < 0) break;
        const { id } = s.document.hair[next];
        try {
          const bundle = new Bundle<HairMeta>(await api.hair(id, draft));
          this.replace(id, bundle);
        } catch (e) {
          failed.add(id + s.hair[next].key);
          // The group may be gone by now; that is not worth a message.
          if (this.snapshot?.document.hair.some((g) => g.id === id)) this.onError(e);
        }
      }
    })().finally(() => (this.fetching = null));
    return this.fetching;
  }

  private replace(id: string, bundle: Bundle<HairMeta>) {
    if (!this.snapshot?.document.hair.some((g) => g.id === id)) return;
    const mesh = new StrandMesh(bundle, this.model, this.head, this.renderer.lights);
    const old = this.meshes.get(id);
    // Drafts leave the shade on the skin as it was.
    if (bundle.meta.draft && old) mesh.shade = old.shade;
    this.meshes.set(id, mesh);
    this.renderer.scene.add(mesh.mesh, mesh.guides);
    // Neither the first motion nor a replaced group should wait for shaders.
    for (const quick of [true, false]) {
      mesh.setQuick(quick);
      this.renderer.prepare(mesh.mesh);
    }
    if (old) this.drop(old);
    this.renderer.hairFront.add(mesh.front);
    this.renderer.hairLayers.add(mesh.layers);
    mesh.follow(this.weights, this.closed);
    this.attachPoses();
    this.show();
    this.dirty = true;
    this.onChange();
  }

  private drop(mesh: StrandMesh) {
    this.renderer.scene.remove(mesh.mesh, mesh.guides);
    this.renderer.hairFront.remove(mesh.front);
    this.renderer.hairLayers.remove(mesh.layers);
    mesh.dispose();
  }

  /** Follow a new head shape or expression. */
  follow(weights: ArrayLike<number>, closed: [number, number]) {
    this.weights = weights;
    this.closed = closed;
    for (const mesh of this.meshes.values()) mesh.follow(weights, closed);
    this.dirty = true;
  }

  /** Ask the core for guide poses, `dt` seconds later when hair moves. */
  private advance(dt: number): Promise<void> {
    this.posing ??= (async () => {
      this.receive(new Bundle<PoseMeta>(await api.hairFrame(dt)));
      while (this.stale) {
        this.stale = false;
        this.receive(new Bundle<PoseMeta>(await api.hairFrame(0)));
      }
    })()
      .catch(this.onError)
      .finally(() => (this.posing = null));
    return this.posing;
  }

  private receive(packet: Bundle<PoseMeta>) {
    const { meta } = packet;
    const values = packet.f32("pose");
    const rows = Math.ceil(values.length / 4 / POINTS_WIDTH);
    if (!this.pose || this.pose.image.height < rows) {
      this.pose?.dispose();
      this.pose = data(values.length / 4);
    }
    floats(this.pose).set(values);
    this.pose.needsUpdate = true;
    this.poseGroups = meta.groups;
    this.poseRevision = meta.revision;
    this.moving = meta.moving;
    this.placement.fromArray(meta.placement);
    this.attachPoses();
    this.show();
    this.dirty = true;
    this.onChange();
  }

  private attachPoses() {
    for (const g of this.poseGroups) {
      const mesh = this.meshes.get(g.id);
      if (mesh?.fits(g.guides, g.per) && this.pose) mesh.setPose(this.pose, g.offset);
    }
  }

  /** Ask for the next motion frame. Call once per drawn frame. */
  tick(now: number) {
    if (!this.snapshot?.view.hair.simulate || this.posing) return;
    const dt = Math.min(0.05, (now - this.lastStep) / 1000);
    this.lastStep = now;
    if (dt > 0) void this.advance(dt);
  }

  get simulating(): boolean {
    return this.snapshot?.view.hair.simulate ?? false;
  }

  /**
   * Pose strands on the GPU. Captures ask for more strands than the window
   * with `boost`. `moving` trades detail for speed, and `effort` below 1
   * leaves some strands out.
   */
  update(pixel: number, boost: number, moving: boolean, effort: number): boolean {
    for (const mesh of this.meshes.values()) {
      mesh.setQuick(moving);
      const more = mesh.setDetail(pixel, Math.min(1, this.detail.strands * boost), Math.min(1, this.detail.shadows * boost), effort);
      this.dirty ||= more && mesh.posable;
    }
    if (!this.dirty) return false;
    this.dirty = false;
    for (const mesh of this.meshes.values()) if (mesh.posable) mesh.pose(this.renderer.gl);
    this.renderer.invalidateShadow();
    return true;
  }

  light() {
    for (const mesh of this.meshes.values()) if (mesh.mesh.visible) mesh.light(this.renderer.gl);
  }

  /** Resolves once the hair on screen matches the last snapshot. */
  async ready(): Promise<void> {
    while (this.fetching) await this.fetching;
    if (!this.simulating) {
      while (this.posing) await this.posing;
      if (this.poseRevision >= 0) await this.advance(0);
    }
  }

  /** Middle of the drawn hair, to judge its size on screen. */
  static readonly center = new Vector3(0, 0.3, 0);
}
