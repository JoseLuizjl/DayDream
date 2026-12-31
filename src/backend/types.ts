export type Vec3 = [number, number, number];
export type Configuration = "head" | "head_neck" | "head_shoulders";
export type Shading = "realistic" | "clay" | "wireframe";
export type LightingPreset = "studio" | "portrait" | "butterfly" | "rim" | "overcast" | "neutral";
export type CameraPreset = "front" | "left_profile" | "right_profile" | "three_quarter_left" | "three_quarter_right" | "back";
export type Focus = "all" | "face" | "eyes" | "nose" | "mouth" | "jaw" | "left_ear" | "right_ear";
export type BrushTool = "grab" | "pinch" | "inflate" | "smooth" | "restore";
export type RigTarget = "shape" | "expression";
export type Origin = "interface" | "agent";

export interface Camera {
  azimuth: number;
  elevation: number;
  distance: number;
  target: Vec3;
  fov: number;
}

export interface Lighting {
  preset: LightingPreset;
  intensity: number;
  rotation: number;
  exposure: number;
}

export interface View {
  camera: Camera;
  lighting: Lighting;
  shading: Shading;
}

export interface ViewPatch extends Partial<Camera> {
  preset?: CameraPreset;
  focus?: Focus;
  lighting?: LightingPreset;
  light_intensity?: number;
  light_rotation?: number;
  exposure?: number;
  shading?: Shading;
}

export interface Appearance {
  skin_melanin: number;
  skin_blood: number;
  skin_carotene: number;
  skin_variation: number;
  freckles: number;
  skin_detail: number;
  skin_gloss: number;
  lip_color: number;
  eye_color: string;
  pupil_size: number;
  sclera_redness: number;
  hair_style: string;
  hair_melanin: number;
  hair_redness: number;
  hair_gray: number;
  brow_style: string;
  brow_density: number;
  lash_length: number;
}

export interface Document {
  name: string;
  configuration: Configuration;
  identity: {
    preset: string;
    components: number[];
    parameters: Record<string, [number, number]>;
    handles: Record<string, Vec3>;
  };
  expression: { weights: Record<string, number>; gaze: [number, number] };
  sculpt: { enabled: boolean; strength: number };
  appearance: Appearance;
}

export interface Status {
  revision: number;
  view_revision: number;
  undo: string | null;
  redo: string | null;
  undo_depth: number;
  dirty: boolean;
  editing: string | null;
  editor: Origin | null;
}

export interface Snapshot {
  status: Status;
  document: Document;
  view: View;
  weights: number[];
  hairColor: Vec3;
  iris: [Vec3, Vec3];
  history: { label: string; origin: Origin }[];
}

export interface ParameterInfo {
  id: string;
  label: string;
  group: string;
  sided: boolean;
}

export interface HandleInfo {
  id: string;
  label: string;
  group: string;
  side: "left" | "right" | "center";
  mirror: string;
  limit: number;
}

export interface Named {
  id: string;
  label: string;
}

export interface Catalog {
  presets: Named[];
  parameters: ParameterInfo[];
  handles: HandleInfo[];
  expressions: string[];
  expressionPresets: Named[];
  regions: string[];
  gazeLimits: { yaw: number; pitch: number };
  brushRadius: { min: number; max: number };
  appearance: {
    ranges: Record<string, [number, number]>;
    eyeColors: string[];
    hairStyles: string[];
    browStyles: string[];
  };
}

export interface Brush {
  tool: BrushTool;
  radius: number;
  strength: number;
  symmetric: boolean;
  hardness: number;
}

export interface Ray {
  origin: Vec3;
  direction: Vec3;
}

export interface Hit {
  position: Vec3;
  normal: Vec3;
  vertex: number;
  distance: number;
}

export type SidedValue = number | { left: number; right: number };

export type Command =
  | { type: "new_character"; preset: string; configuration?: Configuration; name?: string }
  | { type: "rename"; name: string }
  | { type: "set_configuration"; configuration: Configuration }
  | { type: "set_parameters"; values: Record<string, SidedValue> }
  | { type: "reset_shape"; group?: string }
  | { type: "blend_presets"; weights: Record<string, number> }
  | { type: "randomize"; seed: number; amount: number }
  | { type: "move_handles"; moves: { handle: string; displacement: Vec3 }[]; target?: RigTarget; symmetric?: boolean }
  | { type: "set_expression"; weights: Record<string, number>; replace?: boolean }
  | { type: "apply_expression_preset"; preset: string; intensity?: number }
  | { type: "set_gaze"; yaw: number; pitch: number }
  | { type: "reset_expression" }
  | { type: "set_sculpt_layer"; enabled?: boolean; strength?: number }
  | { type: "clear_sculpt"; region?: string }
  | { type: "set_appearance"; changes: Partial<Appearance> };

export interface AgentStatus {
  enabled: boolean;
  running: boolean;
  port: number;
  url: string;
  token: string;
  error: string | null;
}

export interface FileState {
  /** File name of the open project, without its folder. */
  name: string | null;
  recent: { name: string; folder: string }[];
}

export interface CaptureRequest {
  id: number;
  width: number;
  height: number;
  rig: boolean;
}
