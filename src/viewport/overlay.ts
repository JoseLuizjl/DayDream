import { Vector3, type PerspectiveCamera } from "three";
import type { Hit } from "../backend/types";

type G = CanvasRenderingContext2D | OffscreenCanvasRenderingContext2D;

/** Curves drawn through the rig handles, by side suffix. */
const SIDED_CURVES = [
  ["brow_inner", "brow_mid", "brow_outer"],
  ["eye_inner", "lid_upper", "eye_outer", "lid_lower", "eye_inner"],
  ["temple", "cheekbone", "jaw_angle", "jaw", "chin_side"],
  ["cheek_inner", "cheek"],
  ["forehead_side", "temple"],
];
const CENTER_CURVES = [
  ["forehead", "glabella", "nose_bridge", "nose_ridge", "nose_tip", "nose_base"],
  ["nose_ala_l", "nose_base", "nose_ala_r"],
  ["mouth_corner_l", "lip_upper_l", "lip_upper_mid", "lip_upper_r", "mouth_corner_r"],
  ["mouth_corner_l", "lip_lower_l", "lip_lower_mid", "lip_lower_r", "mouth_corner_r"],
  ["chin_side_l", "chin", "chin_side_r"],
  ["forehead_side_l", "forehead", "forehead_side_r"],
];

const COLORS = { left: "#7fa8c9", right: "#cf7f6b", center: "#d9b36a" } as const;
const COPPER = "#d08a5c";
const HEAD_CENTER = new Vector3(0, 0.3, 0);

export interface Marker {
  id: string;
  side: "left" | "right" | "center";
  position: Vector3;
  normal: Vector3;
}

export interface OverlayState {
  markers: Marker[] | null;
  active: string | null;
  hover: string | null;
  brush: { hit: Hit; radius: number; hardness: number; symmetric: boolean } | null;
  /** Groom brushes reach through the hair, so they show as a plain circle. */
  groom?: { x: number; y: number; radius: number } | null;
  gizmo: boolean;
}

interface Point {
  x: number;
  y: number;
  facing: number;
}

export function project(camera: PerspectiveCamera, p: Vector3, width: number, height: number): [number, number] {
  const q = p.clone().project(camera);
  return [((q.x + 1) / 2) * width, ((1 - q.y) / 2) * height];
}

const AXES: { label: string; axis: Vector3; color: string }[] = [
  { label: "X", axis: new Vector3(1, 0, 0), color: "#c4705c" },
  { label: "Y", axis: new Vector3(0, 1, 0), color: "#8da563" },
  { label: "Z", axis: new Vector3(0, 0, 1), color: "#6b93b8" },
];
const GIZMO = { size: 30, margin: 48 };

export function gizmoAt(camera: PerspectiveCamera, x: number, y: number, width: number): "front" | "back" | "left_profile" | "right_profile" | null {
  for (const [axis, sign, preset] of [[2, 1, "front"], [2, -1, "back"], [0, 1, "left_profile"], [0, -1, "right_profile"]] as const) {
    const d = AXES[axis].axis.clone().multiplyScalar(sign).transformDirection(camera.matrixWorldInverse);
    if (Math.hypot(width - GIZMO.margin + d.x * GIZMO.size - x, GIZMO.margin - d.y * GIZMO.size - y) < 9) return preset;
  }
  return null;
}

function drawGizmo(g: G, camera: PerspectiveCamera, width: number) {
  const [cx, cy] = [width - GIZMO.margin, GIZMO.margin];
  const ends = AXES.flatMap(({ label, axis, color }) =>
    [1, -1].map((sign) => ({ label, color, sign, d: axis.clone().multiplyScalar(sign).transformDirection(camera.matrixWorldInverse) })),
  ).sort((a, b) => a.d.z - b.d.z);
  for (const { label, color, sign, d } of ends) {
    const [x, y] = [cx + d.x * GIZMO.size, cy - d.y * GIZMO.size];
    g.globalAlpha = 0.55 + 0.45 * (d.z * 0.5 + 0.5);
    g.strokeStyle = g.fillStyle = color;
    g.lineWidth = 1.5;
    g.beginPath();
    if (sign > 0) {
      g.moveTo(cx, cy);
      g.lineTo(x, y);
      g.stroke();
      g.beginPath();
      g.arc(x, y, 7, 0, 7);
      g.fill();
      g.fillStyle = "#17181a";
      g.font = "600 9px 'Inter Variable', sans-serif";
      g.textAlign = "center";
      g.textBaseline = "middle";
      g.fillText(label, x, y + 0.5);
    } else {
      g.arc(x, y, 4, 0, 7);
      g.stroke();
    }
  }
  g.globalAlpha = 1;
}

