import { Hand, Palette, ScanFace, SlidersHorizontal, Smile, Waves } from "lucide-react";
import { useRef, type PointerEvent, type ReactNode } from "react";
import { CharacterPanel } from "../panels/CharacterPanel";
import { ExpressionPanel } from "../panels/ExpressionPanel";
import { HairPanel } from "../panels/hair/HairPanel";
import { SkinPanel } from "../panels/LookPanels";
import { ScenePanel } from "../panels/ScenePanel";
import { SculptPanel } from "../panels/SculptPanel";
import { ShapePanel } from "../panels/ShapePanel";
import { prefer, showPanel, useStore, type Panel } from "../state/store";

const PANELS: { id: Panel; label: string; icon: ReactNode; body: () => ReactNode }[] = [
  { id: "character", label: "Character", icon: <ScanFace size={18} />, body: CharacterPanel },
  { id: "shape", label: "Shape", icon: <SlidersHorizontal size={18} />, body: ShapePanel },
  { id: "sculpt", label: "Sculpt", icon: <Hand size={18} />, body: SculptPanel },
  { id: "expression", label: "Expression", icon: <Smile size={18} />, body: ExpressionPanel },
  { id: "skin", label: "Skin and eyes", icon: <Palette size={18} />, body: SkinPanel },
  { id: "hair", label: "Hair", icon: <Waves size={18} />, body: HairPanel },
];

const LIMITS = { leftWidth: [250, 480], rightWidth: [230, 420] } as const;

function Splitter({ side }: { side: keyof typeof LIMITS }) {
  const width = useStore((s) => s.preferences[side]);
  const from = useRef<{ x: number; width: number } | null>(null);
  const sign = side === "leftWidth" ? 1 : -1;
  const [min, max] = LIMITS[side];
  const resize = (value: number) => prefer({ [side]: Math.round(Math.min(max, Math.max(min, value))) });
  return (
    <div
      className="splitter"
      role="separator"
      aria-orientation="vertical"
      aria-label={side === "leftWidth" ? "Resize the left panel" : "Resize the right panel"}
      aria-valuemin={min}
      aria-valuemax={max}
      aria-valuenow={width}
      tabIndex={0}
      onPointerDown={(e: PointerEvent<HTMLDivElement>) => {
        e.currentTarget.setPointerCapture(e.pointerId);
        from.current = { x: e.clientX, width };
      }}
      onPointerMove={(e) => from.current && resize(from.current.width + sign * (e.clientX - from.current.x))}
      onPointerUp={() => (from.current = null)}
      onKeyDown={(e) => {
        const step = { ArrowLeft: -12, ArrowRight: 12 }[e.key];
        if (step) resize(width + sign * step);
      }}
    />
  );
}

export function LeftPanel() {
  const panel = useStore((s) => s.panel);
  const width = useStore((s) => s.preferences.leftWidth);
  const { label, body: Body } = PANELS.find((p) => p.id === panel)!;
  return (
    <>
      <nav className="rail" aria-label="Editing panels">
        {PANELS.map((p) => (
          <button key={p.id} type="button" className="icon-button" aria-pressed={p.id === panel} aria-label={p.label} title={p.label} onClick={() => showPanel(p.id)}>
            {p.icon}
          </button>
        ))}
      </nav>
      <aside className="panel" style={{ width }} aria-label={label}>
        <h2>{label}</h2>
        <div className="scroll" key={panel}>
          <Body />
        </div>
      </aside>
      <Splitter side="leftWidth" />
    </>
  );
}

export function RightPanel() {
  const { rightOpen, rightWidth } = useStore((s) => s.preferences);
  if (!rightOpen) return null;
  return (
    <>
      <Splitter side="rightWidth" />
      <aside className="panel" style={{ width: rightWidth }} aria-label="Scene">
        <h2>Scene</h2>
        <div className="scroll">
          <ScenePanel />
        </div>
      </aside>
    </>
  );
}
