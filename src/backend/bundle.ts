type Kind = "u8" | "u16" | "f32";

const VIEWS = { u8: Uint8Array, u16: Uint16Array, f32: Float32Array } as const;

/** Reads the binary bundles written by `crates/daydream-core/src/scene.rs`. */
export class Bundle<Meta> {
  readonly meta: Meta;
  private readonly arrays: Record<string, [Kind, number, number]>;
  private readonly body: number;

  constructor(private readonly buffer: ArrayBuffer) {
    const [head, body] = readJson<{ meta: Meta; arrays: Record<string, [Kind, number, number]> }>(buffer);
    this.meta = head.meta;
    this.arrays = head.arrays;
    this.body = body;
  }

  u8(name: string): Uint8Array<ArrayBuffer> {
    return this.view(name, "u8") as Uint8Array<ArrayBuffer>;
  }

  u16(name: string): Uint16Array<ArrayBuffer> {
    return this.view(name, "u16") as Uint16Array<ArrayBuffer>;
  }

  f32(name: string): Float32Array<ArrayBuffer> {
    return this.view(name, "f32") as Float32Array<ArrayBuffer>;
  }

  private view(name: string, kind: Kind) {
    const entry = this.arrays[name];
    if (!entry || entry[0] !== kind) throw new Error(`bundle has no ${kind} array "${name}"`);
    return new VIEWS[kind](this.buffer, this.body + entry[1], entry[2]);
  }
}

/** Leading `[length u32][json]`; returns the value and where it ends. */
export function readJson<T>(buffer: ArrayBuffer): [T, number] {
  const length = new DataView(buffer).getUint32(0, true);
  const text = new TextDecoder().decode(new Uint8Array(buffer, 4, length));
  return [JSON.parse(text) as T, 4 + length];
}

export interface GeometryPacket {
  revision: number;
  /** Vertex ids for a partial update, or null when every vertex is included. */
  index: Uint32Array | null;
  /** Two eyes as x, y, z, radius. */
  eyes: Float32Array;
  positions: Float32Array;
  normals: Float32Array;
}

export function readGeometry(buffer: ArrayBuffer, offset: number): GeometryPacket {
  const [revision, sparse, count] = new Uint32Array(buffer, offset, 4);
  let at = offset + 16;
  const eyes = new Float32Array(buffer, at, 8);
  at += 32;
  let index: Uint32Array | null = null;
  if (sparse) {
    index = new Uint32Array(buffer, at, count);
    at += count * 4;
  }
  const positions = new Float32Array(buffer, at, count * 3);
  const normals = new Float32Array(buffer, at + count * 12, count * 3);
  return { revision, index, eyes, positions, normals };
}
