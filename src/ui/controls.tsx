import { ChevronRight, Link2, RotateCcw, Unlink2 } from "lucide-react";
import { useState, type ReactNode } from "react";
import { Scrub, type ScrubProps } from "./Scrub";

export function IconButton({ label, active, onClick, disabled, children }: { label: string; active?: boolean; onClick: () => void; disabled?: boolean; children: ReactNode }) {
  return (
    <button type="button" className="icon-button" title={label} aria-label={label} aria-pressed={active} disabled={disabled} onClick={onClick}>
      {children}
    </button>
  );
}

export function Section({ title, open: initial = true, action, children }: { title: string; open?: boolean; action?: ReactNode; children: ReactNode }) {
  const [open, setOpen] = useState(initial);
  return (
    <section className="section">
      <header>
        <button type="button" className="section-title" aria-expanded={open} onClick={() => setOpen(!open)}>
          <ChevronRight size={12} className={open ? "turned" : ""} />
          {title}
        </button>
        {action}
      </header>
      {open && <div className="section-body">{children}</div>}
    </section>
  );
}

export function ResetButton({ label, shown, onClick }: { label: string; shown: boolean; onClick: () => void }) {
  return (
    <button type="button" className="reset" title={label} aria-label={label} disabled={!shown} onClick={onClick}>
      <RotateCcw size={11} />
    </button>
  );
}

type RowProps = Omit<ScrubProps, "label"> & { label: string; reset?: number };

export function NumberRow({ label, reset, ...scrub }: RowProps) {
  const put = () => {
    scrub.onStart();
    scrub.onChange(reset!);
    scrub.onEnd();
  };
  return (
    <div className="row">
      <span className="row-label" title={label}>{label}</span>
      <Scrub label={label} {...scrub} />
      {reset !== undefined && <ResetButton label={`Reset ${label.toLowerCase()}`} shown={Math.abs(scrub.value - reset) > 1e-6} onClick={put} />}
    </div>
  );
}

interface SidedRowProps {
  label: string;
  values: [number, number];
  min: number;
  max: number;
  onStart: () => void;
  onChange: (values: [number, number]) => void;
  onEnd: () => void;
}

/** A pair of values that move together until they are unlinked. */
export function SidedRow({ label, values, min, max, onStart, onChange, onEnd }: SidedRowProps) {
  const uneven = Math.abs(values[0] - values[1]) > 1e-4;
  const [split, setSplit] = useState(false);
  const apart = split || uneven;
  const common = { min, max, onStart, onEnd };
  const even = (v: number) => {
    onStart();
    onChange([v, v]);
    onEnd();
  };
  const toggle = () => {
    if (apart && uneven) even((values[0] + values[1]) / 2);
    setSplit(!apart);
  };
  return (
    <div className="row">
      <span className="row-label" title={label}>{label}</span>
      {apart ? (
        <div className="pair">
          <Scrub label={`${label}, right`} value={values[1]} onChange={(v) => onChange([values[0], v])} {...common} />
          <Scrub label={`${label}, left`} value={values[0]} onChange={(v) => onChange([v, values[1]])} {...common} />
        </div>
      ) : (
        <Scrub label={label} value={values[0]} onChange={(v) => onChange([v, v])} {...common} />
      )}
      <button type="button" className="reset link" aria-pressed={!apart} title={apart ? "Link both sides" : "Edit each side"} aria-label={apart ? `Link both sides of ${label}` : `Edit each side of ${label}`} onClick={toggle}>
        {apart ? <Unlink2 size={11} /> : <Link2 size={11} />}
      </button>
      <ResetButton label={`Reset ${label.toLowerCase()}`} shown={values[0] !== 0 || values[1] !== 0} onClick={() => even(0)} />
    </div>
  );
}

export function Segmented<T extends string>({ label, value, options, onChange }: { label: string; value: T; options: { id: T; label: string; icon?: ReactNode }[]; onChange: (v: T) => void }) {
  return (
    <div className="segmented" role="radiogroup" aria-label={label}>
      {options.map((o) => (
        <button key={o.id} type="button" role="radio" aria-checked={o.id === value} title={o.label} aria-label={o.label} onClick={() => onChange(o.id)}>
          {o.icon ?? o.label}
        </button>
      ))}
    </div>
  );
}

export function Choices({ label, value, options, onChange }: { label: string; value?: string; options: { id: string; label: string }[]; onChange: (id: string) => void }) {
  return (
    <div className="choices" role="group" aria-label={label}>
      {options.map((o) => (
        <button key={o.id} type="button" aria-pressed={value === undefined ? undefined : o.id === value} onClick={() => onChange(o.id)}>
          {o.label}
        </button>
      ))}
    </div>
  );
}

export function Toggle({ label, checked, onChange, disabled }: { label: string; checked: boolean; onChange: (v: boolean) => void; disabled?: boolean }) {
  return (
    <label className="toggle">
      <input type="checkbox" checked={checked} disabled={disabled} onChange={(e) => onChange(e.target.checked)} />
      <span>{label}</span>
    </label>
  );
}
