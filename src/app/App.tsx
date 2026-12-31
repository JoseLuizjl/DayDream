import { useEffect } from "react";
import { setTitle, titleFor } from "../state/editor";
import { useStore } from "../state/store";
import { DialogHost } from "./DialogHost";
import { Notices } from "./Notices";
import { LeftPanel, RightPanel } from "./SidePanels";
import { StatusBar } from "./StatusBar";
import { TopBar } from "./TopBar";
import { useShortcuts } from "./shortcuts";
import { ViewportPane } from "./ViewportPane";

export function App() {
  const phase = useStore((s) => s.phase);
  const failure = useStore((s) => s.failure);
  const title = useStore((s) => titleFor(s.snapshot, s.files.name));
  useEffect(() => setTitle(title), [title]);
  useShortcuts();
  const ready = phase === "ready";
  return (
    <div className="app">
      {ready ? <TopBar /> : <div className="topbar" />}
      <div className="workspace">
        {ready && <LeftPanel />}
        <ViewportPane />
        {ready && <RightPanel />}
        {phase === "loading" && <p className="cover" role="status">Loading the head model…</p>}
        {phase === "failed" && <p className="cover" role="alert">DayDream could not start. {failure}</p>}
      </div>
      {ready ? <StatusBar /> : <div className="statusbar" />}
      <Notices />
      <DialogHost />
    </div>
  );
}
