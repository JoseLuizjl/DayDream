import { invoke } from "@tauri-apps/api/core";
import type { AgentStatus, Brush, Catalog, Command, FileState, GroomBrush, Hit, Ray, RigTarget, Vec3, ViewPatch } from "./types";

/** Typed wrappers around the commands registered in `src-tauri/src/commands.rs`. */
export const api = {
  catalog: () => invoke<Catalog>("catalog"),
  model: () => invoke<ArrayBuffer>("model_bundle"),
  hair: (id: string, draft: boolean) => invoke<ArrayBuffer>("hair_bundle", { id, draft }),
  hairFrame: (dt: number) => invoke<ArrayBuffer>("hair_frame", { dt }),
  keepHair: () => invoke<ArrayBuffer>("keep_hair"),
  texture: (name: string) => invoke<ArrayBuffer>("texture", { name }),

  sync: (full: boolean) => invoke<ArrayBuffer>("sync", { full }),
  execute: (command: Command) => invoke<ArrayBuffer>("execute", { command }),
  setView: (patch: ViewPatch) => invoke<ArrayBuffer>("set_view", { patch }),
  undo: () => invoke<ArrayBuffer>("undo"),
  redo: () => invoke<ArrayBuffer>("redo"),
  beginEdit: (label: string) => invoke<ArrayBuffer>("begin_edit", { label }),
  endEdit: (keep: boolean) => invoke<ArrayBuffer>("end_edit", { keep }),

  pick: (ray: Ray) => invoke<Hit | null>("pick", { ray }),
  beginStroke: (brush: Brush, ray: Ray) => invoke<Hit | null>("begin_stroke", { brush, ray }),
  moveStroke: (ray: Ray, frames: number) => invoke<ArrayBuffer>("move_stroke", { ray, frames }),
  beginGroom: (group: string, brush: GroomBrush, ray: Ray) => invoke<Vec3 | null>("begin_groom", { group, brush, ray }),
  moveGroom: (ray: Ray, frames: number) => invoke<ArrayBuffer>("move_groom", { ray, frames }),
  beginHandle: (handle: string, target: RigTarget, symmetric: boolean) => invoke<Vec3>("begin_handle", { handle, target, symmetric }),
  moveHandle: (displacement: Vec3) => invoke<ArrayBuffer>("move_handle", { displacement }),

  // File dialogs open in the core, so the interface never handles paths.
  files: () => invoke<FileState>("file_state"),
  open: () => invoke<ArrayBuffer>("open_project"),
  openRecent: (index: number) => invoke<ArrayBuffer>("open_recent", { index }),
  save: (choose: boolean, thumbnail: Uint8Array) => invoke<FileState | null>("save_project", thumbnail, { headers: { choose: String(choose) } }),
  newProject: (preset: string) => invoke<ArrayBuffer>("new_project", { preset }),
  exportGlb: (morphs: boolean, hair: boolean, textureSize: number) => invoke<string | null>("export_glb", { morphs, hair, textureSize }),
  savePng: (png: Uint8Array) => invoke<string | null>("save_png", png),
  quit: (leave = false) => invoke<void>("quit", { leave }),
  recovery: () => invoke<string | null>("recovery"),
  recover: (accept: boolean) => invoke<ArrayBuffer>("recover", { accept }),

  agent: () => invoke<AgentStatus>("agent_status"),
  configureAgent: (enabled: boolean, port: number) => invoke<AgentStatus>("configure_agent", { enabled, port }),
  takeOver: () => invoke<ArrayBuffer>("take_over"),
  renewAgentToken: () => invoke<AgentStatus>("renew_agent_token"),
  captured: (id: number, png: Uint8Array | null, error?: string) =>
    invoke<void>("capture_result", png ?? new Uint8Array(), { headers: { id: String(id), ...(error ? { error: encodeURIComponent(error) } : {}) } }),
};
