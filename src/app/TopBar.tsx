import { Box, Grid3x3, PanelRight, Redo2, Undo2, UserRound } from "lucide-react";
import { useState, type ReactNode } from "react";
import type { Configuration, Shading } from "../backend/types";
import { changeView, exportGlb, newProject, open, openRecent, redo, run, save, saveImage, undo } from "../state/editor";
import { prefer, useStore } from "../state/store";
import { IconButton, Segmented } from "../ui/controls";
import { Menu, type MenuItem } from "../ui/Menu";

const CONFIGURATIONS: { id: Configuration; label: string }[] = [
  { id: "head", label: "Head" },
  { id: "head_neck", label: "Neck" },
  { id: "head_shoulders", label: "Shoulders" },
];

const SHADINGS: { id: Shading; label: string; icon: ReactNode }[] = [
  { id: "realistic", label: "Realistic", icon: <UserRound size={15} /> },
  { id: "clay", label: "Clay", icon: <Box size={15} /> },
  { id: "wireframe", label: "Wireframe", icon: <Grid3x3 size={15} /> },
];

function Name() {
  const name = useStore((s) => s.snapshot!.document.name);
  const [draft, setDraft] = useState<string | null>(null);
  const finish = (keep: boolean) => {
    const next = draft?.trim();
    setDraft(null);
    if (keep && next && next !== name) void run({ type: "rename", name: next });
  };
  return (
    <input
      className="name"
      aria-label="Character name"
      maxLength={80}
      value={draft ?? name}
      onChange={(e) => setDraft(e.target.value)}
      onBlur={() => finish(true)}
      onKeyDown={(e) => {
        if (e.key === "Escape") finish(false);
        if (e.key === "Enter") e.currentTarget.blur();
      }}
    />
  );
}

export function TopBar() {
  const status = useStore((s) => s.snapshot!.status);
  const configuration = useStore((s) => s.snapshot!.document.configuration);
  const shading = useStore((s) => s.snapshot!.view.shading);
  const recent = useStore((s) => s.files.recent);
  const preset = useStore((s) => s.catalog!.presets[0].id);
  const rightOpen = useStore((s) => s.preferences.rightOpen);

  const file: MenuItem[] = [
    { label: "New", keys: "Ctrl N", run: () => newProject(preset) },
    { label: "Open…", keys: "Ctrl O", run: open },
    { label: "Save", keys: "Ctrl S", run: () => void save(false) },
    { label: "Save as…", keys: "Ctrl Shift S", run: () => void save(true) },
    ...(recent.length ? [{ heading: "Recent" }] : []),
    ...recent.map((r, index) => ({ label: r.name, detail: r.folder, run: () => openRecent(index) })),
  ];
  const share: MenuItem[] = [
    { heading: "glTF binary" },
    { label: "Posable, 2K textures", run: () => void exportGlb(true, true, 2048) },
    { label: "Posable, no hair", run: () => void exportGlb(true, false, 2048) },
    { label: "Current pose only", run: () => void exportGlb(false, true, 2048) },
    { heading: "Image" },
    { label: "PNG, 1920 × 1080", run: () => void saveImage(1920, 1080, false) },
    { label: "PNG, 2048 × 2048", run: () => void saveImage(2048, 2048, false) },
    { label: "Film quality, 1920 × 1080", run: () => void saveImage(1920, 1080, true) },
    { label: "Film quality, 3840 × 2160", run: () => void saveImage(3840, 2160, true) },
  ];
  return (
    <header className="topbar">
      <Menu label="File" items={file} />
      <Menu label="Export" items={share} />
      <IconButton label={status.undo ? `Undo ${status.undo.toLowerCase()} (Ctrl Z)` : "Undo"} disabled={!status.undo} onClick={() => void undo()}>
        <Undo2 size={15} />
      </IconButton>
      <IconButton label={status.redo ? `Redo ${status.redo.toLowerCase()} (Ctrl Y)` : "Redo"} disabled={!status.redo} onClick={() => void redo()}>
        <Redo2 size={15} />
      </IconButton>
      <div className="topbar-name">
        <Name />
        {status.dirty && <span className="dirty" title="Unsaved changes" role="img" aria-label="Unsaved changes" />}
      </div>
      <Segmented label="Geometry" value={configuration} options={CONFIGURATIONS} onChange={(id) => void run({ type: "set_configuration", configuration: id })} />
      <Segmented label="Shading" value={shading} options={SHADINGS} onChange={(id) => void changeView({ shading: id })} />
      <IconButton label="Scene panel" active={rightOpen} onClick={() => prefer({ rightOpen: !rightOpen })}>
        <PanelRight size={15} />
      </IconButton>
    </header>
  );
}
