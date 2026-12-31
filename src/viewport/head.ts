import {
  BufferAttribute, BufferGeometry, Color, DataArrayTexture, DoubleSide, GLSL3, Group, HalfFloatType, LineSegments, Matrix3, Mesh, NearestFilter,
  RGBAFormat, ShaderMaterial, Texture, Vector2, Vector3, Vector4, type IUniform, CustomBlending, OneFactor, AddEquation,
} from "three";
import type { Bundle, GeometryPacket } from "../backend/bundle";
import type { Appearance, Configuration, Shading, Snapshot, Vec3 } from "../backend/types";
import { MAX_SHAPES } from "./shaders/deform";
import { corneaFragment, eyeFragment, eyeVertex } from "./shaders/eye";
import { mouthFragment, mouthVertex } from "./shaders/mouth";
import { capFragment, capVertex, depthFragment, depthVertex, skinFragment, skinVertex, wireFragment } from "./shaders/skin";

export interface ModelMeta {
  vertices: number;
  renderVertices: number;
  shapes: string[];
  morphWidth: number;
  morphRows: number;
  handles: { id: string; vertex: number }[];
}

export type Uniforms = Record<string, IUniform>;

export interface HeadTextures {
  skin: [Texture, Texture, Texture];
  bust: [Texture, Texture, Texture];
  pores: Texture;
  iris: Texture;
}

const CONFIGURATIONS: Configuration[] = ["head", "head_neck", "head_shoulders"];
const CLAY = new Color(0.50, 0.475, 0.455);
const CLAY_DARK = new Color(0.115, 0.115, 0.12);

/** Color of short hair on the skin, and how much of the skin it covers. */
export interface Undercoat {
  cover: number;
  color: Vec3;
}

/** Skin, eyes and mouth. Geometry arrives from the core; the GPU poses it. */
export class HeadMesh {
  readonly group = new Group();
  /** Same surfaces with a depth-only material, for the shadow map. */
  readonly shadow = new Group();
  readonly morph: Uniforms;
  readonly eyes = [new Vector4(0, 0, 0, 1), new Vector4(0, 0, 0, 1)];

  private readonly position: BufferAttribute;
  private readonly normal: BufferAttribute;
  /** Light the hair lets through to each vertex: mean and direction. */
  private readonly hair: BufferAttribute;
  private shades: Uint8Array[] = [];
  private readonly byModel: Uint32Array;
  private readonly modelStart: Uint32Array;
  private readonly cut: number[] = [];
  private readonly surfaces = new Map<string, BufferGeometry>();
  private readonly skin: ShaderMaterial;
  private readonly bust: ShaderMaterial;
  private readonly eyeMaterials: ShaderMaterial[] = [];
  private readonly corneas: Mesh[] = [];
  private readonly mouth: ShaderMaterial[] = [];
  private readonly wires: LineSegments;
  private readonly parts: { skin: Mesh; bust: Mesh; cap: Mesh; depthSkin: Mesh; depthBust: Mesh; shadowSkin: Mesh; shadowBust: Mesh };
  private readonly a: Uint16Array;
  private readonly b: Uint16Array;
  private readonly t: Float32Array;
  private configuration: Configuration = "head_shoulders";
  /** Rest positions and normals per model vertex, as last received. */
  readonly rest: Float32Array<ArrayBuffer>;
  private readonly restNormal: Float32Array<ArrayBuffer>;

