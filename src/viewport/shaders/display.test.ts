import { expect, test } from "vitest";
import { displayed, undisplayed } from "./display";

test("the backdrop survives the display curve", () => {
  for (const value of [0.02, 0.094, 0.235, 0.5, 0.9]) expect(displayed(undisplayed(value))).toBeCloseTo(value, 6);
});

test("the display curve never reverses", () => {
  const values = Array.from({ length: 200 }, (_, i) => displayed(i / 200));
  expect(values.every((v, i) => i === 0 || v >= values[i - 1])).toBe(true);
});
