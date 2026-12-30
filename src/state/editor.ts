import { listen } from "@tauri-apps/api/event";
import { getCurrentWindow } from "@tauri-apps/api/window";
import { api } from "../backend/api";
import { readGeometry, readJson } from "../backend/bundle";
import type { Camera, CaptureRequest, Command, Snapshot, ViewPatch } from "../backend/types";
import { Viewport } from "../viewport/viewport";
import { JobQueue } from "./queue";
import { get, notify, prefer, set } from "./store";

let viewport: Viewport | null = null;
const queue = new JobQueue((e) => notify(String(e instanceof Error ? e.message : e), "error"));

export const currentViewport = () => viewport;

function receive(packet: ArrayBuffer, ease = true) {
  const [snapshot, at] = readJson<Snapshot>(packet);
  const last = get().snapshot;
  viewport?.apply(snapshot, readGeometry(packet, at), ease);
  if (viewport && last && last.status.view_revision !== snapshot.status.view_revision && !sameCamera(snapshot.view.camera, viewport.camera.state)) {
    viewport.lookFrom(snapshot.view.camera, true);
  }
  set({ snapshot });
}

function sameCamera(a: Camera, b: Camera): boolean {
  const near = (x: number, y: number) => Math.abs(x - y) < 1e-3;
  return near(a.azimuth, b.azimuth) && near(a.elevation, b.elevation) && near(a.distance, b.distance) && near(a.fov, b.fov) && a.target.every((t, i) => near(t, b.target[i]));
}

/** Run a call that answers with a state packet, after everything queued. */
export function send(call: () => Promise<ArrayBuffer>, key: string | null = null, ease = true): Promise<void> {
  return queue.push(async () => {
    const packet = await call();
    if (packet.byteLength) receive(packet, ease);
  }, key);
}

export const run = (command: Command) => send(() => api.execute(command));

/** One undo step made of many live updates, as while dragging a slider. */
export const live = {
  begin: (label: string) => send(() => api.beginEdit(label)),
  update: (command: Command) => send(() => api.execute(command), "live", false),
  end: () => send(() => api.endEdit(true)),
};

export const undo = () => send(api.undo);
export const redo = () => send(api.redo);
export const changeView = (patch: ViewPatch) => send(() => api.setView(patch));

let cameraTimer = 0;

/** Report camera moves made with the pointer once they settle. */
export function cameraMoved() {
  clearTimeout(cameraTimer);
  cameraTimer = window.setTimeout(() => {
    if (viewport) void send(() => api.setView({ ...viewport!.camera.state }), "camera");
  }, 120);
}

export async function start(canvas: HTMLCanvasElement, overlay: HTMLCanvasElement) {
  try {
    const catalog = await api.catalog();
    viewport = await Viewport.create(canvas, overlay, catalog.handles);
    viewport.onStats = throttle((frame) => set({ frame }), 250);
    const box = canvas.parentElement!.getBoundingClientRect();
    viewport.resize(box.width, box.height);
    if (get().preferences.quality === "low") viewport.setQuality("low");
    set({ catalog, adapter: viewport.adapter });
    receive(await api.sync(true), false);
    await subscribe();
    set({ files: await api.files(), agent: await api.agent(), phase: "ready" });
    await offerRecovery();
  } catch (e) {
    set({ phase: "failed", failure: String(e instanceof Error ? e.message : e) });
  }
}

function throttle<T>(f: (value: T) => void, ms: number) {
  let last = 0;
  return (value: T) => {
    const now = performance.now();
    if (now - last < ms) return;
    last = now;
    f(value);
  };
}

async function subscribe() {
  await listen("changed", () => void send(() => api.sync(false), "sync"));
  await listen<CaptureRequest>("capture", ({ payload }) => void answerCapture(payload));
  await listen("files-changed", () => void api.files().then((files) => set({ files })));
  await listen("agent-changed", () => void api.agent().then((agent) => set({ agent })));
  await listen("close-requested", askBeforeClosing);
  await listen<string>("autosave-failed", ({ payload }) => notify(`Automatic recovery could not save: ${payload}`, "error"));
}

async function answerCapture({ id, width, height, rig, film }: CaptureRequest) {
  try {
    let png: Uint8Array | null = null;
    // Queued behind pending edits, so the image shows all of them.
    await queue.push(async () => {
      receive(await api.sync(false), false);
      png = await viewport!.capture(width, height, rig, film);
    });
    if (!png) throw new Error("the viewport could not render");
    await api.captured(id, png);
  } catch (e) {
    await api.captured(id, null, String(e instanceof Error ? e.message : e));
  }
}

async function offerRecovery() {
  const name = await api.recovery();
  if (!name) return;
  const decide = (accept: boolean) => () => {
    set({ dialog: null });
    void send(() => api.recover(accept));
  };
  set({
    dialog: {
      title: "Recover unsaved work?",
      text: `"${name}" was not saved when DayDream last closed.`,
      actions: [
        { label: "Discard", run: decide(false) },
        { label: "Recover", primary: true, run: decide(true) },
      ],
    },
  });
}

/** Run `next` right away, or after the person decides about unsaved changes. */
function guard(next: () => void, cancel: () => void = () => {}) {
  if (!get().snapshot?.status.dirty) return next();
  const close = (after: () => void) => () => {
    set({ dialog: null });
    after();
  };
  set({
    dialog: {
      title: "Save changes?",
      text: `"${get().snapshot!.document.name}" has unsaved changes.`,
      actions: [
        { label: "Cancel", run: close(cancel) },
        { label: "Don't save", run: close(next) },
        { label: "Save", primary: true, run: close(() => void save(false).then((ok) => (ok ? next() : cancel()))) },
      ],
    },
  });
}

function askBeforeClosing() {
  guard(() => void api.quit(), () => void api.quit(true));
}

export async function save(choose: boolean): Promise<boolean> {
  let saved = false;
  await queue.push(async () => {
    const files = await api.save(choose, await viewport!.capture(256, 256, false));
    if (!files) return;
    set({ files });
    receive(await api.sync(false));
    notify(`Saved ${files.name}`);
    saved = true;
  });
  return saved;
}

const settled = (call: () => Promise<ArrayBuffer>) => send(call, null, false).then(() => api.files()).then((files) => set({ files }));

export const newProject = (preset: string) => guard(() => void settled(() => api.newProject(preset)));
export const open = () => guard(() => void settled(api.open));
export const openRecent = (index: number) => guard(() => void settled(() => api.openRecent(index)));

export const exportGlb = (morphs: boolean, hair: boolean, size: number) =>
  queue.push(async () => {
    const done = await api.exportGlb(morphs, hair, size);
    if (done) notify(`Exported ${done}`);
  });

export const saveImage = (width: number, height: number, film: boolean) =>
  queue.push(async () => {
    const done = await api.savePng(await viewport!.capture(width, height, false, film));
    if (done) notify(`Saved ${done}`);
  });

export function setQuality(quality: "high" | "low") {
  prefer({ quality });
  viewport?.setQuality(quality);
}

export async function measure() {
  if (viewport) set({ measured: await viewport.measure(4) });
}

/** Keep the window title in step with the project. */
export function titleFor(s: Snapshot | null, file: string | null): string {
  if (!s) return "DayDream";
  return `${s.status.dirty ? "• " : ""}${file ?? s.document.name} – DayDream`;
}

export function setTitle(title: string) {
  document.title = title;
  void getCurrentWindow().setTitle(title);
}