  constructor(private readonly model: Bundle<ModelMeta>, lights: Uniforms, textures: HeadTextures) {
    const meta = model.meta;
    const count = meta.renderVertices;
    this.a = model.u16("a");
    this.b = model.u16("b");
    this.t = model.f32("t");
    this.rest = new Float32Array(meta.vertices * 3);
    this.restNormal = new Float32Array(meta.vertices * 3);
    this.position = new BufferAttribute(new Float32Array(count * 3), 3);
    this.normal = new BufferAttribute(new Float32Array(count * 3), 3);

    // Render vertices grouped by the model vertex they copy.
    this.modelStart = new Uint32Array(meta.vertices + 1);
    for (let i = 0; i < count; i++) if (this.t[i] === 0) this.modelStart[this.a[i] + 1]++;
    for (let v = 0; v < meta.vertices; v++) this.modelStart[v + 1] += this.modelStart[v];
    this.byModel = new Uint32Array(this.modelStart[meta.vertices]);
    const fill = this.modelStart.slice();
    for (let i = 0; i < count; i++) {
      if (this.t[i] === 0) this.byModel[fill[this.a[i]]++] = i;
      else this.cut.push(i);
    }

    const layers = (name: string) => {
      const texture = new DataArrayTexture(model.u16(name), meta.morphWidth, meta.morphRows, meta.shapes.length);
      texture.format = RGBAFormat;
      texture.type = HalfFloatType;
      texture.minFilter = texture.magFilter = NearestFilter;
      texture.needsUpdate = true;
      return texture;
    };
    this.morph = {
      uMorphPosition: { value: layers("morph.position") },
      uMorphNormal: { value: layers("morph.normal") },
      uMorphWidth: { value: meta.morphWidth },
      uMorphCount: { value: 0 },
      uMorph: { value: Array.from({ length: MAX_SHAPES }, () => new Vector2()) },
      uEyes: { value: this.eyes },
      uLidClosed: { value: new Vector2() },
    };

    const expand = (source: Float32Array | Uint8Array, size: number) => {
      const out = source instanceof Float32Array ? new Float32Array(count * size) : new Uint8Array(count * size);
      for (let i = 0; i < count; i++) {
        for (let k = 0; k < size; k++) {
          const p = source[this.a[i] * size + k];
          out[i * size + k] = p + (source[this.b[i] * size + k] - p) * this.t[i];
        }
      }
      return new BufferAttribute(out, size, !(source instanceof Float32Array));
    };
    this.hair = new BufferAttribute(new Uint8Array(count * 4).map((_, i) => (i % 4 ? 128 : 255)), 4, true);
    const shared = {
      aHair: this.hair,
      position: this.position,
      normal: this.normal,
      uv: new BufferAttribute(model.f32("uv"), 2),
      aTemplate: expand(model.f32("template"), 3),
      aGuard: expand(model.f32("guard"), 1),
      aMask: expand(model.u8("mask"), 4),
      aDepth: expand(model.u8("depth"), 1),
    };
    const surface = (name: string) => {
      const g = new BufferGeometry();
      for (const [key, attribute] of Object.entries(shared)) g.setAttribute(key, attribute);
      g.setIndex(new BufferAttribute(model.u16(name), 1));
      this.surfaces.set(name, g);
      return g;
    };
    for (const c of CONFIGURATIONS) for (const part of ["skin", "bust", "cap"]) surface(`${c}.${part}`);

    const material = (vertexShader: string, fragmentShader: string, uniforms: Uniforms, extra: object = {}) =>
      new ShaderMaterial({ glslVersion: GLSL3, vertexShader, fragmentShader, uniforms, ...extra });
    const clay = { uClay: { value: 0 }, uClayColor: { value: CLAY } };
    const skinUniforms = (maps: Texture[]): Uniforms => ({
      ...lights, ...this.morph, ...clay,
      uTissue: { value: maps[0] }, uSurface: { value: maps[1] }, uNormalMap: { value: maps[2] }, uPores: { value: textures.pores },
      uMelanin: { value: 0 }, uBlood: { value: 0 }, uCarotene: { value: 0 }, uVariation: { value: 1 }, uFreckles: { value: 0 }, uDetail: { value: 1 },
      uGloss: { value: 0.5 }, uLipColor: { value: 0.5 }, uHairColor: { value: new Vector3() }, uScalp: { value: 0 }, uPeltColor: { value: new Vector3() }, uPelt: { value: 0 }, uMouthOpen: { value: 0 }, uPoreLevel: { value: 1 },
    });
    // Pushed back so wireframe lines sit on top.
    const offset = { polygonOffset: true, polygonOffsetFactor: 1, polygonOffsetUnits: 1 };
    this.skin = material(skinVertex, skinFragment, skinUniforms(textures.skin), { ...offset, side: DoubleSide });
    this.bust = material(skinVertex, skinFragment, skinUniforms(textures.bust), offset);
    const cap = material(capVertex, capFragment, { ...lights, ...this.morph }, offset);
    const depth = material(depthVertex, depthFragment, this.morph, { side: DoubleSide });
    const before = material(depthVertex, depthFragment, this.morph, { polygonOffset: true, polygonOffsetFactor: 1, polygonOffsetUnits: 2, side: DoubleSide, colorWrite: false });

    const add = (geometry: BufferGeometry, m: ShaderMaterial, to = this.group) => {
      const mesh = new Mesh(geometry, m);
      mesh.frustumCulled = false;
      mesh.matrixAutoUpdate = false;
      to.add(mesh);
      return mesh;
    };
    const first = (part: string) => this.surfaces.get(`head_shoulders.${part}`)!;
    this.parts = {
      skin: add(first("skin"), this.skin),
      bust: add(first("bust"), this.bust),
      cap: add(first("cap"), cap),
      depthSkin: add(first("skin"), before),
      depthBust: add(first("bust"), before),
      shadowSkin: add(first("skin"), depth, this.shadow),
      shadowBust: add(first("bust"), depth, this.shadow),
    };

    // Skin is expensive. Its depth and then hair come first, so that only
    // the skin that stays visible is shaded.
    this.parts.depthSkin.renderOrder = this.parts.depthBust.renderOrder = -1;
    this.parts.skin.renderOrder = this.parts.bust.renderOrder = 1;

    ["l", "r"].forEach((side, k) => {
      const uniforms: Uniforms = {
        ...lights, ...clay, uEye: { value: this.eyes[k] }, uGaze: { value: new Matrix3() }, uIris: { value: textures.iris },
        uIrisOuter: { value: new Vector3() }, uIrisInner: { value: new Vector3() }, uPupil: { value: 0.35 }, uRedness: { value: 0.2 },
        uLidInner: { value: new Vector3() }, uLidOuter: { value: new Vector3(1, 0, 0) }, uLidUpper: { value: 1 }, uLidLower: { value: -1 },
      };
      const eye = material(eyeVertex, eyeFragment, uniforms);
      this.eyeMaterials.push(eye);
      add(surface(`eye_${side}`), eye);
      const film = material(eyeVertex, corneaFragment, uniforms, {
        transparent: true, depthWrite: false, blending: CustomBlending, blendEquation: AddEquation, blendSrc: OneFactor, blendDst: OneFactor,
      });
      this.corneas.push(add(surface(`cornea_${side}`), film));
    });

    for (const name of ["teeth_upper", "teeth_lower", "tongue"]) {
      const m = material(mouthVertex, mouthFragment, { ...lights, ...this.morph, ...clay, uTongue: { value: name === "tongue" ? 1 : 0 }, uMouthOpen: this.skin.uniforms.uMouthOpen });
      this.mouth.push(m);
      add(surface(name), m);
    }
    this.bust.uniforms.uMouthOpen = this.skin.uniforms.uMouthOpen;

    const line = material(depthVertex, wireFragment, { ...this.morph, uLine: { value: new Vector4(0.80, 0.55, 0.38, 0.55) } }, { transparent: true, depthWrite: false });
    this.wires = new LineSegments(new BufferGeometry(), line);
    this.wires.frustumCulled = false;
    this.wires.visible = false;
    this.group.add(this.wires);
  }

