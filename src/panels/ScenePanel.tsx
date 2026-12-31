import { Bot, Copy, RefreshCw, User } from "lucide-react";
import { useState } from "react";
import { api } from "../backend/api";
import type { CameraPreset, Focus, Lighting, LightingPreset } from "../backend/types";
import { changeView, currentViewport, measure, setQuality, undo } from "../state/editor";
import { notify, set, useStore } from "../state/store";
import { Choices, NumberRow, Section, Segmented, Toggle } from "../ui/controls";
import { title } from "../ui/names";

const VIEWS: { id: CameraPreset; label: string }[] = [
  { id: "right_profile", label: "Right" },
  { id: "three_quarter_right", label: "¾ right" },
  { id: "front", label: "Front" },
  { id: "three_quarter_left", label: "¾ left" },
  { id: "left_profile", label: "Left" },
  { id: "back", label: "Back" },
];
const FOCUS: Focus[] = ["all", "face", "eyes", "nose", "mouth", "jaw", "left_ear", "right_ear"];
const LIGHTS: LightingPreset[] = ["studio", "portrait", "butterfly", "rim", "overcast", "neutral"];

/** View settings update live but stay out of the undo history. */
function ViewNumber({ label, field, value, ...range }: { label: string; field: "light_intensity" | "light_rotation" | "exposure" | "fov"; value: number; min: number; max: number; reset: number; origin?: number; digits?: number; unit?: string }) {
  return <NumberRow label={label} value={value} {...range} onStart={() => {}} onChange={(v) => void changeView({ [field]: v })} onEnd={() => {}} />;
}

function Light({ light }: { light: Lighting }) {
  return (
    <Section title="Light">
      <Choices label="Lighting preset" value={light.preset} options={LIGHTS.map((id) => ({ id, label: title(id) }))} onChange={(id) => void changeView({ lighting: id as LightingPreset })} />
      <ViewNumber label="Intensity" field="light_intensity" value={light.intensity} min={0} max={3} reset={1} />
      <ViewNumber label="Rotation" field="light_rotation" value={light.rotation} min={-180} max={180} reset={0} digits={0} unit="°" />
      <ViewNumber label="Exposure" field="exposure" value={light.exposure} min={-3} max={3} reset={0} />
    </Section>
  );
}

function Performance() {
  const { preferences, measured, adapter } = useStore();
  const [busy, setBusy] = useState(false);
  return (
    <Section title="Performance" open={false}>
      <Segmented
        label="Rendering quality"
        value={preferences.quality}
        options={[{ id: "high", label: "Full quality" }, { id: "low", label: "Reduced" }]}
        onChange={setQuality}
      />
      <button type="button" className="wide" disabled={busy} onClick={() => { setBusy(true); void measure().finally(() => setBusy(false)); }}>
        {busy ? "Measuring…" : "Measure frame rate"}
      </button>
      {measured && (
        <p className="hint">
          {measured.fps.toFixed(0)} frames per second at {measured.width} × {measured.height}; median {measured.median.toFixed(1)} ms, 95th percentile {measured.p95.toFixed(1)} ms.
          {measured.effort < 0.99 && ` ${(measured.effort * 100).toFixed(0)}% of the hair is drawn while moving.`}
        </p>
      )}
      <p className="hint">{adapter}</p>
    </Section>
  );
}

function Agent() {
  const agent = useStore((s) => s.agent);
  const [port, setPort] = useState<string | null>(null);
  if (!agent) return null;
  const apply = async (enabled: boolean, value = agent.port) => {
    try {
      const next = await api.configureAgent(enabled, value);
      set({ agent: next });
      if (next.error) notify(next.error, "error");
    } catch (e) {
      notify(String(e), "error");
    }
  };
  const copy = (text: string, what: string) => void navigator.clipboard.writeText(text).then(() => notify(`${what} copied`));
  const command = `claude mcp add --transport http daydream ${agent.url} --header "Authorization: Bearer ${agent.token}"`;
  return (
    <Section title="Agent access (MCP)">
      <Toggle label="Let local agents edit this character" checked={agent.enabled} onChange={(v) => void apply(v)} />
      <div className="row">
        <span className="row-label">Port</span>
        <input
          className="field"
          inputMode="numeric"
          aria-label="Port"
          value={port ?? agent.port}
          onChange={(e) => setPort(e.target.value)}
          onBlur={() => {
            const value = Number(port);
            if (port !== null && Number.isInteger(value) && value !== agent.port) void apply(agent.enabled, value);
            setPort(null);
          }}
        />
      </div>
      {agent.running ? (
        <>
          <p className="hint">Listening on {agent.url}, this computer only. Clients need the access token.</p>
          <div className="blend">
            <button type="button" onClick={() => copy(command, "Command for Claude Code")}><Copy size={12} /> Claude Code</button>
            <button type="button" onClick={() => copy(agent.token, "Access token")}><Copy size={12} /> Token</button>
            <button type="button" title="Create a new token and cut off current clients" onClick={() => void api.renewAgentToken().then((next) => set({ agent: next }))}><RefreshCw size={12} /> New</button>
          </div>
        </>
      ) : (
        <p className="hint">{agent.error ?? "Off. Nothing listens on the network."}</p>
      )}
    </Section>
  );
}

export function ScenePanel() {
  const { view, history } = useStore((s) => s.snapshot!);
  return (
    <>
      <Section title="Camera">
        <Choices label="Camera" options={VIEWS} onChange={(id) => void changeView({ preset: id as CameraPreset })} />
        <Choices label="Focus" options={FOCUS.map((id) => ({ id, label: title(id) }))} onChange={(id) => void changeView({ focus: id as Focus })} />
        <NumberRow
          label="Lens"
          value={view.camera.fov}
          min={8}
          max={60}
          origin={8}
          reset={26}
          digits={0}
          unit="°"
          onStart={() => {}}
          onChange={(fov) => {
            // Keep the framing while the perspective changes.
            const c = currentViewport()?.camera.state ?? view.camera;
            const half = (d: number) => Math.tan((d * Math.PI) / 360);
            void changeView({ fov, distance: Math.min(5, Math.max(0.08, (c.distance * half(c.fov)) / half(fov))) });
          }}
          onEnd={() => {}}
        />
      </Section>
      <Light light={view.lighting} />
      <Section title="History">
        {history.length === 0 ? (
          <p className="hint">No edits yet.</p>
        ) : (
          <ol className="history">
            {history.slice(0, 30).map((h, i) => (
              <li key={history.length - i}>
                {h.origin === "agent" ? <Bot size={12} aria-label="Agent" /> : <User size={12} aria-label="You" />}
                <span>{title(h.label)}</span>
                {i === 0 && <button type="button" onClick={() => void undo()}>Undo</button>}
              </li>
            ))}
          </ol>
        )}
      </Section>
      <Agent />
      <Performance />
    </>
  );
}
