import { Matrix4, PerspectiveCamera, Quaternion, Vector2, Vector3 } from "three";
import type { Camera, Ray } from "../backend/types";
import { direction } from "./lights";

const clamp = (x: number, lo: number, hi: number) => Math.min(hi, Math.max(lo, x));
const wrap = (a: number) => ((((a + 180) % 360) + 360) % 360) - 180;

/** Orbit camera in the terms the core stores: angles, distance and target. */
export class OrbitCamera {
  readonly three = new PerspectiveCamera(26, 1, 0.02, 12);
  state: Camera = { azimuth: 0, elevation: 0, distance: 1, target: [0, 0.27, 0.02], fov: 26 };
  /**
   * Where a motion preview has moved the head. Everything is drawn relative to
   * the head, so the camera moves the other way.
   */
  readonly placement = new Matrix4();
  private from: Camera | null = null;
  private to: Camera | null = null;
  private started = 0;

  /** Move to `next`, gliding there when `animate` is set. */
  go(next: Camera, now: number, animate: boolean) {
    if (!animate) {
      this.state = { ...next, target: [...next.target] };
      this.to = null;
    } else {
      this.from = { ...this.state, azimuth: wrap(this.state.azimuth) };
      this.to = { ...next, target: [...next.target], azimuth: this.from.azimuth + wrap(next.azimuth - this.from.azimuth) };
      this.started = now;
    }
    this.apply();
  }

  /** Advance the glide; returns true while moving. */
  tick(now: number): boolean {
    if (!this.to || !this.from) return false;
    const u = clamp((now - this.started) / 280, 0, 1);
    const s = u * u * (3 - 2 * u);
    const [a, b] = [this.from, this.to];
    const mix = (x: number, y: number) => x + (y - x) * s;
    this.state = {
      azimuth: mix(a.azimuth, b.azimuth),
      elevation: mix(a.elevation, b.elevation),
      distance: Math.exp(mix(Math.log(a.distance), Math.log(b.distance))),
      fov: mix(a.fov, b.fov),
      target: [mix(a.target[0], b.target[0]), mix(a.target[1], b.target[1]), mix(a.target[2], b.target[2])],
    };
    if (u >= 1) this.to = null;
    this.apply();
    return this.to !== null;
  }

  orbit(dx: number, dy: number) {
    this.to = null;
    this.state.azimuth = wrap(this.state.azimuth - dx * 0.4);
    this.state.elevation = clamp(this.state.elevation + dy * 0.4, -85, 85);
    this.apply();
  }

  pan(dx: number, dy: number, height: number) {
    this.to = null;
    const scale = (2 * this.state.distance * Math.tan((this.state.fov * Math.PI) / 360)) / height;
    const right = new Vector3().setFromMatrixColumn(this.three.matrixWorld, 0).transformDirection(this.placement);
    const up = new Vector3().setFromMatrixColumn(this.three.matrixWorld, 1).transformDirection(this.placement);
    const t = new Vector3(...this.state.target).addScaledVector(right, -dx * scale).addScaledVector(up, dy * scale);
    this.state.target = [clamp(t.x, -0.6, 0.6), clamp(t.y, -0.4, 0.8), clamp(t.z, -0.6, 0.6)];
    this.apply();
  }

  zoom(steps: number) {
    this.to = null;
    this.state.distance = clamp(this.state.distance * 1.12 ** steps, 0.08, 5);
    this.apply();
  }

  apply(aspect = this.three.aspect) {
    const { azimuth, elevation, distance, target, fov } = this.state;
    const c = this.three;
    c.aspect = aspect;
    c.fov = fov;
    c.near = Math.max(0.01, distance - 0.6);
    c.far = distance + 1.6;
    c.position.copy(direction(azimuth, elevation)).multiplyScalar(distance).add(new Vector3(...target));
    c.lookAt(...target);
    c.updateProjectionMatrix();
    c.updateMatrix();
    c.matrix.premultiply(this.placement.clone().invert()).decompose(c.position, c.quaternion as Quaternion, c.scale);
    c.updateMatrixWorld();
  }

  ray(ndc: Vector2): Ray {
    const origin = this.three.position;
    const d = new Vector3(ndc.x, ndc.y, 0.5).unproject(this.three).sub(origin).normalize();
    return { origin: origin.toArray(), direction: d.toArray() };
  }
}