  /** Hair over the skin, one array per dense group. */
  setShades(shades: Uint8Array[]) {
    if (shades.length === this.shades.length && shades.every((s, i) => s === this.shades[i])) return;
    this.shades = shades;
    const out = this.hair.array;
    for (let i = 0; i < this.a.length; i++) {
      const [a, b, t] = [this.a[i] * 4, this.b[i] * 4, this.t[i]];
      const open = [1, 0, 0, 0];
      for (const s of shades) {
        const at = (k: number) => s[a + k] + (s[b + k] - s[a + k]) * t;
        const mean = at(0) / 255;
        for (let k = 1; k < 4; k++) open[k] = open[k] * mean + (at(k) - 128) * open[0];
        open[0] *= mean;
      }
      out[i * 4] = Math.round(open[0] * 255);
      for (let k = 1; k < 4; k++) out[i * 4 + k] = Math.min(255, Math.max(0, Math.round(128 + open[k])));
    }
    this.hair.needsUpdate = true;
  }

  /** Copy a geometry packet into the vertex buffers, touching only what moved. */
  applyGeometry(packet: GeometryPacket): boolean {
    this.eyes[0].fromArray(packet.eyes, 0);
    this.eyes[1].fromArray(packet.eyes, 4);
    const position = this.position.array as Float32Array;
    const normal = this.normal.array as Float32Array;
    this.position.clearUpdateRanges();
    this.normal.clearUpdateRanges();
    if (!packet.index) {
      this.rest.set(packet.positions);
      this.restNormal.set(packet.normals);
      for (let i = 0; i < this.a.length; i++) if (this.t[i] === 0) this.copy(this.a[i], i, position, normal);
    } else {
      if (packet.index.length === 0) return false;
      let low = Infinity;
      let high = -1;
      packet.index.forEach((v, k) => {
        for (let c = 0; c < 3; c++) {
          this.rest[v * 3 + c] = packet.positions[k * 3 + c];
          this.restNormal[v * 3 + c] = packet.normals[k * 3 + c];
        }
        for (let j = this.modelStart[v]; j < this.modelStart[v + 1]; j++) {
          const i = this.byModel[j];
          this.copy(v, i, position, normal);
          low = Math.min(low, i);
          high = Math.max(high, i);
        }
      });
      // Cut vertices follow their edge; there are only a few hundred.
      if (this.cut.length) high = Math.max(high, this.cut[this.cut.length - 1]);
      for (const attribute of [this.position, this.normal]) {
        const split = this.cut.length ? this.cut[0] : high + 1;
        const bodyHigh = Math.min(high, split - 1);
        if (bodyHigh >= low) attribute.addUpdateRange(low * 3, (bodyHigh - low + 1) * 3);
        if (this.cut.length) attribute.addUpdateRange(split * 3, this.cut.length * 3);
      }
    }
    for (const i of this.cut) {
      const [a, b, t] = [this.a[i] * 3, this.b[i] * 3, this.t[i]];
      for (let c = 0; c < 3; c++) {
        position[i * 3 + c] = this.rest[a + c] + (this.rest[b + c] - this.rest[a + c]) * t;
        normal[i * 3 + c] = this.restNormal[a + c] + (this.restNormal[b + c] - this.restNormal[a + c]) * t;
      }
    }
    this.position.needsUpdate = true;
    this.normal.needsUpdate = true;
    return true;
  }

