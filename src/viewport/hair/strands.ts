import {
  AddEquation, BufferAttribute, BufferGeometry, CustomBlending, DataTexture, DoubleSide, FloatType, GLSL3, InstancedBufferAttribute,
  InstancedBufferGeometry, LineSegments, Mesh, NearestFilter, OneFactor, RGBAFormat, ShaderMaterial, UnsignedByteType, Vector3, WebGLRenderTarget,
  type WebGLRenderer,
} from "three";
import type { Bundle } from "../../backend/bundle";
import type { HairGroup, HairLook } from "../../backend/types";
import { Follower } from "../follower";
import type { HeadMesh, ModelMeta, Uniforms } from "../head";
import { fill } from "../pass";
import { screenVertex } from "../shaders/display";
import {
  CROSSING, frontFragment, frontVertex, guideFragment, guideVertex, hairFragment, hairVertex, layersFragment, lightFragment, poseFragment, POINTS_WIDTH,
} from "../shaders/hair";

export interface HairMeta {
  id: string;
  key: string;
  /** Fewer strands, while an edit is in progress. */
  draft: boolean;
  attach: "skin" | "guides" | "tie";
  strands: number;
  points: number;
  guides: number;
  guidePoints: number;
}

/** Points of a group that is always drawn whole, such as brows. */
const FEW = 20_000;
const ATTACH = { skin: 0, guides: 1, tie: 2 } as const;

function data(texels: number, type: typeof FloatType | typeof UnsignedByteType = FloatType) {
  const rows = Math.max(1, Math.ceil(texels / POINTS_WIDTH));
  const size = rows * POINTS_WIDTH * 4;
  const texture = new DataTexture(type === FloatType ? new Float32Array(size) : new Uint8Array(size), POINTS_WIDTH, rows, RGBAFormat, type);
  texture.minFilter = texture.magFilter = NearestFilter;
  texture.needsUpdate = true;
  return texture;
}

function target(like: DataTexture, type: typeof FloatType | typeof UnsignedByteType) {
  const { width, height } = like.image;
  return new WebGLRenderTarget(width, height, { type, format: RGBAFormat, minFilter: NearestFilter, magFilter: NearestFilter, depthBuffer: false });
}

const floats = (t: DataTexture) => t.image.data as Float32Array;

/** Copy triples into texels of four. */
function widen(from: Float32Array, to: Float32Array) {
  for (let i = 0, j = 0; i < from.length; i += 3, j += 4) {
    to[j] = from[i];
    to[j + 1] = from[i + 1];
    to[j + 2] = from[i + 2];
  }
}

/** One hair group on the GPU: posed by its guides, lit and drawn. */
export class StrandMesh {
  readonly mesh: Mesh<InstancedBufferGeometry, ShaderMaterial>;
  /** Drawn from the light, for the first hair and for the layers behind it. */
  readonly front: Mesh<InstancedBufferGeometry, ShaderMaterial>;
  readonly layers: Mesh<InstancedBufferGeometry, ShaderMaterial>;
  readonly guides: LineSegments<BufferGeometry, ShaderMaterial>;
  readonly meta: HairMeta;
  /** Light that gets through to each vertex of the head; empty for sparse hair. */
  shade: Uint8Array;

  private readonly rest: DataTexture;
  private readonly around: DataTexture;
  private readonly strand: DataTexture;
  private readonly roots: DataTexture;
  private readonly guideRest: DataTexture;
  private readonly posed: WebGLRenderTarget;
  private readonly lit: WebGLRenderTarget;
  private readonly poser: ShaderMaterial;
  private readonly lighter: ShaderMaterial;
  private readonly follower: Follower;
  private readonly slots: Int32Array;
  private readonly bary: Float32Array;
  private readonly width: number;
  private readonly full: ShaderMaterial;
  /** Lights strand points instead of pixels. */
  private readonly quick: ShaderMaterial;
  private readonly shadowGeometry: InstancedBufferGeometry;
  /** Strands in use by the camera and the light, and how many are posed. */
  private used = 0;
  private ready = 0;

