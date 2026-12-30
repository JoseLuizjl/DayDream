import { ArrowUpFromLine, Circle, Droplets, Eraser, GitFork, Hand, Layers, Minimize2, MousePointer2, MoveUpRight, Rows3, Scissors, Shell, Spline, Waves, Wheat, Zap } from "lucide-react";
import type { ReactNode } from "react";
import type { BrushTool, GroomTool } from "../backend/types";
import type { Panel, Tool } from "../state/store";
import { GROOM_TOOLS } from "./hair/settings";

export const BRUSH_TOOLS: { id: BrushTool; label: string; hint: string }[] = [
  { id: "grab", label: "Grab", hint: "Drags the skin under the brush." },
  { id: "pinch", label: "Pinch", hint: "Gathers the skin toward the center, for sharper creases and ridges." },
  { id: "inflate", label: "Inflate", hint: "Pushes the skin outward along its normal." },
  { id: "smooth", label: "Smooth", hint: "Relaxes bumps and uneven sculpting." },
  { id: "restore", label: "Restore", hint: "Paints the unsculpted face back." },
];

interface ToolButton {
  id: Tool;
  label: string;
  key: string;
  icon: ReactNode;
}

const VIEW: ToolButton = { id: "orbit", label: "View", key: "V", icon: <MousePointer2 size={16} /> };

const GROOM_ICONS: Record<GroomTool, ReactNode> = {
  comb: <Rows3 size={16} />,
  grow: <MoveUpRight size={16} />,
  cut: <Scissors size={16} />,
  lift: <ArrowUpFromLine size={16} />,
  smooth: <Waves size={16} />,
  part: <GitFork size={16} />,
  clump: <Wheat size={16} />,
  curl: <Shell size={16} />,
  frizz: <Zap size={16} />,
  density: <Layers size={16} />,
};

const HAIR_TOOLS: ToolButton[] = [VIEW, ...GROOM_TOOLS.map(({ id, label, key }) => ({ id: `hair:${id}` as const, label, key, icon: GROOM_ICONS[id] }))];

const FACE_TOOLS: ToolButton[] = [
  VIEW,
  { id: "rig", label: "Rig handles", key: "R", icon: <Spline size={16} /> },
  { id: "grab", label: "Grab", key: "G", icon: <Hand size={16} /> },
  { id: "pinch", label: "Pinch", key: "P", icon: <Minimize2 size={16} /> },
  { id: "inflate", label: "Inflate", key: "I", icon: <Circle size={16} /> },
  { id: "smooth", label: "Smooth", key: "S", icon: <Droplets size={16} /> },
  { id: "restore", label: "Restore", key: "E", icon: <Eraser size={16} /> },
];

/** The hair panel swaps the sculpting tools for grooming brushes. */
export const toolsFor = (panel: Panel) => (panel === "hair" ? HAIR_TOOLS : FACE_TOOLS);
