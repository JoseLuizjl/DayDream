import { Eye, EyeOff, RotateCcw, Trash2 } from "lucide-react";
import type { HairArea, HairGroup, HairPatch, Weave } from "../../backend/types";
import { changeView, live, run } from "../../state/editor";
import { set, useHairGroup, useStore } from "../../state/store";
import { Choices, NumberRow, Section, Segmented, Toggle } from "../../ui/controls";
import { groomTool } from "../../viewport/pointer";
import { MotionSection } from "./MotionSection";
import { AREAS, GROOM_TOOLS, HAIR_SECTIONS, PHYSICS_SETTINGS, type HairSetting } from "./settings";

const WEAVES: { id: Weave; label: string }[] = [
  { id: "none", label: "Loose" },
  { id: "twist", label: "Twist" },
  { id: "braid", label: "Braid" },
  { id: "loc", label: "Loc" },
];

const change = (group: string, changes: HairPatch) => void run({ type: "set_hair", group, changes });

export function HairSettingRow({ group, setting }: { group: HairGroup; setting: HairSetting }) {
  const { kind, id, label, unit, digits, when } = setting;
  const [min, max, reset] = useStore((s) => s.catalog!.hair[kind][id]);
  if (when && !when(group)) return null;
  return (
    <NumberRow
      label={label}
      value={group[kind][id]}
      min={min}
      max={max}
      reset={reset}
      unit={unit}
      digits={digits}
      onStart={() => void live.begin(label)}
      onChange={(v) => void live.update({ type: "set_hair", group: group.id, changes: { [kind]: { [id]: v } } })}
      onEnd={() => void live.end()}
    />
  );
}

function Groups({ selected }: { selected: HairGroup | undefined }) {
  const groups = useStore((s) => s.snapshot!.document.hair);
  const { styles, areas } = useStore((s) => s.catalog!.hair);
  const drawn = useStore((s) => s.snapshot!.view.shading === "realistic");
  return (
    <Section title="Groups">
      {!drawn && (
        <>
          <p className="hint">Hair is hidden in the clay and wireframe displays.</p>
          <button type="button" className="wide" onClick={() => void changeView({ shading: "realistic" })}>Show hair</button>
        </>
      )}
      <ul className="groups" aria-label="Hair groups">
        {groups.map((g) => (
          <li key={g.id} data-selected={g.id === selected?.id}>
            <button type="button" className="group-name" aria-pressed={g.id === selected?.id} onClick={() => set({ hairGroup: g.id })}>
              {g.name}
              <small>{AREAS[g.area]}</small>
            </button>
            <button
              type="button"
              className="icon-button"
              title={g.visible ? "Hide" : "Show"}
              aria-label={`${g.visible ? "Hide" : "Show"} ${g.name}`}
              onClick={() => change(g.id, { visible: !g.visible })}
            >
              {g.visible ? <Eye size={13} /> : <EyeOff size={13} />}
            </button>
            <button type="button" className="icon-button" title="Remove" aria-label={`Remove ${g.name}`} onClick={() => void run({ type: "remove_hair", group: g.id })}>
              <Trash2 size={13} />
            </button>
          </li>
        ))}
      </ul>
      {groups.length === 0 && <p className="hint">This character has no hair.</p>}
      <select aria-label="Add hair" value="" onChange={(e) => void run({ type: "add_hair", style: e.target.value })}>
        <option value="" disabled>Add hair…</option>
        {areas.map((area: HairArea) => (
          <optgroup key={area} label={AREAS[area]}>
            {styles.filter((s) => s.area === area).map((s) => (
              <option key={s.id} value={s.id}>{s.label}</option>
            ))}
          </optgroup>
        ))}
      </select>
    </Section>
  );
}

function Style({ group }: { group: HairGroup }) {
  const styles = useStore((s) => s.catalog!.hair.styles);
  return (
    <Section title="Style">
      <Choices label="Style" value={group.style} options={styles.filter((s) => s.area === group.area)} onChange={(style) => void run({ type: "set_hairstyle", style })} />
      {group.attach !== "skin" && <Segmented label="Weave" value={group.weave} options={WEAVES} onChange={(weave) => change(group.id, { weave })} />}
    </Section>
  );
}

function Groom({ group }: { group: HairGroup }) {
  const { tool, groomRadius, groomStrength, groomInverted, symmetric, showGuides } = useStore();
  const { min, max } = useStore((s) => s.catalog!.hair.brushRadius);
  const active = groomTool(tool);
  const info = GROOM_TOOLS.find((t) => t.id === active);
  const nothing = () => {};
  return (
    <Section
      title="Groom"
      action={
        <button type="button" className="reset" title="Undo all grooming of this group" aria-label={`Reset grooming of ${group.name}`} onClick={() => void run({ type: "reset_hair", group: group.id })}>
          <RotateCcw size={11} />
        </button>
      }
    >
      <Choices label="Groom brush" value={active ?? ""} options={GROOM_TOOLS} onChange={(id) => set({ tool: `hair:${id}` as typeof tool })} />
      <p className="hint">{info?.hint ?? `Choose a brush, then drag over ${group.name.toLowerCase()}.`}</p>
      <NumberRow label="Radius" value={groomRadius} min={min} max={max} origin={min} digits={1} unit=" mm" onStart={nothing} onChange={(v) => set({ groomRadius: v })} onEnd={nothing} />
      <NumberRow label="Strength" value={groomStrength} min={0} max={1} onStart={nothing} onChange={(v) => set({ groomStrength: v })} onEnd={nothing} />
      <Toggle label={info?.inverse ?? "Reverse the brush"} checked={groomInverted && info?.inverse !== undefined} disabled={!info?.inverse} onChange={(v) => set({ groomInverted: v })} />
      <Toggle label="Mirror across the face" checked={symmetric} onChange={(v) => set({ symmetric: v })} />
      <Toggle label="Show guides" checked={showGuides} onChange={(v) => set({ showGuides: v })} />
    </Section>
  );
}

export function HairPanel() {
  const group = useHairGroup();
  return (
    <>
      <Groups selected={group} />
      {group && (
        <>
          <Style group={group} />
          <Groom group={group} />
          {HAIR_SECTIONS.map((s) => (
            <Section key={s.title} title={s.title} open={s.open}>
              {s.settings.map((setting) => (
                <HairSettingRow key={setting.id} group={group} setting={setting} />
              ))}
            </Section>
          ))}
          <MotionSection group={group}>
            {PHYSICS_SETTINGS.map((setting) => (
              <HairSettingRow key={setting.id} group={group} setting={setting} />
            ))}
          </MotionSection>
        </>
      )}
    </>
  );
}
