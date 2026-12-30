import { create } from "zustand";
import type { AgentStatus, BrushTool, Catalog, FileState, GroomTool, HairGroup, RigTarget, Snapshot } from "../backend/types";
import type { FrameStats, Quality } from "../viewport/viewport";

export type Tool = "orbit" | "rig" | BrushTool | `hair:${GroomTool}`;
export type Panel = "character" | "shape" | "sculpt" | "expression" | "skin" | "hair";

export interface Notice {
  id: number;
  kind: "info" | "error";
  text: string;
}

export interface Preferences {
  quality: Quality;
  leftWidth: number;
  rightWidth: number;
  rightOpen: boolean;
}

export interface Dialog {
  title: string;
  text: string;
  actions: { label: string; primary?: boolean; run: () => void }[];
}

interface State {
  phase: "loading" | "ready" | "failed";
  failure: string | null;
  catalog: Catalog | null;
  snapshot: Snapshot | null;
  files: FileState;
  agent: AgentStatus | null;
  panel: Panel;
  tool: Tool;
  rigTarget: RigTarget;
  symmetric: boolean;
  radius: number;
  strength: number;
  hardness: number;
  /** Pinch spreads and inflate deflates while set. */
  inverted: boolean;
  /** Hair group being edited; the first one when it is gone. */
  hairGroup: string | null;
  groomRadius: number;
  groomStrength: number;
  groomInverted: boolean;
  showGuides: boolean;
  preferences: Preferences;
  adapter: string;
  frame: { ms: number } | null;
  measured: FrameStats | null;
  notices: Notice[];
  dialog: Dialog | null;
}

const STORAGE = "daydream.preferences";

function savedPreferences(): Preferences {
  const defaults: Preferences = { quality: "high", leftWidth: 316, rightWidth: 268, rightOpen: true };
  try {
    return { ...defaults, ...(JSON.parse(localStorage.getItem(STORAGE) ?? "{}") as Partial<Preferences>) };
  } catch {
    return defaults;
  }
}

export const useStore = create<State>()(() => ({
  phase: "loading",
  failure: null,
  catalog: null,
  snapshot: null,
  files: { name: null, recent: [] },
  agent: null,
  panel: "character",
  tool: "orbit",
  rigTarget: "shape",
  symmetric: true,
  radius: 22,
  strength: 0.6,
  hardness: 0.5,
  inverted: false,
  hairGroup: null,
  groomRadius: 28,
  groomStrength: 0.5,
  groomInverted: false,
  showGuides: false,
  preferences: savedPreferences(),
  adapter: "",
  frame: null,
  measured: null,
  notices: [],
  dialog: null,
}));

export const set = useStore.setState;
export const get = useStore.getState;

const chosenGroup = ({ snapshot, hairGroup }: State): HairGroup | undefined => {
  const groups = snapshot?.document.hair ?? [];
  return groups.find((g) => g.id === hairGroup) ?? groups[0];
};
export const useHairGroup = () => useStore(chosenGroup);
export const hairGroup = () => chosenGroup(get());

/** Panels bring their own brushes; a brush of another panel is put down. */
export function showPanel(panel: Panel) {
  set((s) => ({ panel, tool: s.tool !== "orbit" && s.tool !== "rig" && s.tool.startsWith("hair:") !== (panel === "hair") ? "orbit" : s.tool }));
}

export function prefer(change: Partial<Preferences>) {
  const preferences = { ...get().preferences, ...change };
  localStorage.setItem(STORAGE, JSON.stringify(preferences));
  set({ preferences });
}

let nextNotice = 1;

export function notify(text: string, kind: Notice["kind"] = "info") {
  const id = nextNotice++;
  set((s) => ({ notices: [...s.notices.filter((n) => n.text !== text).slice(-2), { id, kind, text }] }));
  setTimeout(() => dismiss(id), kind === "error" ? 9000 : 4500);
}

export function dismiss(id: number) {
  set((s) => ({ notices: s.notices.filter((n) => n.id !== id) }));
}
