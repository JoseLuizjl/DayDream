import { DataUtils, Vector3, type Vector4 } from "three";
import type { Bundle } from "../backend/bundle";
import type { HeadMesh, ModelMeta } from "./head";

/**
 * Poses a small set of model vertices on the CPU with the same rules as the
 * vertex shader. Lashes, brows and rig handles ride on them.
 */
export class Follower {
  readonly posed: Float32Array;
  private readonly slot = new Map<number, number>();
  private readonly vertices: Int32Array;
  /** Per shape: slots and deltas in meters. */
  private readonly deltas: { slots: Int32Array; values: Float32Array }[] = [];
  private readonly guard: Float32Array;

  constructor(model: Bundle<ModelMeta>, vertices: Iterable<number>, private readonly head: HeadMesh) {
    const { meta } = model;
    this.vertices = Int32Array.from(new Set(vertices));
    this.vertices.forEach((v, i) => this.slot.set(v, i));
    this.posed = new Float32Array(this.vertices.length * 3);
    const all = model.f32("guard");
    this.guard = Float32Array.from(this.vertices, (v) => all[v]);

    const [a, t, raw] = [model.u16("a"), model.f32("t"), model.u16("morph.position")];
    const texel = new Int32Array(this.vertices.length).fill(-1);
    for (let i = 0; i < meta.renderVertices; i++) {
      const s = t[i] === 0 ? this.slot.get(a[i]) : undefined;
      if (s !== undefined && texel[s] < 0) texel[s] = i;
    }
    const layer = meta.morphWidth * meta.morphRows * 4;
    for (let k = 0; k < meta.shapes.length; k++) {
      const slots: number[] = [];
      const values: number[] = [];
      texel.forEach((i, s) => {
        if (i < 0) return;
        const at = k * layer + i * 4;
        if (!(raw[at] | raw[at + 1] | raw[at + 2])) return;
        slots.push(s);
        for (let c = 0; c < 3; c++) values.push(DataUtils.fromHalfFloat(raw[at + c]) * 1e-3);
      });
      this.deltas.push({ slots: Int32Array.from(slots), values: Float32Array.from(values) });
    }
  }

  index(vertex: number): number {
    const s = this.slot.get(vertex);
    if (s === undefined) throw new Error(`vertex ${vertex} is not followed`);
    return s;
  }

  at(vertex: number, out = new Vector3()): Vector3 {
    return out.fromArray(this.posed, this.index(vertex) * 3);
  }

  update(weights: ArrayLike<number>, closed: [number, number]) {
    const { rest } = this.head;
    this.vertices.forEach((v, s) => {
      for (let c = 0; c < 3; c++) this.posed[s * 3 + c] = rest[v * 3 + c];
    });
    this.deltas.forEach(({ slots, values }, k) => {
      const w = weights[k];
      if (Math.abs(w) < 1e-4) return;
      for (let i = 0; i < slots.length; i++) for (let c = 0; c < 3; c++) this.posed[slots[i] * 3 + c] += values[i * 3 + c] * w;
    });
    const step = (lo: number, hi: number, x: number) => {
      const u = Math.min(1, Math.max(0, (x - lo) / (hi - lo)));
      return u * u * (3 - 2 * u);
    };
    for (let s = 0; s < this.guard.length; s++) {
      const g = this.guard[s];
      if (g === 0) continue;
      const eye: Vector4 = this.head.eyes[g > 0 ? 0 : 1];
      const at = s * 3;
      const d = [this.posed[at] - eye.x, this.posed[at + 1] - eye.y, this.posed[at + 2] - eye.z];
      const length = Math.hypot(d[0], d[1], d[2]);
      const clear = eye.w * (Math.abs(g) + 0.105 * step(0.9, 0.985, d[2] / length) * step(0, 0.3, closed[g > 0 ? 0 : 1]));
      if (length < clear) {
        const k = clear / length;
        this.posed[at] = eye.x + d[0] * k;
        this.posed[at + 1] = eye.y + d[1] * k;
        this.posed[at + 2] = eye.z + d[2] * k;
      }
    }
  }
}
