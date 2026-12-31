import { api } from "../backend/api";
import { send } from "../state/editor";
import { useStore, type Tool } from "../state/store";

const HELP: Partial<Record<Tool, string>> = {
  orbit: "Drag to orbit, middle-drag to pan, wheel to zoom",
  rig: "Drag a handle; right-drag to orbit",
  grab: "Drag on the face; Ctrl wheel changes the radius, right-drag orbits",
  pinch: "Hold and drag on the face; Ctrl wheel changes the radius, right-drag orbits",
  inflate: "Hold and drag on the face; Ctrl wheel changes the radius, right-drag orbits",
  smooth: "Hold and drag on the face; Ctrl wheel changes the radius, right-drag orbits",
  restore: "Hold and drag on the face; Ctrl wheel changes the radius, right-drag orbits",
};

export function StatusBar() {
  const tool = useStore((s) => s.tool);
  const editing = useStore(({ snapshot }) => (snapshot!.status.editor === "agent" ? snapshot!.status.editing : null));
  const agent = useStore((s) => s.agent);
  const frame = useStore((s) => s.frame);
  const low = useStore((s) => s.preferences.quality === "low");
  return (
    <footer className="statusbar">
      <span>{HELP[tool] ?? "Drag over the hair; Shift reverses the brush, Ctrl wheel changes the radius, right-drag orbits"}</span>
      <span className="spring" />
      {editing && (
        <span className="agent-editing" role="status">
          An agent is editing: {editing}
          <button type="button" onClick={() => void send(api.takeOver)}>Take over</button>
        </span>
      )}
      {agent?.running && <span title={agent.url}>MCP on, port {agent.port}</span>}
      {low && <span>Reduced quality</span>}
      {frame && <span className="mono" title="Time to submit the last frame. The Performance section measures the GPU too.">{frame.ms.toFixed(1)} ms</span>}
    </footer>
  );
}
