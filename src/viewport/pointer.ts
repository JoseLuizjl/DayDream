import { Vector3 } from "three";
import { api } from "../backend/api";
import type { Brush, BrushTool, GroomBrush, GroomTool, Hit, Ray, Vec3 } from "../backend/types";
import { cameraMoved, changeView, currentViewport, send } from "../state/editor";
import { get, hairGroup, notify, set, type Tool } from "../state/store";

const BRUSHES: ReadonlySet<Tool> = new Set<Tool>(["grab", "pinch", "inflate", "smooth", "restore"]);
export const isBrush = (tool: Tool): tool is BrushTool => BRUSHES.has(tool);
export const groomTool = (tool: Tool) => (tool.startsWith("hair:") ? (tool.slice(5) as GroomTool) : null);

/** Brushes that act along the stroke; the others build up over time. */
const DRAGGED: ReadonlySet<string> = new Set<Tool>(["grab", "hair:comb", "hair:part"]);

type Gesture =
  | { kind: "orbit" | "pan"; x: number; y: number }
  | { kind: "handle"; from: Vector3; x: number; y: number }
  | Stroke;

interface Stroke {
  kind: "stroke";
  x: number;
  y: number;
  /** Time up to which the brush has acted. */
  last: number;
  released: number;
  timer: number;
  dabs: number;
  /** The core has not started this stroke, or found nothing to edit. */
  idle: boolean;
  move: (ray: Ray, frames: number) => Promise<ArrayBuffer>;
}

const NOTHING = () => Promise.resolve(new ArrayBuffer(0));

function brush(): Brush {
  const s = get();
  const tool = s.tool as BrushTool;
  const signed = tool === "pinch" || tool === "inflate";
  return { tool, radius: s.radius, strength: signed && s.inverted ? -s.strength : s.strength, symmetric: s.symmetric, hardness: s.hardness };
}

function groomBrush(tool: GroomTool, reverse: boolean): GroomBrush {
  const s = get();
  return { tool, radius: s.groomRadius, strength: s.groomStrength, invert: s.groomInverted !== reverse, symmetric: s.symmetric };
}

