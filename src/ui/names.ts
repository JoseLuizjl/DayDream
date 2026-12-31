import type { ParameterInfo } from "../backend/types";

export const title = (id: string) => {
  const text = id.replaceAll("_", " ");
  return text.charAt(0).toUpperCase() + text.slice(1);
};

/** Drop the group from labels shown under its heading: "Nose width" → "Width". */
export function shortLabel(p: ParameterInfo): string {
  const word = p.group.replace(/s$/, "");
  const cut = p.label.replace(new RegExp(`^${word}s?\\s+`, "i"), "");
  return cut.charAt(0).toUpperCase() + cut.slice(1);
}

export interface ExpressionRow {
  label: string;
  group: string;
  /** One shape, or the left and right shapes. */
  shapes: [string] | [string, string];
}

const GROUPS: [string, RegExp][] = [
  ["Brows", /brow/],
  ["Eyes", /^(eyes|lid|upper_lid)/],
  ["Cheeks and nose", /^(cheek|nose|dimpler)/],
  ["Jaw and chin", /^(jaw|chin)/],
  ["Tongue", /^tongue/],
  ["Mouth", /./],
];

const LABELS: Record<string, string> = {
  chin_raiser_b: "Chin raiser, lower",
  chin_raiser_t: "Chin raiser, upper",
  jaw_drop: "Jaw open",
  lip_corner_puller: "Smile",
  lip_corner_depressor: "Frown",
  brow_lowerer: "Lower brows",
  inner_brow_raiser: "Raise inner brows",
  outer_brow_raiser: "Raise outer brows",
  eyes_closed: "Close eyes",
  lid_tightener: "Squint",
  upper_lid_raiser: "Widen eyes",
  cheek_puff: "Inflate cheeks",
};

/** Turn blendshape names into rows, pairing the two sides of the face. */
export function expressionRows(names: string[]): ExpressionRow[] {
  const known = new Set(names);
  const rows: ExpressionRow[] = [];
  for (const name of names) {
    const side = /^(.*)_(l|r)(t|b)?$/.exec(name);
    const twin = side && `${side[1]}_${side[2] === "l" ? "r" : "l"}${side[3] ?? ""}`;
    const paired = twin !== null && known.has(twin);
    if (paired && side![2] === "r") continue;
    const base = paired ? side![1] : name;
    const part = side?.[3] && paired ? `, ${side[3] === "t" ? "upper" : "lower"}` : "";
    rows.push({
      label: (LABELS[base] ?? title(base)) + part,
      group: GROUPS.find(([, pattern]) => pattern.test(name))![0],
      shapes: paired ? [name, twin!] : [name],
    });
  }
  const order = GROUPS.map(([g]) => g);
  const rank = (g: string) => (g === "Mouth" ? 2.5 : order.indexOf(g));
  return rows.sort((a, b) => rank(a.group) - rank(b.group));
}
