import {
  BufferAttribute, DataTexture, FloatType, GLSL3, InstancedBufferAttribute, InstancedBufferGeometry, Mesh, NearestFilter, RGBAFormat, ShaderMaterial,
  Vector3, DoubleSide,
} from "three";
import type { Bundle } from "../backend/bundle";
import type { Follower } from "./follower";
import type { HeadMesh, ModelMeta, Uniforms } from "./head";
import { hairDepthFragment, hairFragment, hairVertex, MAX_CONTROLS, POINTS_WIDTH } from "./shaders/hair";

interface Attributes {
  width: Float32Array;
  control?: Uint8Array;
  weight?: Uint8Array;
}

/** A set of strands drawn as instanced ribbons. */
class Ribbons {
  readonly mesh: Mesh<InstancedBufferGeometry, ShaderMaterial>;
  readonly shadow: Mesh<InstancedBufferGeometry, ShaderMaterial>;
  readonly points: Float32Array;
  readonly texture: DataTexture;
  readonly uniforms: Uniforms;

  constructor(readonly count: number, readonly per: number, attributes: Attributes, lights: Uniforms, brow: boolean) {
    const rows = Math.ceil((count * per) / POINTS_WIDTH);
    this.points = new Float32Array(rows * POINTS_WIDTH * 4);
    this.texture = new DataTexture(this.points, POINTS_WIDTH, rows, RGBAFormat, FloatType);
    this.texture.minFilter = this.texture.magFilter = NearestFilter;

    const g = new InstancedBufferGeometry();
    const corners = new Float32Array(per * 2 * 3);
    const index: number[] = [];
    for (let i = 0; i < per; i++) {
      corners.set([i, -1, 0, i, 1, 0], i * 6);
      if (i + 1 < per) index.push(i * 2, i * 2 + 1, i * 2 + 2, i * 2 + 1, i * 2 + 3, i * 2 + 2);
    }
    g.setAttribute("position", new BufferAttribute(corners, 3));
    g.setIndex(index);
    g.setAttribute("aWidth", new InstancedBufferAttribute(attributes.width, 1));
    const half = (source: Uint8Array | undefined, from: number) => {
      const out = new Uint8Array(count * 4);
      if (source) for (let s = 0; s < count; s++) out.set(source.subarray(s * 8 + from, s * 8 + from + 4), s * 4);
      return out;
    };
    g.setAttribute("aControlRoot", new InstancedBufferAttribute(half(attributes.control, 0), 4));
    g.setAttribute("aControlTip", new InstancedBufferAttribute(half(attributes.control, 4), 4));
    g.setAttribute("aWeightRoot", new InstancedBufferAttribute(half(attributes.weight, 0), 4, true));
    g.setAttribute("aWeightTip", new InstancedBufferAttribute(half(attributes.weight, 4), 4, true));
    g.instanceCount = count;

    this.uniforms = {
      ...lights,
      uPoints: { value: this.texture },
      uPerStrand: { value: per },
      uControl: { value: Array.from({ length: MAX_CONTROLS }, () => new Vector3()) },
      uCarried: { value: attributes.control ? 1 : 0 },
      uThicken: { value: 1 },
      uColor: { value: new Vector3() },
      uGray: { value: 0 },
      uOpacity: { value: 1 },
      uBrow: { value: brow ? 1 : 0 },
    };
    this.mesh = new Mesh(g, new ShaderMaterial({
      glslVersion: GLSL3, vertexShader: hairVertex, fragmentShader: hairFragment, uniforms: this.uniforms, alphaToCoverage: true, side: DoubleSide,
    }));
    this.shadow = new Mesh(g, new ShaderMaterial({
      glslVersion: GLSL3, vertexShader: hairVertex, fragmentShader: hairDepthFragment, side: DoubleSide,
      uniforms: { ...this.uniforms, uPixel: lights.uShadowPixel },
    }));
    for (const m of [this.mesh, this.shadow]) m.frustumCulled = false;
  }

  dispose() {
    this.mesh.geometry.dispose();
    this.mesh.material.dispose();
    this.shadow.material.dispose();
    this.texture.dispose();
  }
}

