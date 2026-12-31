import { Color, Vector3 } from "three";
import type { Lighting, LightingPreset } from "../backend/types";

interface Light {
  /** Degrees around the head, 0 in front, positive to the character's left. */
  azimuth: number;
  elevation: number;
  /** Lobe sharpness: low is a large softbox, high a small hard source. */
  sharpness: number;
  color: [number, number, number];
}

interface Rig {
  lights: Light[];
  sky: [number, number, number];
  ground: [number, number, number];
  shadow: boolean;
}

/** The first light of each rig casts shadows. */
export const RIGS: Record<LightingPreset, Rig> = {
  studio: {
    lights: [
      { azimuth: -38, elevation: 34, sharpness: 14, color: [1.62, 1.52, 1.42] },
      { azimuth: 52, elevation: 8, sharpness: 5, color: [0.34, 0.37, 0.42] },
      { azimuth: 150, elevation: 28, sharpness: 16, color: [0.85, 0.88, 0.95] },
      { azimuth: -152, elevation: 18, sharpness: 16, color: [0.42, 0.42, 0.44] },
    ],
    sky: [0.17, 0.175, 0.19],
    ground: [0.075, 0.066, 0.06],
    shadow: true,
  },
  portrait: {
    lights: [
      { azimuth: 48, elevation: 38, sharpness: 22, color: [1.95, 1.74, 1.50] },
      { azimuth: -60, elevation: 2, sharpness: 4, color: [0.14, 0.17, 0.22] },
      { azimuth: -146, elevation: 30, sharpness: 24, color: [0.80, 0.90, 1.05] },
    ],
    sky: [0.085, 0.09, 0.105],
    ground: [0.045, 0.036, 0.03],
    shadow: true,
  },
  butterfly: {
    lights: [
      { azimuth: 0, elevation: 46, sharpness: 12, color: [1.85, 1.78, 1.70] },
      { azimuth: 0, elevation: -32, sharpness: 6, color: [0.42, 0.40, 0.38] },
      { azimuth: 160, elevation: 35, sharpness: 18, color: [0.55, 0.57, 0.62] },
    ],
    sky: [0.13, 0.13, 0.14],
    ground: [0.10, 0.09, 0.085],
    shadow: true,
  },
  rim: {
    lights: [
      { azimuth: 134, elevation: 24, sharpness: 24, color: [2.6, 2.45, 2.25] },
      { azimuth: -132, elevation: 20, sharpness: 24, color: [1.5, 1.7, 2.0] },
      { azimuth: 8, elevation: 12, sharpness: 5, color: [0.34, 0.33, 0.33] },
    ],
    sky: [0.055, 0.06, 0.07],
    ground: [0.03, 0.028, 0.026],
    shadow: true,
  },
  overcast: {
    lights: [
      { azimuth: 0, elevation: 74, sharpness: 2.2, color: [1.05, 1.10, 1.16] },
      { azimuth: 20, elevation: 10, sharpness: 2.5, color: [0.32, 0.33, 0.34] },
    ],
    sky: [0.42, 0.45, 0.49],
    ground: [0.17, 0.155, 0.14],
    shadow: true,
  },
  neutral: {
    lights: [
      { azimuth: -28, elevation: 24, sharpness: 5, color: [0.80, 0.80, 0.80] },
      { azimuth: 28, elevation: 24, sharpness: 5, color: [0.80, 0.80, 0.80] },
    ],
    sky: [0.38, 0.38, 0.38],
    ground: [0.24, 0.24, 0.24],
    shadow: false,
  },
};

export function direction(azimuth: number, elevation: number): Vector3 {
  const a = (azimuth * Math.PI) / 180;
  const e = (elevation * Math.PI) / 180;
  return new Vector3(Math.sin(a) * Math.cos(e), Math.sin(e), Math.cos(a) * Math.cos(e));
}

export interface ResolvedLights {
  count: number;
  directions: Vector3[];
  colors: Color[];
  sharpness: number[];
  sky: Color;
  ground: Color;
  exposure: number;
  shadow: boolean;
}

export function resolveLights(l: Lighting, slots: number): ResolvedLights {
  const rig = RIGS[l.preset];
  const at = (i: number) => rig.lights[Math.min(i, rig.lights.length - 1)];
  const index = Array.from({ length: slots }, (_, i) => i);
  return {
    count: rig.lights.length,
    directions: index.map((i) => direction(at(i).azimuth + l.rotation, at(i).elevation)),
    colors: index.map((i) => new Color(...at(i).color).multiplyScalar(l.intensity)),
    sharpness: index.map((i) => at(i).sharpness),
    sky: new Color(...rig.sky).multiplyScalar(Math.sqrt(l.intensity)),
    ground: new Color(...rig.ground).multiplyScalar(Math.sqrt(l.intensity)),
    exposure: 2 ** l.exposure,
    shadow: rig.shadow,
  };
}
