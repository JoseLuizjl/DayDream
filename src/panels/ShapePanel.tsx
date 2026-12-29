import { Search } from "lucide-react";
import { useMemo, useState } from "react";
import type { ParameterInfo } from "../backend/types";
import { live, run } from "../state/editor";
import { useStore } from "../state/store";
import { NumberRow, ResetButton, Section, SidedRow } from "../ui/controls";
import { shortLabel, title } from "../ui/names";

function Parameter({ info, short }: { info: ParameterInfo; short: boolean }) {
  const values = useStore((s) => s.snapshot!.document.identity.parameters[info.id]) ?? [0, 0];
  const label = short ? shortLabel(info) : info.label;
  const shared = { min: -1, max: 1, onStart: () => void live.begin(info.label), onEnd: () => void live.end() };
  if (!info.sided) {
    const put = (v: number) => void live.update({ type: "set_parameters", values: { [info.id]: v } });
    return <NumberRow label={label} value={values[0]} reset={0} onChange={put} {...shared} />;
  }
  const put = ([left, right]: [number, number]) => void live.update({ type: "set_parameters", values: { [info.id]: { left, right } } });
  return <SidedRow label={label} values={values} onChange={put} {...shared} />;
}

export function ShapePanel() {
  const parameters = useStore((s) => s.catalog!.parameters);
  const handleInfo = useStore((s) => s.catalog!.handles);
  const identity = useStore((s) => s.snapshot!.document.identity);
  const [filter, setFilter] = useState("");
  const groups = useMemo(() => {
    const words = filter.toLowerCase().split(/\s+/).filter(Boolean);
    const shown = parameters.filter((p) => words.every((w) => `${p.group} ${p.label}`.toLowerCase().includes(w)));
    return [...new Set(shown.map((p) => p.group))].map((group) => ({ group, items: shown.filter((p) => p.group === group) }));
  }, [parameters, filter]);
  const changed = (group: string) =>
    parameters.some((p) => p.group === group && identity.parameters[p.id]) || handleInfo.some((h) => h.group === group && identity.handles[h.id]);

  return (
    <>
      <div className="filter">
        <Search size={12} />
        <input type="search" placeholder="Filter parameters" aria-label="Filter parameters" value={filter} onChange={(e) => setFilter(e.target.value)} />
      </div>
      {groups.map(({ group, items }) => (
        <Section
          key={`${group}${filter ? "*" : ""}`}
          title={title(group)}
          open={filter !== "" || !["neck", "ears"].includes(group)}
          action={<ResetButton label={`Reset ${group}, including rig handles`} shown={changed(group)} onClick={() => void run({ type: "reset_shape", group })} />}
        >
          {items.map((p) => (
            <Parameter key={p.id} info={p} short={filter === ""} />
          ))}
        </Section>
      ))}
      {groups.length === 0 && <p className="hint padded">No parameter matches “{filter}”.</p>}
    </>
  );
}