function curve(g: G, points: Point[], color: string) {
  for (let i = 0; i + 1 < points.length; i++) {
    const [a, b, c, d] = [points[Math.max(i - 1, 0)], points[i], points[i + 1], points[Math.min(i + 2, points.length - 1)]];
    const facing = Math.min(b.facing, c.facing);
    if (facing <= 0.02) continue;
    g.globalAlpha = Math.min(1, facing * 3) * 0.75;
    g.strokeStyle = color;
    g.lineWidth = 1.25;
    g.beginPath();
    g.moveTo(b.x, b.y);
    g.bezierCurveTo(b.x + (c.x - a.x) / 6, b.y + (c.y - a.y) / 6, c.x - (d.x - b.x) / 6, c.y - (d.y - b.y) / 6, c.x, c.y);
    g.stroke();
  }
  g.globalAlpha = 1;
}

function drawRig(g: G, camera: PerspectiveCamera, state: OverlayState, width: number, height: number) {
  const markers = state.markers ?? [];
  const points = new Map<string, Point>();
  for (const m of markers) {
    const [x, y] = project(camera, m.position, width, height);
    points.set(m.id, { x, y, facing: m.normal.dot(camera.position.clone().sub(m.position).normalize()) });
  }
  const get = (ids: string[]) => ids.map((id) => points.get(id)).filter((p): p is Point => p !== undefined);
  // The surroundings fade while a handle is dragged.
  g.save();
  if (!state.active) {
    for (const ids of CENTER_CURVES) curve(g, get(ids), COLORS.center);
    for (const ids of SIDED_CURVES) {
      curve(g, get(ids.map((i) => `${i}_l`)), COLORS.left);
      curve(g, get(ids.map((i) => `${i}_r`)), COLORS.right);
    }
  }
  for (const m of markers) {
    const p = points.get(m.id)!;
    const live = m.id === state.active || m.id === state.hover;
    if (p.facing <= 0.02 && !live) continue;
    if (state.active && !live) continue;
    g.globalAlpha = live ? 1 : Math.min(1, p.facing * 3);
    g.beginPath();
    g.arc(p.x, p.y, live ? 6.5 : 4.5, 0, 7);
    g.fillStyle = live ? COPPER : "rgba(20,21,23,0.55)";
    g.fill();
    g.lineWidth = 1.6;
    g.strokeStyle = live ? "#f3e6da" : COLORS[m.side];
    g.stroke();
  }
  g.restore();
}

function drawBrush(g: G, camera: PerspectiveCamera, brush: NonNullable<OverlayState["brush"]>, width: number, height: number) {
  const ring = (center: Vector3, normal: Vector3, radius: number, alpha: number) => {
    const side = new Vector3().crossVectors(normal, Math.abs(normal.y) < 0.9 ? new Vector3(0, 1, 0) : new Vector3(1, 0, 0)).normalize();
    const up = new Vector3().crossVectors(normal, side);
    g.beginPath();
    for (let i = 0; i <= 48; i++) {
      const a = (i / 48) * Math.PI * 2;
      const p = center.clone().addScaledVector(side, Math.cos(a) * radius).addScaledVector(up, Math.sin(a) * radius).addScaledVector(normal, 0.0008);
      g.lineTo(...project(camera, p, width, height));
    }
    g.globalAlpha = alpha;
    g.stroke();
  };
  const center = new Vector3(...brush.hit.position);
  const normal = new Vector3(...brush.hit.normal);
  g.strokeStyle = COPPER;
  g.lineWidth = 1.6;
  ring(center, normal, brush.radius, 0.95);
  g.lineWidth = 1;
  // Where the falloff reaches one half.
  ring(center, normal, brush.radius * Math.sqrt(1 - 0.5 ** (1 / (1 + 2 * brush.hardness))), 0.5);
  if (brush.symmetric) {
    const flip = new Vector3(-1, 1, 1);
    ring(center.multiply(flip), normal.multiply(flip), brush.radius, 0.3);
  }
  g.globalAlpha = 1;
}

export function drawOverlay(g: G, camera: PerspectiveCamera, state: OverlayState, width: number, height: number) {
  if (state.markers) drawRig(g, camera, state, width, height);
  if (state.brush) drawBrush(g, camera, state.brush, width, height);
  if (state.groom) {
    const { x, y, radius } = state.groom;
    // The circle has its true size at the middle of the head.
    const scale = height / (2 * Math.tan((camera.fov * Math.PI) / 360) * camera.position.distanceTo(HEAD_CENTER));
    g.strokeStyle = COPPER;
    g.lineWidth = 1.5;
    g.beginPath();
    g.arc(x, y, radius * scale, 0, 7);
    g.stroke();
  }
  if (state.gizmo) drawGizmo(g, camera, width);
}

/** Nearest visible handle within reach of the pointer. */
export function markerAt(camera: PerspectiveCamera, markers: Marker[], x: number, y: number, width: number, height: number): string | null {
  let best: string | null = null;
  let least = 13;
  for (const m of markers) {
    if (m.normal.dot(camera.position.clone().sub(m.position)) <= 0) continue;
    const [px, py] = project(camera, m.position, width, height);
    const d = Math.hypot(px - x, py - y);
    if (d < least) [best, least] = [m.id, d];
  }
  return best;
}