/** Lashes or brows, re-rooted whenever the skin under them moves. */
export class RootedStrands {
  readonly ribbons: Ribbons;
  private readonly slots: Int32Array;
  private readonly bary: Float32Array;
  private readonly offset: Float32Array;

  constructor(model: Bundle<ModelMeta>, info: ModelMeta["strands"][number], private readonly follower: Follower, lights: Uniforms) {
    this.ribbons = new Ribbons(info.strands, info.points, { width: model.f32(`${info.id}.width`) }, lights, true);
    this.slots = Int32Array.from(model.u16(`${info.id}.root`), (v) => follower.index(v) * 3);
    this.bary = model.f32(`${info.id}.bary`);
    this.offset = model.f32(`${info.id}.offset`);
  }

  update(length: number) {
    const { posed } = this.follower;
    const { count, per, points, texture } = this.ribbons;
    const x = new Vector3();
    const y = new Vector3();
    const n = new Vector3();
    const e = new Vector3();
    for (let s = 0; s < count; s++) {
      const [a, b, c] = [this.slots[s * 3], this.slots[s * 3 + 1], this.slots[s * 3 + 2]];
      x.set(posed[b] - posed[a], posed[b + 1] - posed[a + 1], posed[b + 2] - posed[a + 2]).normalize();
      e.set(posed[c] - posed[a], posed[c + 1] - posed[a + 1], posed[c + 2] - posed[a + 2]);
      n.crossVectors(x, e).normalize();
      y.crossVectors(n, x);
      const [u, v, w] = [this.bary[s * 3], this.bary[s * 3 + 1], this.bary[s * 3 + 2]];
      const root = [0, 1, 2].map((k) => posed[a + k] * u + posed[b + k] * v + posed[c + k] * w);
      for (let i = 0; i < per; i++) {
        const at = (s * per + i) * 4;
        const o = (s * per + i) * 3;
        const [ox, oy, oz] = [this.offset[o] * length, this.offset[o + 1] * length, this.offset[o + 2] * length];
        points[at] = root[0] + x.x * ox + y.x * oy + n.x * oz;
        points[at + 1] = root[1] + x.y * ox + y.y * oy + n.y * oz;
        points[at + 2] = root[2] + x.z * ox + y.z * oy + n.z * oz;
      }
    }
    texture.needsUpdate = true;
  }
}

export interface HairMeta {
  id: string;
  strands: number;
  points: number;
}

/** A hairstyle carried by the scalp. */
export class Hair {
  readonly id: string;
  readonly ribbons: Ribbons;
  private readonly control: Uint16Array;

  constructor(bundle: Bundle<HairMeta>, lights: Uniforms, private readonly template: Float32Array) {
    const { id, strands, points } = bundle.meta;
    this.id = id;
    this.ribbons = new Ribbons(strands, points, { width: bundle.f32("width"), control: bundle.u8("control"), weight: bundle.u8("weight") }, lights, false);
    const source = bundle.f32("points");
    const buried = bundle.u8("occlusion");
    for (let i = 0; i < strands * points; i++) {
      this.ribbons.points.set([source[i * 3], source[i * 3 + 1], source[i * 3 + 2], buried[i] / 255], i * 4);
    }
    this.ribbons.texture.needsUpdate = true;
    this.control = bundle.u16("controlVertex");
  }

  follow(head: HeadMesh) {
    const slots = this.ribbons.uniforms.uControl.value as Vector3[];
    this.control.forEach((v, i) => {
      slots[i].set(
        head.rest[v * 3] - this.template[v * 3],
        head.rest[v * 3 + 1] - this.template[v * 3 + 1],
        head.rest[v * 3 + 2] - this.template[v * 3 + 2],
      );
    });
  }

  /** Draw a share of the strands, made wider to keep the volume. */
  setDensity(share: number) {
    this.ribbons.mesh.geometry.instanceCount = Math.round(this.ribbons.count * share);
    this.ribbons.uniforms.uThicken.value = 1 / Math.sqrt(share);
  }
}