  constructor(bundle: Bundle<HairMeta>, model: Bundle<ModelMeta>, head: HeadMesh, lights: Uniforms) {
    const { meta } = bundle;
    this.meta = meta;
    this.shade = bundle.u8("shade");
    const { strands, points } = meta;
    const total = strands * points;

    this.rest = data(total);
    const source = bundle.f32("points");
    widen(source, floats(this.rest));
    this.around = data(total, UnsignedByteType);
    (this.around.image.data as Uint8Array).set(bundle.u8("light"));

    const guides = bundle.f32("guides");
    this.guideRest = data(guides.length / 3);
    widen(guides, floats(this.guideRest));

    const ids = bundle.u16("root");
    this.bary = bundle.f32("bary");
    this.follower = new Follower(model, ids, head);
    this.slots = Int32Array.from(ids, (v) => this.follower.index(v) * 3);
    this.strand = data(strands * 3);
    this.roots = data(strands * 3);
    const [guide, blend, reach, template] = [bundle.u16("guide"), bundle.f32("blend"), bundle.f32("reach"), model.f32("template")];
    this.write(floats(this.strand), template, Int32Array.from(ids, (v) => v * 3));
    // The rest frame takes the last two texels of a strand; its guides the
    // first, as the rest position is the first point.
    for (let k = 0; k < strands; k++) floats(this.strand).set([guide[k * 2], guide[k * 2 + 1], blend[k], reach[k]], k * 12);

    this.posed = target(this.rest, FloatType);
    this.lit = target(this.rest, UnsignedByteType);
    const pass = (fragmentShader: string, uniforms: Uniforms) =>
      new ShaderMaterial({ glslVersion: GLSL3, vertexShader: screenVertex, fragmentShader, uniforms, depthTest: false, depthWrite: false });
    this.poser = pass(poseFragment, {
      uRest: { value: this.rest }, uStrand: { value: this.strand }, uRoots: { value: this.roots }, uGuides: { value: this.guideRest },
      uPose: { value: null }, uPer: { value: points }, uCount: { value: strands }, uGuidePer: { value: meta.guidePoints }, uPoseOffset: { value: 0 },
      uAttach: { value: ATTACH[meta.attach] }, uCurlRadius: { value: 0 },
    });
    this.lighter = pass(lightFragment, { ...lights, uPoints: { value: this.posed.texture } });

    const width = bundle.f32("width");
    this.width = width.reduce((a, b) => a + b, 0) / Math.max(1, width.length);
    const [widths, tints] = [new InstancedBufferAttribute(width, 1), new InstancedBufferAttribute(bundle.u8("tint"), 4, true)];
    const geometry = ribbon(points, widths, tints);
    this.shadowGeometry = ribbon(points, widths, tints);
    const shape = { uPoints: { value: this.posed.texture }, uPer: { value: points }, uTaper: { value: 0 } };
    const material = (vertexShader: string, fragmentShader: string, uniforms: Uniforms, extra: object = {}) =>
      new ShaderMaterial({ glslVersion: GLSL3, vertexShader, fragmentShader, uniforms, side: DoubleSide, ...extra });
    const look: Uniforms = {
      ...lights, ...shape, uThicken: { value: 1 }, uLit: { value: this.lit.texture }, uAround: { value: this.around },
      uAbsorption: { value: new Vector3() }, uGray: { value: 0 }, uVariation: { value: 0 }, uRootShade: { value: 0 }, uTipFade: { value: 0 },
      uRough: { value: 0.3 }, uAzimuth: { value: 0.35 }, uTilt: { value: 0 }, uWet: { value: 0 }, uCrossing: { value: CROSSING }, uSparse: { value: 0 },
    };
    this.full = material(hairVertex, hairFragment, look);
    this.quick = material(hairVertex, hairFragment, look, { defines: { QUICK: "" } });
    this.mesh = new Mesh(geometry, this.full);
    const fromLight = { ...shape, uPixel: lights.uShadowPixel, uThicken: { value: 1 } };
    this.front = new Mesh(this.shadowGeometry, material(frontVertex, frontFragment, fromLight));
    this.layers = new Mesh(this.shadowGeometry, material(frontVertex, layersFragment, { ...fromLight, uFront: lights.uHairFront, uWeight: { value: 1 } }, {
      depthTest: false, depthWrite: false, transparent: true, blending: CustomBlending, blendEquation: AddEquation, blendSrc: OneFactor, blendDst: OneFactor,
    }));
    this.guides = new LineSegments(lines(meta), new ShaderMaterial({
      glslVersion: GLSL3, vertexShader: guideVertex, fragmentShader: guideFragment, transparent: true, depthWrite: false,
      uniforms: { uPose: this.poser.uniforms.uPose, uPoseOffset: this.poser.uniforms.uPoseOffset },
    }));
    this.guides.visible = false;
    for (const m of [this.mesh, this.front, this.layers, this.guides]) {
      m.frustumCulled = false;
      m.matrixAutoUpdate = false;
    }
  }

  /** Position and frame of the skin under every root, three texels each. */
  private write(out: Float32Array, p: ArrayLike<number>, slots: Int32Array) {
    const frames = this.meta.attach === "skin";
    const [x, e, n] = [new Vector3(), new Vector3(), new Vector3()];
    for (let k = 0; k < this.meta.strands; k++) {
      const [a, b, c] = [slots[k * 3], slots[k * 3 + 1], slots[k * 3 + 2]];
      const [u, v, w] = [this.bary[k * 3], this.bary[k * 3 + 1], this.bary[k * 3 + 2]];
      const at = k * 12;
      for (let i = 0; i < 3; i++) out[at + i] = p[a + i] * u + p[b + i] * v + p[c + i] * w;
      if (!frames) continue;
      x.set(p[b] - p[a], p[b + 1] - p[a + 1], p[b + 2] - p[a + 2]).normalize().toArray(out, at + 4);
      e.set(p[c] - p[a], p[c + 1] - p[a + 1], p[c + 2] - p[a + 2]);
      n.crossVectors(x, e).normalize().toArray(out, at + 8);
    }
  }