/** Pointer handling for the viewport. Returns a cleanup function. */
export function attachPointer(surface: HTMLElement): () => void {
  let gesture: Gesture | null = null;
  let picking = false;
  /** Changes on every press and release, to notice a release while waiting. */
  let press = 0;
  let pending: [number, number] | null = null;

  const at = (e: PointerEvent | WheelEvent): [number, number] => {
    const box = surface.getBoundingClientRect();
    return [e.clientX - box.left, e.clientY - box.top];
  };

  const cursor = (hit: Hit | null) => {
    const s = get();
    currentViewport()?.setBrushCursor(hit, s.radius / 1000, s.hardness, s.symmetric);
  };

  /** Ask for the surface under the pointer, skipping stale positions. */
  const hover = async (x: number, y: number) => {
    pending = [x, y];
    if (picking) return;
    picking = true;
    while (pending) {
      const [px, py]: [number, number] = pending;
      pending = null;
      const view = currentViewport();
      if (!view) break;
      const hit = await api.pick(view.rayAt(px, py)).catch(() => null);
      if (!pending) cursor(isBrush(get().tool) ? hit : null);
    }
    picking = false;
  };

  const stroke = (g: Stroke) => {
    const view = currentViewport();
    if (!view) return;
    g.dabs++;
    void send(() => {
      if (g.idle) return NOTHING();
      // Measured here because a waiting dab may stand for several.
      const now = Math.min(performance.now(), g.released);
      const frames = (now - g.last) / (1000 / 60);
      g.last = now;
      return g.move(view.rayAt(g.x, g.y), frames);
    }, "live", false);
  };

  const startStroke = (x: number, y: number, move: Stroke["move"]): Stroke => {
    const g: Stroke = { kind: "stroke", x, y, last: performance.now(), released: Infinity, timer: 0, dabs: 0, idle: false, move };
    if (!DRAGGED.has(get().tool)) g.timer = window.setInterval(() => stroke(g), 1000 / 60);
    gesture = g;
    return g;
  };

  const down = async (e: PointerEvent) => {
    const view = currentViewport();
    if (!view || gesture) return;
    surface.setPointerCapture(e.pointerId);
    const mine = ++press;
    const [x, y] = at(e);
    const face = view.gizmoAt(x, y);
    if (e.button === 0 && face) return void changeView({ preset: face });
    if (e.button === 1 || (e.button === 2 && e.shiftKey) || (e.button === 0 && e.shiftKey && e.altKey)) {
      gesture = { kind: "pan", x, y };
      return;
    }
    if (e.button === 2 || e.altKey) {
      gesture = { kind: "orbit", x, y };
      return;
    }
    const { tool, rigTarget, symmetric } = get();
    const handle = tool === "rig" ? view.handleAt(x, y) : null;
    if (handle) {
      const g: Gesture = { kind: "handle", from: view.handlePosition(handle), x, y };
      gesture = g;
      view.overlay.active = handle;
      view.invalidate();
      await send(async () => {
        await api.beginHandle(handle, rigTarget, symmetric);
        return new ArrayBuffer(0);
      });
      return;
    }
    if (isBrush(tool)) {
      const chosen = brush();
      const ray = view.rayAt(x, y);
      const hit = await api.pick(ray).catch(() => null);
      if (press !== mine) return;
      if (hit) {
        startStroke(x, y, api.moveStroke);
        await send(async () => {
          await api.beginStroke(chosen, ray);
          return new ArrayBuffer(0);
        });
        return;
      }
    }
    const groom = groomTool(tool);
    const group = hairGroup();
    if (groom && group) {
      const chosen = groomBrush(groom, e.shiftKey);
      const ray = view.rayAt(x, y);
      // Moves wait in the queue behind the start, so a quick stroke counts
      // even when it is over before the core has answered.
      const g = startStroke(x, y, api.moveGroom);
      g.idle = true;
      await send(async () => {
        g.idle = (await api.beginGroom(group.id, chosen, ray)) === null;
        return new ArrayBuffer(0);
      });
      if (!g.idle) return;
      clearInterval(g.timer);
      if (press !== mine) return;
      gesture = { kind: "orbit", x: g.x, y: g.y };
      return;
    }
    gesture = { kind: "orbit", x, y };
  };

  const move = (e: PointerEvent) => {
    const view = currentViewport();
    if (!view) return;
    const [x, y] = at(e);
    if (!gesture) {
      const { tool, groomRadius } = get();
      if (isBrush(tool)) void hover(x, y);
      if (groomTool(tool)) view.setGroomCursor({ x, y, radius: groomRadius / 1000 });
      const over = view.handleAt(x, y);
      if (over !== view.overlay.hover) {
        view.overlay.hover = over;
        view.invalidate();
      }
      surface.style.cursor = over || view.gizmoAt(x, y) ? "pointer" : isBrush(tool) || groomTool(tool) ? "crosshair" : "default";
      return;
    }
    if (gesture.kind === "handle") {
      const d = view.dragVector(gesture.from, x - gesture.x, y - gesture.y).toArray() as Vec3;
      void send(() => api.moveHandle(d), "live", false);
    } else if (gesture.kind === "stroke") {
      gesture.x = x;
      gesture.y = y;
      if (DRAGGED.has(get().tool)) stroke(gesture);
      if (groomTool(get().tool)) view.setGroomCursor({ x, y, radius: get().groomRadius / 1000 });
      else if (get().tool !== "grab") void hover(x, y);
    } else {
      const [dx, dy] = [x - gesture.x, y - gesture.y];
      gesture.x = x;
      gesture.y = y;
      if (gesture.kind === "pan") view.camera.pan(dx, dy, surface.clientHeight);
      else view.camera.orbit(dx, dy);
      view.invalidate();
      cameraMoved();
    }
  };

  const up = (e: PointerEvent) => {
    const view = currentViewport();
    press++;
    const ended = gesture;
    gesture = null;
    if (!ended || !view) return;
    if (ended.kind === "stroke") {
      clearInterval(ended.timer);
      ended.released = performance.now();
      if (ended.timer && !ended.dabs) stroke(ended);
    }
    if (ended.kind === "handle" || ended.kind === "stroke") {
      view.overlay.active = null;
      void send(() => (ended.kind === "stroke" && ended.idle ? NOTHING() : api.endEdit(true)));
      const [x, y] = at(e);
      if (ended.kind === "stroke" && isBrush(get().tool)) void hover(x, y);
    }
  };

  const leave = () => {
    pending = null;
    const view = currentViewport();
    if (!gesture && view) {
      view.overlay.hover = null;
      view.setGroomCursor(null);
      cursor(null);
    }
  };

  const wheel = (e: WheelEvent) => {
    e.preventDefault();
    if (e.ctrlKey && isBrush(get().tool)) {
      const { min, max } = get().catalog!.brushRadius;
      set((s) => ({ radius: Math.round(Math.min(max, Math.max(min, s.radius * 1.12 ** (-e.deltaY / 100))) * 10) / 10 }));
      const [x, y] = at(e);
      return void hover(x, y);
    }
    if (e.ctrlKey && groomTool(get().tool)) {
      const { min, max } = get().catalog!.hair.brushRadius;
      set((s) => ({ groomRadius: Math.round(Math.min(max, Math.max(min, s.groomRadius * 1.12 ** (-e.deltaY / 100))) * 10) / 10 }));
      const [x, y] = at(e);
      return currentViewport()?.setGroomCursor({ x, y, radius: get().groomRadius / 1000 });
    }
    currentViewport()?.camera.zoom(e.deltaY / 100);
    currentViewport()?.invalidate();
    cameraMoved();
  };

  const onDown = (e: PointerEvent) => void down(e).catch((error: unknown) => notify(String(error), "error"));
  const block = (e: Event) => e.preventDefault();
  surface.addEventListener("pointerdown", onDown);
  surface.addEventListener("pointermove", move);
  surface.addEventListener("pointerup", up);
  surface.addEventListener("pointercancel", up);
  surface.addEventListener("pointerleave", leave);
  surface.addEventListener("wheel", wheel, { passive: false });
  surface.addEventListener("contextmenu", block);
  return () => {
    surface.removeEventListener("pointerdown", onDown);
    surface.removeEventListener("pointermove", move);
    surface.removeEventListener("pointerup", up);
    surface.removeEventListener("pointercancel", up);
    surface.removeEventListener("pointerleave", leave);
    surface.removeEventListener("wheel", wheel);
    surface.removeEventListener("contextmenu", block);
  };
}
