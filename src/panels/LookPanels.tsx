import type { Appearance } from "../backend/types";
import { live, run } from "../state/editor";
import { useStore } from "../state/store";
import { Choices, NumberRow, Section } from "../ui/controls";
import { title } from "../ui/names";

type Numeric = { [K in keyof Appearance]: Appearance[K] extends number ? K : never }[keyof Appearance];

function Setting({ id, label }: { id: Numeric; label: string }) {
  const value = useStore((s) => s.snapshot!.document.appearance[id]);
  const [min, max] = useStore((s) => s.catalog!.appearance.ranges[id]);
  return (
    <NumberRow
      label={label}
      value={value}
      min={min}
      max={max}
      onStart={() => void live.begin(label)}
      onChange={(v) => void live.update({ type: "set_appearance", changes: { [id]: v } })}
      onEnd={() => void live.end()}
    />
  );
}

const named = (ids: string[]) => ids.map((id) => ({ id, label: title(id) }));
const change = (changes: Partial<Appearance>) => void run({ type: "set_appearance", changes });

export function SkinPanel() {
  const look = useStore((s) => s.snapshot!.document.appearance);
  const options = useStore((s) => s.catalog!.appearance);
  return (
    <>
      <Section title="Tone">
        <Setting id="skin_melanin" label="Melanin" />
        <Setting id="skin_blood" label="Blood" />
        <Setting id="skin_carotene" label="Warmth" />
        <Setting id="skin_variation" label="Variation" />
        <Setting id="freckles" label="Freckles" />
      </Section>
      <Section title="Surface">
        <Setting id="skin_detail" label="Pores and lines" />
        <Setting id="skin_gloss" label="Gloss" />
        <Setting id="lip_color" label="Lip color" />
      </Section>
      <Section title="Eyes">
        <Choices label="Iris color" value={look.eye_color} options={named(options.eyeColors)} onChange={(eye_color) => change({ eye_color })} />
        <Setting id="pupil_size" label="Pupil" />
        <Setting id="sclera_redness" label="Redness" />
      </Section>
    </>
  );
}

export function HairPanel() {
  const look = useStore((s) => s.snapshot!.document.appearance);
  const options = useStore((s) => s.catalog!.appearance);
  return (
    <>
      <Section title="Hairstyle">
        <Choices label="Hairstyle" value={look.hair_style} options={named(options.hairStyles)} onChange={(hair_style) => change({ hair_style })} />
      </Section>
      <Section title="Color">
        <Setting id="hair_melanin" label="Darkness" />
        <Setting id="hair_redness" label="Red" />
        <Setting id="hair_gray" label="Gray" />
      </Section>
      <Section title="Brows and lashes">
        <Choices label="Brows" value={look.brow_style} options={named(options.browStyles)} onChange={(brow_style) => change({ brow_style })} />
        <Setting id="brow_density" label="Brow density" />
        <Setting id="lash_length" label="Lash length" />
      </Section>
    </>
  );
}