  /** Follow the skin after the head or its expression changed. */
  follow(weights: ArrayLike<number>, closed: [number, number]) {
    this.follower.update(weights, closed);
    this.write(floats(this.roots), this.follower.posed, this.slots);
    this.roots.needsUpdate = true;
  }

  /** Whether guide poses for this shape of guides fit these strands. */
  fits(guides: number, per: number): boolean {
    return this.meta.guides === guides && this.meta.guidePoints === per;
  }

  setPose(texture: DataTexture, offset: number) {
    this.poser.uniforms.uPose.value = texture;
    this.poser.uniforms.uPoseOffset.value = offset;
  }

  get posable(): boolean {
    return this.meta.attach === "skin" || this.poser.uniforms.uPose.value !== null;
  }

  private get rows(): number {
    return Math.ceil((this.used * this.meta.points) / POINTS_WIDTH);
  }

  pose(gl: WebGLRenderer) {
    fill(gl, this.poser, this.posed, this.rows);
    this.ready = this.used;
  }

  light(gl: WebGLRenderer) {
    fill(gl, this.lighter, this.lit, this.rows);
  }

  setLook(group: HairGroup, look: HairLook) {
    const { shape, material } = group;
    const u = this.mesh.material.uniforms;
    (u.uAbsorption.value as Vector3).fromArray(look.absorption);
    u.uGray.value = material.gray;
    u.uVariation.value = material.color_variation;
    u.uRootShade.value = material.root_shade;
    u.uTipFade.value = material.tip_fade;
    u.uRough.value = material.roughness;
    u.uAzimuth.value = material.azimuthal_roughness;
    u.uTilt.value = (material.cuticle_tilt * Math.PI) / 180;
    u.uWet.value = material.wetness;
    // Lone hairs have no hairs behind them that return light.
    u.uSparse.value = group.area === "brows" || group.area === "lashes" || group.area === "face" || group.area === "body" ? 1 : 0;
    u.uTaper.value = shape.taper;
    this.poser.uniforms.uCurlRadius.value = 0.5e-3 * shape.curl_diameter * shape.curl;
  }

  /**
   * Draw as many strands as can be told apart when a pixel at the head is
   * `pixel` meters wide, and widen them to keep the coverage. Sparse hairs
   * always can. `effort` draws only a share of those, a little less dense.
   * Returns whether more strands need a pose.
   */
  setDetail(pixel: number, most: number, shadows: number, effort: number): boolean {
    const { strands, points } = this.meta;
    const few = strands * points < FEW;
    const apart = few ? 1 : Math.max(0.08, Math.min(most, this.shade.length ? (1.2 * this.width) / pixel : 1));
    const share = few ? 1 : apart * effort;
    const cast = few ? 1 : Math.min(1, shadows * effort);
    const [drawn, casting] = [Math.ceil(strands * share), Math.ceil(strands * cast)];
    this.mesh.geometry.instanceCount = drawn;
    this.mesh.material.uniforms.uThicken.value = few ? 1 : 1 / (apart * effort ** 0.7);
    this.shadowGeometry.instanceCount = casting;
    this.layers.material.uniforms.uWeight.value = 1 / cast;
    this.used = Math.max(drawn, casting);
    return this.used > this.ready;
  }

  /** Light per strand point while the picture keeps changing. */
  setQuick(on: boolean) {
    this.mesh.material = on ? this.quick : this.full;
  }

  dispose() {
    for (const g of [this.mesh.geometry, this.shadowGeometry, this.guides.geometry]) g.dispose();
    for (const m of [this.full, this.quick, this.front.material, this.layers.material, this.guides.material, this.poser, this.lighter]) m.dispose();
    for (const t of [this.rest, this.around, this.strand, this.roots, this.guideRest, this.posed, this.lit]) t.dispose();
  }
}

/** One quad per segment; instances are strands. */
function ribbon(per: number, width: InstancedBufferAttribute, tint: InstancedBufferAttribute): InstancedBufferGeometry {
  const g = new InstancedBufferGeometry();
  const corners = new Float32Array(per * 6);
  const index: number[] = [];
  for (let i = 0; i < per; i++) {
    corners.set([i, -1, 0, i, 1, 0], i * 6);
    if (i + 1 < per) index.push(i * 2, i * 2 + 1, i * 2 + 2, i * 2 + 1, i * 2 + 3, i * 2 + 2);
  }
  g.setAttribute("position", new BufferAttribute(corners, 3));
  g.setIndex(index);
  g.setAttribute("aWidth", width);
  g.setAttribute("aTint", tint);
  return g;
}

function lines({ guides, guidePoints }: HairMeta): BufferGeometry {
  const at: number[] = [];
  for (let k = 0; k < guides; k++) {
    for (let i = 0; i + 1 < guidePoints; i++) for (const j of [i, i + 1]) at.push(k * guidePoints + j, 1 - j / (guidePoints - 1), 0);
  }
  return new BufferGeometry().setAttribute("position", new BufferAttribute(new Float32Array(at), 3));
}

export { data, floats };
