import { describe, expect, it } from "vitest";
import { expressionRows, shortLabel } from "./names";

describe("expressionRows", () => {
  const rows = expressionRows(["brow_lowerer_l", "brow_lowerer_r", "lip_funneler_lb", "lip_funneler_lt", "lip_funneler_rb", "lip_funneler_rt", "jaw_drop", "jaw_sideways_left", "tongue_out"]);

  it("pairs the sides once", () => {
    expect(rows.find((r) => r.label === "Lower brows")?.shapes).toEqual(["brow_lowerer_l", "brow_lowerer_r"]);
    expect(rows.flatMap((r) => r.shapes)).toHaveLength(9);
  });

  it("keeps the upper and lower lip apart", () => {
    expect(rows.find((r) => r.label === "Lip funneler, upper")?.shapes).toEqual(["lip_funneler_lt", "lip_funneler_rt"]);
  });

  it("leaves central shapes single", () => {
    expect(rows.find((r) => r.label === "Jaw open")?.shapes).toEqual(["jaw_drop"]);
    expect(rows.find((r) => r.shapes[0] === "jaw_sideways_left")?.shapes).toHaveLength(1);
  });
});

describe("shortLabel", () => {
  it("drops the group name only when it leads", () => {
    expect(shortLabel({ id: "nose_width", label: "Nose width", group: "nose", sided: false })).toBe("Width");
    expect(shortLabel({ id: "eye_size", label: "Eye size", group: "eyes", sided: true })).toBe("Size");
    expect(shortLabel({ id: "nostril_flare", label: "Nostril flare", group: "nose", sided: true })).toBe("Nostril flare");
  });
});
