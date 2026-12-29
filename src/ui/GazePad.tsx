import { useRef, type KeyboardEvent, type PointerEvent } from "react";

interface Props {
  yaw: number;
  pitch: number;
  limits: { yaw: number; pitch: number };
  onStart: () => void;
  onChange: (yaw: number, pitch: number) => void;
  onEnd: () => void;
}

/** Drag where the character looks, as seen from the front. */
export function GazePad({ yaw, pitch, limits, onStart, onChange, onEnd }: Props) {
  const active = useRef(false);
  const bound = (v: number, max: number) => Math.min(max, Math.max(-max, v));
  const point = (e: PointerEvent<HTMLDivElement>) => {
    const box = e.currentTarget.getBoundingClientRect();
    const x = ((e.clientX - box.left) / box.width) * 2 - 1;
    const y = 1 - ((e.clientY - box.top) / box.height) * 2;
    onChange(Number((bound(x, 1) * limits.yaw).toFixed(1)), Number((bound(y, 1) * limits.pitch).toFixed(1)));
  };
  const key = (e: KeyboardEvent) => {
    const step = { ArrowLeft: [-1, 0], ArrowRight: [1, 0], ArrowUp: [0, 1], ArrowDown: [0, -1] }[e.key];
    if (!step) return;
    e.preventDefault();
    e.stopPropagation();
    onStart();
    onChange(bound(yaw + step[0], limits.yaw), bound(pitch + step[1], limits.pitch));
    onEnd();
  };
  return (
    <div
      className="gaze"
      role="application"
      tabIndex={0}
      aria-label={`Gaze: ${yaw.toFixed(0)} degrees sideways, ${pitch.toFixed(0)} degrees up`}
      onPointerDown={(e) => {
        e.currentTarget.setPointerCapture(e.pointerId);
        active.current = true;
        onStart();
        point(e);
      }}
      onPointerMove={(e) => active.current && point(e)}
      onPointerUp={() => {
        active.current = false;
        onEnd();
      }}
      onDoubleClick={() => {
        onStart();
        onChange(0, 0);
        onEnd();
      }}
      onKeyDown={key}
    >
      <span className="gaze-dot" style={{ left: `${(yaw / limits.yaw + 1) * 50}%`, top: `${(1 - pitch / limits.pitch) * 50}%` }} />
    </div>
  );
}
