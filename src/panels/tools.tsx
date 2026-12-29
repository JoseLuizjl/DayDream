import { Circle, Droplets, Eraser, Hand, Minimize2, MousePointer2, Spline } from "lucide-react";
import type { ReactNode } from "react";
import type { BrushTool } from "../backend/types";
import type { Tool } from "../state/store";

export const BRUSH_TOOLS: { id: BrushTool; label: string; hint: string }[] = [
  { id: "grab", label: "Grab", hint: "Drags the skin under the brush." },
  { id: "pinch", label: "Pinch", hint: "Gathers the skin toward the center, for sharper creases and ridges." },
  { id: "inflate", label: "Inflate", hint: "Pushes the skin outward along its normal." },
  { id: "smooth", label: "Smooth", hint: "Relaxes bumps and uneven sculpting." },
  { id: "restore", label: "Restore", hint: "Paints the unsculpted face back." },
];

export const TOOLS: { id: Tool; label: string; key: string; icon: ReactNode }[] = [
  { id: "orbit", label: "View", key: "V", icon: <MousePointer2 size={16} /> },
  { id: "rig", label: "Rig handles", key: "R", icon: <Spline size={16} /> },
  { id: "grab", label: "Grab", key: "G", icon: <Hand size={16} /> },
  { id: "pinch", label: "Pinch", key: "P", icon: <Minimize2 size={16} /> },
  { id: "inflate", label: "Inflate", key: "I", icon: <Circle size={16} /> },
  { id: "smooth", label: "Smooth", key: "S", icon: <Droplets size={16} /> },
  { id: "restore", label: "Restore", key: "E", icon: <Eraser size={16} /> },
];