  private copy(v: number, i: number, position: Float32Array, normal: Float32Array) {
    for (let c = 0; c < 3; c++) {
      position[i * 3 + c] = this.rest[v * 3 + c];
      normal[i * 3 + c] = this.restNormal[v * 3 + c];
    }
  }

  setWeights(weights: ArrayLike<number>) {
    const slots = this.morph.uMorph.value as Vector2[];
    let count = 0;
    for (let k = 0; k < weights.length; k++) if (Math.abs(weights[k]) > 1e-4) slots[count++].set(k, weights[k]);
    this.morph.uMorphCount.value = count;
    const at = (name: string) => weights[this.model.meta.shapes.indexOf(name)] ?? 0;
    (this.morph.uLidClosed.value as Vector2).set(at("eyes_closed_l"), at("eyes_closed_r"));
    this.skin.uniforms.uMouthOpen.value = Math.min(1, at("jaw_drop") * 2.2 + 0.5 * at("lower_lip_depressor_l") + 0.5 * at("upper_lip_raiser_l"));
  }

  setGaze(yaw: number, pitch: number) {
    const [y, x] = [(yaw * Math.PI) / 180, (-pitch * Math.PI) / 180];
    const [cy, sy, cx, sx] = [Math.cos(y), Math.sin(y), Math.cos(x), Math.sin(x)];
    for (const m of this.eyeMaterials) (m.uniforms.uGaze.value as Matrix3).set(cy, sy * sx, sy * cx, 0, cx, -sx, -sy, cy * sx, cy * cx);
  }

  /** Lid landmarks drive the soft shadow the lids cast on the eyeballs. */
  setLids(at: (handle: string) => Vector3) {
    ["l", "r"].forEach((side, k) => {
      const u = this.eyeMaterials[k].uniforms;
      (u.uLidInner.value as Vector3).copy(at(`eye_inner_${side}`));
      (u.uLidOuter.value as Vector3).copy(at(`eye_outer_${side}`));
      u.uLidUpper.value = at(`lid_upper_${side}`).y;
      u.uLidLower.value = at(`lid_lower_${side}`).y;
    });
  }

