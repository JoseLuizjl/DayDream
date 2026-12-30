import { useEffect } from "react";
import type { CameraPreset } from "../backend/types";
import { toolsFor } from "../panels/tools";
import { changeView, newProject, open, redo, save, undo } from "../state/editor";
import { get, set } from "../state/store";
import { groomTool } from "../viewport/pointer";

const VIEWS: Record<string, CameraPreset> = {
  Digit1: "front",
  Digit2: "three_quarter_left",
  Digit3: "left_profile",
  Digit4: "three_quarter_right",
  Digit5: "right_profile",
  Digit6: "back",
};

function handle(e: KeyboardEvent): boolean {
  const { phase, dialog, catalog, panel, tool: active } = get();
  if (phase !== "ready" || dialog) return false;
  const typing = e.target instanceof HTMLInputElement && e.target.type !== "checkbox";
  const key = e.key.toLowerCase();
  if (e.ctrlKey && !e.altKey) {
    if (key === "s") void save(e.shiftKey);
    else if (key === "o") open();
    else if (key === "n") newProject(catalog!.presets[0].id);
    else if (typing) return false;
    else if (key === "z") void (e.shiftKey ? redo() : undo());
    else if (key === "y") void redo();
    else return false;
    return true;
  }
  if (typing || e.altKey || e.target instanceof HTMLSelectElement) return false;
  if (VIEWS[e.code]) void changeView({ preset: VIEWS[e.code] });
  else if (key === "f") void changeView({ focus: "face" });
  else if (key === "a") void changeView({ focus: "all" });
  else if (key === "[" || key === "]") {
    const grooming = groomTool(active) !== null;
    const { min, max } = grooming ? catalog!.hair.brushRadius : catalog!.brushRadius;
    const next = (r: number) => Math.min(max, Math.max(min, r * (key === "]" ? 1.12 : 1 / 1.12)));
    set((s) => (grooming ? { groomRadius: next(s.groomRadius) } : { radius: next(s.radius) }));
  } else {
    const tool = toolsFor(panel).find((t) => t.key.toLowerCase() === key);
    if (!tool) return false;
    set({ tool: tool.id });
  }
  return true;
}

export function useShortcuts() {
  useEffect(() => {
    const down = (e: KeyboardEvent) => {
      if (handle(e)) e.preventDefault();
    };
    window.addEventListener("keydown", down);
    return () => window.removeEventListener("keydown", down);
  }, []);
}
