import { useRef, useState, type KeyboardEvent, type PointerEvent } from "react";

export interface ScrubProps {
  label: string;
  value: number;
  min: number;
  max: number;
  /** Value the fill grows from. */
  origin?: number;
  digits?: number;
  unit?: string;
  disabled?: boolean;
  onStart: () => void;
  onChange: (value: number) => void;
  onEnd: () => void;
}

const clamp = (x: number, lo: number, hi: number) => Math.min(hi, Math.max(lo, x));

/**
 * Number field that doubles as a slider: drag to change, click to type,
 * arrows to step. Shift makes any of them ten times finer.
 */
export function Scrub({ label, value, min, max, origin = Math.max(min, 0), digits = 2, unit = "", disabled, onStart, onChange, onEnd }: ScrubProps) {
  const [draft, setDraft] = useState<string | null>(null);
  const drag = useRef<{ x: number; value: number; moved: boolean } | null>(null);
  const share = (v: number) => (clamp(v, min, max) - min) / (max - min);
  const [a, b] = [share(origin), share(value)].sort((x, y) => x - y);
  const round = (v: number) => Number(clamp(v, min, max).toFixed(digits));

  const once = (v: number) => {
    if (round(v) === value) return;
    onStart();
    onChange(round(v));
    onEnd();
  };

  const down = (e: PointerEvent<HTMLDivElement>) => {
    if (disabled || e.button !== 0) return;
    e.currentTarget.setPointerCapture(e.pointerId);
    drag.current = { x: e.clientX, value, moved: false };
  };

  const move = (e: PointerEvent<HTMLDivElement>) => {
    const d = drag.current;
    if (!d) return;
    if (!d.moved) {
      if (Math.abs(e.clientX - d.x) < 3) return;
      d.moved = true;
      d.x = e.clientX;
      onStart();
    }
    d.value += ((e.clientX - d.x) / e.currentTarget.clientWidth) * (max - min) * (e.shiftKey ? 0.1 : 1);
    d.x = e.clientX;
    onChange(round(d.value));
  };

  const up = () => {
    const d = drag.current;
    drag.current = null;
    if (!d) return;
    if (d.moved) onEnd();
    else setDraft(value.toFixed(digits));
  };

  const key = (e: KeyboardEvent) => {
    const step = ((max - min) / 100) * (e.shiftKey ? 0.1 : 1);
    if (e.key === "ArrowRight" || e.key === "ArrowUp") once(value + step);
    else if (e.key === "ArrowLeft" || e.key === "ArrowDown") once(value - step);
    else if (e.key === "Enter") setDraft(value.toFixed(digits));
    else return;
    e.preventDefault();
    e.stopPropagation();
  };

  if (draft !== null) {
    const close = (keep: boolean) => {
      const typed = Number(draft.replace(",", "."));
      setDraft(null);
      if (keep && draft.trim() !== "" && Number.isFinite(typed)) once(typed);
    };
    return (
      <input
        className="scrub-input"
        aria-label={label}
        autoFocus
        value={draft}
        onFocus={(e) => e.target.select()}
        onChange={(e) => setDraft(e.target.value)}
        onBlur={() => close(true)}
        onKeyDown={(e) => {
          e.stopPropagation();
          if (e.key === "Enter") close(true);
          if (e.key === "Escape") close(false);
        }}
      />
    );
  }
  return (
    <div
      className="scrub"
      role="slider"
      tabIndex={disabled ? -1 : 0}
      aria-label={label}
      aria-valuemin={min}
      aria-valuemax={max}
      aria-valuenow={value}
      aria-disabled={disabled}
      onPointerDown={down}
      onPointerMove={move}
      onPointerUp={up}
      onPointerCancel={up}
      onKeyDown={key}
    >
      <span className="scrub-fill" style={{ left: `${a * 100}%`, width: `${(b - a) * 100}%` }} />
      <span className="scrub-mark" style={{ left: `${share(value) * 100}%` }} />
      <span className="scrub-value">
        {value.toFixed(digits)}
        {unit}
      </span>
    </div>
  );
}
