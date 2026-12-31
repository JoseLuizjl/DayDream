import { run, live } from "../state/editor";
import { set, useStore } from "../state/store";
import { Choices, NumberRow, Section, Toggle } from "../ui/controls";
import { title } from "../ui/names";
import { BRUSH_TOOLS } from "./tools";

export function SculptPanel() {
  const { tool, radius, strength, hardness, symmetric, inverted, catalog, snapshot } = useStore();
  const layer = snapshot!.document.sculpt;
  const { min, max } = catalog!.brushRadius;
  const nothing = () => {};
  const signed = tool === "pinch" || tool === "inflate";
  return (
    <>
      <Section title="Brush">
        <Choices label="Brush" value={tool} options={BRUSH_TOOLS} onChange={(id) => set({ tool: id as typeof tool })} />
        <p className="hint">{BRUSH_TOOLS.find((t) => t.id === tool)?.hint ?? "Choose a brush, then drag on the face."}</p>
        <NumberRow label="Radius" value={radius} min={min} max={max} origin={min} digits={1} unit=" mm" onStart={nothing} onChange={(v) => set({ radius: v })} onEnd={nothing} />
        <NumberRow label="Strength" value={strength} min={0} max={1} onStart={nothing} onChange={(v) => set({ strength: v })} onEnd={nothing} />
        <NumberRow label="Falloff" value={hardness} min={0} max={1} onStart={nothing} onChange={(v) => set({ hardness: v })} onEnd={nothing} />
        <Toggle label="Mirror across the face" checked={symmetric} onChange={(v) => set({ symmetric: v })} />
        <Toggle label={tool === "inflate" ? "Deflate" : "Spread instead of pinch"} checked={signed && inverted} disabled={!signed} onChange={(v) => set({ inverted: v })} />
      </Section>
      <Section title="Sculpt layer">
        <Toggle label="Show sculpting" checked={layer.enabled} onChange={(enabled) => void run({ type: "set_sculpt_layer", enabled })} />
        <NumberRow
          label="Blend"
          value={layer.strength}
          min={0}
          max={1}
          reset={1}
          onStart={() => void live.begin("Sculpt blend")}
          onChange={(v) => void live.update({ type: "set_sculpt_layer", strength: v })}
          onEnd={() => void live.end()}
        />
        <div className="blend">
          <select aria-label="Clear a region" value="" onChange={(e) => void run({ type: "clear_sculpt", region: e.target.value })}>
            <option value="" disabled>Clear a region…</option>
            {catalog!.regions.map((r) => (
              <option key={r} value={r}>{title(r)}</option>
            ))}
          </select>
          <button type="button" onClick={() => void run({ type: "clear_sculpt" })}>Clear all</button>
        </div>
      </Section>
    </>
  );
}