  /** `scalp` and `pelt` tint the skin below dense hair and fur. */
  setAppearance(s: Snapshot, scalp: Undercoat, pelt: Undercoat) {
    const look: Appearance = s.document.appearance;
    for (const m of [this.skin, this.bust]) {
      const u = m.uniforms;
      u.uMelanin.value = look.skin_melanin;
      u.uBlood.value = look.skin_blood;
      u.uCarotene.value = look.skin_carotene;
      u.uVariation.value = look.skin_variation;
      u.uFreckles.value = look.freckles;
      u.uDetail.value = look.skin_detail;
      u.uGloss.value = look.skin_gloss;
      u.uLipColor.value = look.lip_color;
      u.uScalp.value = scalp.cover;
      (u.uHairColor.value as Vector3).fromArray(scalp.color);
      u.uPelt.value = pelt.cover;
      (u.uPeltColor.value as Vector3).fromArray(pelt.color);
    }
    for (const m of this.eyeMaterials) {
      (m.uniforms.uIrisOuter.value as Vector3).fromArray(s.iris[0]);
      (m.uniforms.uIrisInner.value as Vector3).fromArray(s.iris[1]);
      m.uniforms.uPupil.value = 0.24 + 0.34 * look.pupil_size;
      m.uniforms.uRedness.value = look.sclera_redness;
    }
  }

  setConfiguration(c: Configuration) {
    if (c === this.configuration && this.wires.geometry.index) return;
    this.configuration = c;
    const { skin, bust, cap, depthSkin, depthBust, shadowSkin, shadowBust } = this.parts;
    skin.geometry = depthSkin.geometry = shadowSkin.geometry = this.surfaces.get(`${c}.skin`)!;
    bust.geometry = depthBust.geometry = shadowBust.geometry = this.surfaces.get(`${c}.bust`)!;
    cap.geometry = this.surfaces.get(`${c}.cap`)!;
    this.wires.geometry = this.edges(c);
  }

  setShading(mode: Shading) {
    const plain = mode === "realistic" ? 0 : 1;
    for (const m of [this.skin, this.bust, ...this.eyeMaterials, ...this.mouth]) {
      m.uniforms.uClay.value = plain;
      m.uniforms.uClayColor.value = mode === "wireframe" ? CLAY_DARK : CLAY;
    }
    for (const c of this.corneas) c.visible = !plain;
    this.wires.visible = mode === "wireframe";
  }

  setDetail(high: boolean) {
    this.skin.uniforms.uPoreLevel.value = high ? 1 : 0;
    this.bust.uniforms.uPoreLevel.value = high ? 1 : 0;
  }

  /** Quad edges of the visible surface, without triangulation diagonals. */
  private edges(c: Configuration): BufferGeometry {
    const name = `${c}.wire`;
    const known = this.surfaces.get(name);
    if (known) return known;
    const pairs = this.model.u16("diagonals");
    const key = (a: number, b: number) => (a < b ? a * 65536 + b : b * 65536 + a);
    const seen = new Set<number>();
    for (let i = 0; i < pairs.length; i += 2) seen.add(key(pairs[i], pairs[i + 1]));
    const lines: number[] = [];
    for (const part of [`${c}.skin`, `${c}.bust`, "eye_l", "eye_r"]) {
      const index = this.model.u16(part);
      for (let i = 0; i < index.length; i += 3) {
        for (let k = 0; k < 3; k++) {
          const [p, q] = [index[i + k], index[i + ((k + 1) % 3)]];
          const id = key(this.t[p] ? p + 40000 : this.a[p], this.t[q] ? q + 40000 : this.a[q]);
          if (seen.has(id)) continue;
          seen.add(id);
          lines.push(p, q);
        }
      }
    }
    const g = new BufferGeometry();
    for (const [k, attribute] of Object.entries(this.parts.skin.geometry.attributes)) g.setAttribute(k, attribute);
    g.setIndex(new BufferAttribute(new Uint16Array(lines), 1));
    this.surfaces.set(name, g);
    return g;
  }
}
