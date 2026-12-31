import { Dices } from "lucide-react";
import { useState } from "react";
import { NumberRow, Section } from "../ui/controls";
import { live, run } from "../state/editor";
import { useStore } from "../state/store";

export function CharacterPanel() {
  const catalog = useStore((s) => s.catalog)!;
  const doc = useStore((s) => s.snapshot!.document);
  const [mix, setMix] = useState({ a: catalog.presets[0].id, b: catalog.presets[1].id, share: 0.5 });
  const [amount, setAmount] = useState(0.4);

  const blend = (next: typeof mix) => ({
    type: "blend_presets" as const,
    weights: next.a === next.b ? { [next.a]: 1 } : { [next.a]: Number((1 - next.share).toFixed(3)), [next.b]: next.share },
  });
  const choose = (side: "a" | "b") => (id: string) => {
    const next = { ...mix, [side]: id };
    setMix(next);
    void run(blend(next));
  };
  const select = (label: string, side: "a" | "b") => (
    <select aria-label={label} value={mix[side]} onChange={(e) => choose(side)(e.target.value)}>
      {catalog.presets.map((p) => (
        <option key={p.id} value={p.id}>{p.label}</option>
      ))}
    </select>
  );

  return (
    <>
      <Section title="Starting face">
        <div className="faces">
          {catalog.presets.map((p) => (
            <button key={p.id} type="button" aria-pressed={doc.identity.preset === p.id} onClick={() => void run({ type: "new_character", preset: p.id })}>
              <img src={`/faces/${p.id}.jpg`} alt="" width={76} height={76} draggable={false} />
              <span>{p.label}</span>
            </button>
          ))}
        </div>
        <p className="hint">Replaces the character. Undo brings the previous one back.</p>
      </Section>
      <Section title="Blend">
        <div className="blend">
          {select("First face", "a")}
          {select("Second face", "b")}
        </div>
        <NumberRow
          label="Mix"
          value={mix.share}
          min={0}
          max={1}
          onStart={() => void live.begin("Blend faces")}
          onChange={(share) => {
            const next = { ...mix, share };
            setMix(next);
            void live.update(blend(next));
          }}
          onEnd={() => void live.end()}
        />
        <p className="hint">Changes the base face and keeps parameters, sculpt and expression.</p>
      </Section>
      <Section title="Variation">
        <NumberRow label="Amount" value={amount} min={0.05} max={1} onStart={() => {}} onChange={setAmount} onEnd={() => {}} />
        <button type="button" className="wide" onClick={() => void run({ type: "randomize", seed: Math.floor(Math.random() * 1e9), amount })}>
          <Dices size={14} /> Vary the face
        </button>
      </Section>
    </>
  );
}
