import { useEffect, useRef } from "react";
import { BRUSH_TOOLS, TOOLS } from "../panels/tools";
import { currentViewport, start } from "../state/editor";
import { set, useStore } from "../state/store";
import { Segmented, Toggle } from "../ui/controls";
import { attachPointer, isBrush } from "../viewport/pointer";

/** Settings of the active tool, next to where they are used. */
function ToolOptions() {
  const { tool, rigTarget, symmetric, radius, strength } = useStore();
  if (tool === "orbit") return null;
  return (
    <div className="tool-options">
      {tool === "rig" && (
        <Segmented
          label="Handles change"
          value={rigTarget}
          options={[{ id: "shape", label: "Shape" }, { id: "expression", label: "Expression" }]}
          onChange={(v) => set({ rigTarget: v })}
        />
      )}
      {isBrush(tool) && (
        <span className="readout">
          {BRUSH_TOOLS.find((t) => t.id === tool)!.label} {radius.toFixed(1)} mm, {Math.round(strength * 100)}%
        </span>
      )}
      <Toggle label="Mirror" checked={symmetric} onChange={(v) => set({ symmetric: v })} />
    </div>
  );
}

export function ViewportPane() {
  const pane = useRef<HTMLDivElement>(null);
  const canvas = useRef<HTMLCanvasElement>(null);
  const overlay = useRef<HTMLCanvasElement>(null);
  const started = useRef(false);
  const { phase, tool } = useStore();

  useEffect(() => {
    // Strict mode mounts twice; the GPU context must be created once.
    if (!started.current) {
      started.current = true;
      void start(canvas.current!, overlay.current!);
    }
    const detach = attachPointer(overlay.current!);
    const watch = new ResizeObserver(([entry]) => currentViewport()?.resize(entry.contentRect.width, entry.contentRect.height));
    watch.observe(pane.current!);
    return () => {
      detach();
      watch.disconnect();
    };
  }, []);

  useEffect(() => {
    if (phase !== "ready") return;
    currentViewport()?.showRig(tool === "rig");
    if (!isBrush(tool)) currentViewport()?.setBrushCursor(null, 0, 0, false);
  }, [tool, phase]);

  return (
    <main className="viewport" ref={pane}>
      <canvas ref={canvas} />
      <canvas ref={overlay} className="overlay" aria-label="Character viewport" />
      {phase === "ready" && (
        <>
          <div className="toolbar" role="toolbar" aria-label="Tools" aria-orientation="vertical">
            {TOOLS.map((t) => (
              <button key={t.id} type="button" className="icon-button" aria-pressed={tool === t.id} aria-label={t.label} title={`${t.label} (${t.key})`} onClick={() => set({ tool: t.id })}>
                {t.icon}
              </button>
            ))}
          </div>
          <ToolOptions />
        </>
      )}
    </main>
  );
}
