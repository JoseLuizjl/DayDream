import { describe, expect, it } from "vitest";
import { Bundle, readGeometry } from "./bundle";

function packet(sparse: boolean): ArrayBuffer {
  const count = 2;
  const words = 4 + 8 + (sparse ? count : 0) + count * 6;
  const buffer = new ArrayBuffer(4 + words * 4);
  new Uint32Array(buffer, 4, 3).set([9, sparse ? 1 : 0, count]);
  const floats = new Float32Array(buffer, 4 + 16);
  floats.set([1, 2, 3, 0.5, 4, 5, 6, 0.25]);
  let at = 8;
  if (sparse) {
    new Uint32Array(buffer, 4 + 48, count).set([7, 11]);
    at += count;
  }
  floats.set([10, 11, 12, 13, 14, 15, 0, 0, 1, 0, 1, 0], at);
  return buffer;
}

describe("readGeometry", () => {
  it("reads full packets", () => {
    const g = readGeometry(packet(false), 4);
    expect(g.revision).toBe(9);
    expect(g.index).toBeNull();
    expect([...g.eyes]).toEqual([1, 2, 3, 0.5, 4, 5, 6, 0.25]);
    expect([...g.positions]).toEqual([10, 11, 12, 13, 14, 15]);
    expect([...g.normals]).toEqual([0, 0, 1, 0, 1, 0]);
  });

  it("reads partial packets", () => {
    const g = readGeometry(packet(true), 4);
    expect([...g.index!]).toEqual([7, 11]);
    expect([...g.positions]).toEqual([10, 11, 12, 13, 14, 15]);
  });
});

describe("Bundle", () => {
  it("creates views and refuses the wrong type", () => {
    const head = new TextEncoder().encode(JSON.stringify({ meta: { id: "x" }, arrays: { a: ["f32", 0, 2] } }).padEnd(64));
    const buffer = new ArrayBuffer(4 + head.length + 8);
    new Uint32Array(buffer, 0, 1)[0] = head.length;
    new Uint8Array(buffer, 4).set(head);
    new Float32Array(buffer, 4 + head.length).set([1.5, -2]);
    const b = new Bundle<{ id: string }>(buffer);
    expect(b.meta.id).toBe("x");
    expect([...b.f32("a")]).toEqual([1.5, -2]);
    expect(() => b.u8("a")).toThrow();
    expect(() => b.f32("b")).toThrow();
  });
});
