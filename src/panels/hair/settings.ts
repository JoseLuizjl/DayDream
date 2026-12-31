import type { GroomTool, HairArea, HairGroup, HairSettings } from "../../backend/types";

export interface HairSetting {
  kind: HairSettings;
  id: string;
  label: string;
  unit?: string;
  digits?: number;
  /** Whether the setting does anything for this group. */
  when?: (g: HairGroup) => boolean;
}

const curly = (g: HairGroup) => g.shape.curl > 0;
const woven = (g: HairGroup) => g.weave !== "none";
const dyed = (g: HairGroup) => g.material.dye > 0;

const row = (kind: HairSettings) => (id: string, label: string, more: Partial<HairSetting> = {}): HairSetting => ({ kind, id, label, ...more });
const [shape, material, physics] = [row("shape"), row("material"), row("physics")];
const mm = { unit: " mm", digits: 1 };

export const HAIR_SECTIONS: { title: string; open: boolean; settings: HairSetting[] }[] = [
  {
    title: "Cut",
    open: true,
    settings: [
      shape("density", "Density"),
      shape("length", "Length"),
      shape("length_variation", "Uneven ends"),
      shape("volume", "Volume", mm),
      shape("thickness", "Strand width", { unit: " mm", digits: 3 }),
      shape("taper", "Taper"),
    ],
  },
  {
    title: "Texture",
    open: true,
    settings: [
      shape("clump", "Clumping"),
      shape("clump_size", "Lock width", mm),
      shape("curl", "Curl"),
      shape("curl_diameter", "Curl width", { ...mm, when: curly }),
      shape("curl_pitch", "Turn length", { ...mm, when: curly }),
      shape("curl_start", "Curl starts at", { when: curly }),
      shape("curl_flatness", "Wave", { when: curly }),
      shape("curl_lock", "Curl definition", { when: curly }),
      shape("curl_breaks", "Irregular turns", { when: curly }),
      shape("frizz", "Frizz"),
      shape("flyaways", "Flyaways"),
      shape("weave_diameter", "Braid width", { ...mm, when: woven }),
      shape("weave_pitch", "Braid length", { ...mm, when: woven }),
    ],
  },
  {
    title: "Color",
    open: true,
    settings: [
      material("melanin", "Darkness"),
      material("redness", "Red"),
      material("gray", "Gray"),
      material("color_variation", "Variation"),
      material("root_shade", "Root shade"),
      material("tip_fade", "Tip fade"),
      material("dye", "Dye"),
      material("dye_red", "Dye red", { when: dyed }),
      material("dye_green", "Dye green", { when: dyed }),
      material("dye_blue", "Dye blue", { when: dyed }),
    ],
  },
  {
    title: "Surface",
    open: false,
    settings: [
      material("wetness", "Wetness"),
      material("roughness", "Roughness"),
      material("azimuthal_roughness", "Softness"),
      material("cuticle_tilt", "Cuticle tilt", { unit: "°", digits: 1 }),
    ],
  },
];

export const PHYSICS_SETTINGS = [
  physics("stiffness", "Stiffness"),
  physics("hold", "Hold"),
  physics("damping", "Damping"),
  physics("gravity", "Weight"),
  physics("bounce", "Bounce", { when: curly }),
  physics("friction", "Friction"),
  physics("body", "Keep volume"),
  physics("clearance", "Skin distance", mm),
  physics("wind", "Wind response"),
];

export const AREAS: Record<HairArea, string> = {
  scalp: "Scalp",
  brows: "Brows",
  lashes: "Lashes",
  mustache: "Mustache",
  beard: "Beard",
  sideburns: "Sideburns",
  face: "Face",
  body: "Body",
  pelt: "Fur",
};

/** `inverse` names what the brush does the other way around. */
export const GROOM_TOOLS: { id: GroomTool; label: string; key: string; hint: string; inverse?: string }[] = [
  { id: "comb", label: "Comb", key: "C", hint: "Drags hair along with the brush." },
  { id: "grow", label: "Grow", key: "G", hint: "Makes hair longer.", inverse: "Shorten" },
  { id: "cut", label: "Cut", key: "X", hint: "Cuts hair where the brush touches it." },
  { id: "lift", label: "Lift", key: "L", hint: "Raises hair from the skin.", inverse: "Flatten" },
  { id: "smooth", label: "Smooth", key: "S", hint: "Evens out direction and length." },
  { id: "part", label: "Part", key: "P", hint: "Pushes hair to both sides of the stroke." },
  { id: "clump", label: "Clump", key: "K", hint: "Gathers hair into locks.", inverse: "Loosen" },
  { id: "curl", label: "Curl", key: "U", hint: "Strengthens curls.", inverse: "Straighten" },
  { id: "frizz", label: "Frizz", key: "Z", hint: "Roughens hair.", inverse: "Tame" },
  { id: "density", label: "Thicken", key: "D", hint: "Adds hair.", inverse: "Thin out" },
];
