import { Vector3 } from "three";
import { api } from "../backend/api";
import type { Brush, BrushTool, Hit, Vec3 } from "../backend/types";
import { cameraMoved, changeView, currentViewport, send } from "../state/editor";
import { get, notify, set, type Tool } from "../state/store";

const BRUSHES: ReadonlySet<Tool> = new Set<Tool>(["grab", "pinch", "inflate", "smooth", "restore"]);
export const isBrush = (tool: Tool): tool is BrushTool => BRUSHES.has(tool);

type Gesture =
  | { kind: "orbit" | "pan"; x: number; y: number }
  | { kind: "handle"; from: Vector3; x: number; y: number }
  | { kind: "stroke"; x: number; y: number; last: number; timer: number };

function brush(): Brush {
  const s = get();
  const tool = s.tool as BrushTool;
  const signed = tool === "pinch" || tool === "inflate";
  return { tool, radius: s.radius, strength: signed && s.inverted ? -s.strength : s.strength, symmetric: s.symmetric, hardness: s.hardness };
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

  const stroke = (g: Extract<Gesture, { kind: "stroke" }>) => {
    const view = currentViewport();
    if (!view) return;
    const now = performance.now();
    const frames = (now - g.last) / (1000 / 60);
    g.last = now;
    void send(() => api.moveStroke(view.rayAt(g.x, g.y), frames), "live", false);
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
        const g: Extract<Gesture, { kind: "stroke" }> = { kind: "stroke", x, y, last: performance.now(), timer: 0 };
        // Brushes other than grab keep building up while the pointer rests.
        if (tool !== "grab") g.timer = window.setInterval(() => stroke(g), 1000 / 60);
        gesture = g;
        await send(async () => {
          await api.beginStroke(chosen, ray);
          return new ArrayBuffer(0);
        });
        return;
      }
    }
    gesture = { kind: "orbit", x, y };
  };

  const move = (e: PointerEvent) => {
    const view = currentViewport();
    if (!view) return;
    const [x, y] = at(e);
    if (!gesture) {
      if (isBrush(get().tool)) void hover(x, y);
      const over = view.handleAt(x, y);
      if (over !== view.overlay.hover) {
        view.overlay.hover = over;
        view.invalidate();
      }
      surface.style.cursor = over || view.gizmoAt(x, y) ? "pointer" : isBrush(get().tool) ? "crosshair" : "default";
      return;
    }
    if (gesture.kind === "handle") {
      const d = view.dragVector(gesture.from, x - gesture.x, y - gesture.y).toArray() as Vec3;
      void send(() => api.moveHandle(d), "live", false);
    } else if (gesture.kind === "stroke") {
      gesture.x = x;
      gesture.y = y;
      if (get().tool === "grab") stroke(gesture);
      else void hover(x, y);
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
    if (ended.kind === "stroke") clearInterval(ended.timer);
    if (ended.kind === "handle" || ended.kind === "stroke") {
      view.overlay.active = null;
      void send(() => api.endEdit(true));
      const [x, y] = at(e);
      if (ended.kind === "stroke") void hover(x, y);
    }
  };

  const leave = () => {
    pending = null;
    const view = currentViewport();
    if (!gesture && view) {
      view.overlay.hover = null;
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
