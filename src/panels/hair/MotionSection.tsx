import type { ReactNode } from "react";
import { api } from "../../backend/api";
import type { HairGroup, Motion } from "../../backend/types";
import { changeView, run, send } from "../../state/editor";
import { useStore } from "../../state/store";
import { Choices, NumberRow, Section, Toggle } from "../../ui/controls";

const MOTIONS: { id: Motion; label: string }[] = [
  { id: "still", label: "Still" },
  { id: "turn", label: "Turn" },
  { id: "nod", label: "Nod" },
  { id: "tilt", label: "Tilt" },
  { id: "shake", label: "Shake" },
  { id: "walk", label: "Walk" },
];

/** Physics of one group, and a preview that leaves the groomed shape alone. */
export function MotionSection({ group, children }: { group: HairGroup; children: ReactNode }) {
  const preview = useStore((s) => s.snapshot!.view.hair);
  const maxWind = useStore((s) => s.catalog!.hair.maxWind);
  const nothing = () => {};
  if (group.attach === "skin") return null;
  return (
    <Section title="Motion">
      <Toggle label="Preview motion" checked={preview.simulate} onChange={(simulate_hair) => void changeView({ simulate_hair })} />
      {preview.simulate && (
        <>
          <Choices label="Head motion" value={preview.motion} options={MOTIONS} onChange={(id) => void changeView({ motion: id as Motion })} />
          <NumberRow label="Wind" value={preview.wind} min={0} max={maxWind} reset={0} digits={1} unit=" m/s" onStart={nothing} onChange={(wind) => void changeView({ wind })} onEnd={nothing} />
          <NumberRow label="Wind from" value={preview.wind_direction} min={-180} max={180} reset={0} digits={0} unit="°" onStart={nothing} onChange={(wind_direction) => void changeView({ wind_direction })} onEnd={nothing} />
          <button type="button" className="wide" title="Groom all moving hair into the shape it has now" onClick={() => void send(api.keepHair)}>Keep this shape</button>
        </>
      )}
      <button type="button" className="wide" title="Let this group hang and come to rest" onClick={() => void run({ type: "settle_hair", group: group.id })}>Settle under gravity</button>
      <Toggle label="Moves in the preview" checked={group.simulate} onChange={(simulate) => void run({ type: "set_hair", group: group.id, changes: { simulate } })} />
      {children}
    </Section>
  );
}
