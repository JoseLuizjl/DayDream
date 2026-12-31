import { useMemo } from "react";
import { live, run } from "../state/editor";
import { useStore } from "../state/store";
import { Choices, NumberRow, ResetButton, Section, SidedRow } from "../ui/controls";
import { GazePad } from "../ui/GazePad";
import { expressionRows, type ExpressionRow } from "../ui/names";

function Weight({ row }: { row: ExpressionRow }) {
  const weights = useStore((s) => s.snapshot!.document.expression.weights);
  const [left, right] = row.shapes.map((n) => weights[n] ?? 0);
  const shared = { min: 0, max: 1, onStart: () => void live.begin(row.label), onEnd: () => void live.end() };
  if (row.shapes.length === 1) {
    const put = (v: number) => void live.update({ type: "set_expression", weights: { [row.shapes[0]]: v } });
    return <NumberRow label={row.label} value={left} reset={0} onChange={put} {...shared} />;
  }
  const [l, r] = row.shapes;
  return <SidedRow label={row.label} values={[left, right]} onChange={([a, b]) => void live.update({ type: "set_expression", weights: { [l]: a, [r]: b } })} {...shared} />;
}

export function ExpressionPanel() {
  const catalog = useStore((s) => s.catalog)!;
  const expression = useStore((s) => s.snapshot!.document.expression);
  const rows = useMemo(() => expressionRows(catalog.expressions), [catalog]);
  const groups = [...new Set(rows.map((r) => r.group))];
  const posed = Object.keys(expression.weights).length > 0 || expression.gaze.some((g) => g !== 0);
  return (
    <>
      <Section title="Presets" action={<ResetButton label="Back to neutral" shown={posed} onClick={() => void run({ type: "reset_expression" })} />}>
        <Choices label="Expression presets" options={catalog.expressionPresets} onChange={(preset) => void run({ type: "apply_expression_preset", preset })} />
      </Section>
      <Section title="Gaze">
        <GazePad
          yaw={expression.gaze[0]}
          pitch={expression.gaze[1]}
          limits={catalog.gazeLimits}
          onStart={() => void live.begin("Gaze")}
          onChange={(yaw, pitch) => void live.update({ type: "set_gaze", yaw, pitch })}
          onEnd={() => void live.end()}
        />
      </Section>
      {groups.map((group) => (
        <Section key={group} title={group} open={group !== "Tongue"}>
          {rows.filter((r) => r.group === group).map((r) => (
            <Weight key={r.shapes[0]} row={r} />
          ))}
        </Section>
      ))}
    </>
  );
}
