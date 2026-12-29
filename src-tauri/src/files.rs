//! Project files, exports and recovery. Dialogs open here, so the web view
//! never sees or chooses a path.

use std::path::{Path, PathBuf};
use std::sync::atomic::Ordering;

use daydream_core::export::{self, Options};
use daydream_core::project::{self, EXTENSION};
use daydream_core::scene;
use daydream_mcp::Host;
use serde::Serialize;
use tauri::ipc::{Request, Response};
use tauri_plugin_dialog::{DialogExt, FileDialogBuilder};

use crate::app::App;
use crate::commands::{Packet, Shared, body, header};

#[derive(Serialize)]
pub struct Recent {
    name: String,
    folder: String,
}

#[derive(Serialize)]
pub struct FileState {
    name: Option<String>,
    recent: Vec<Recent>,
}

fn stem(path: &Path) -> String {
    path.file_stem().unwrap_or_default().to_string_lossy().into_owned()
}

fn state(app: &App) -> FileState {
    let recent = app.settings().recent;
    FileState {
        name: app.project_path().as_deref().map(stem),
        recent: recent
            .iter()
            .map(|p| Recent { name: stem(p), folder: p.parent().map(|f| f.display().to_string()).unwrap_or_default() })
            .collect(),
    }
}

fn dialog(app: &App, label: &str, extension: &str, folder: &Path) -> FileDialogBuilder<tauri::Wry> {
    let _ = std::fs::create_dir_all(folder);
    app.handle.dialog().file().add_filter(label, &[extension]).set_directory(folder)
}

/// Characters Windows does not allow in file names become dashes.
fn suggested(app: &App) -> String {
    app.lock().document().name.chars().map(|c| if "<>:\"/\\|?*".contains(c) { '-' } else { c }).collect()
}

fn choose_target(app: &App, label: &str, extension: &str, folder: &Path) -> Option<PathBuf> {
    let name = format!("{}.{extension}", suggested(app));
    let path = dialog(app, label, extension, folder).set_file_name(name).blocking_save_file()?.into_path().ok()?;
    Some(if path.extension().is_some_and(|e| e.eq_ignore_ascii_case(extension)) { path } else { path.with_extension(extension) })
}

fn load(app: &App, path: PathBuf) -> Packet {
    let bytes = std::fs::read(&path).map_err(|e| format!("{}: {e}", stem(&path)))?;
    let mut s = app.lock();
    let (doc, view) = project::decode(s.model(), &bytes).map_err(|e| e.to_string())?;
    s.open(doc, view).map_err(|e| e.to_string())?;
    let packet = scene::sync_packet(&mut s, false);
    drop(s);
    app.set_project_path(path);
    Ok(Response::new(packet))
}

#[tauri::command(async)]
pub fn file_state(app: Shared) -> FileState {
    state(&app)
}

/// Answers with an empty body when the dialog is dismissed.
#[tauri::command(async)]
pub fn open_project(app: Shared) -> Packet {
    let picked = dialog(&app, "DayDream project", EXTENSION, &app.projects()).blocking_pick_file();
    match picked.and_then(|p| p.into_path().ok()) {
        Some(path) => load(&app, path),
        None => Ok(Response::new(Vec::new())),
    }
}

#[tauri::command(async)]
pub fn open_recent(app: Shared, index: usize) -> Packet {
    let path = app.settings().recent.get(index).cloned().ok_or("that project is no longer listed")?;
    if !path.is_file() {
        app.change_settings(|s| s.recent.retain(|p| *p != path))?;
        return Err(format!("{} was moved or deleted", stem(&path)));
    }
    load(&app, path)
}

#[tauri::command(async)]
pub fn save_project(app: Shared, request: Request) -> Result<Option<FileState>, String> {
    let choose = header(&request, "choose").as_deref() == Some("true");
    let thumbnail = body(&request)?;
    let path = match app.project_path().filter(|_| !choose) {
        Some(path) => path,
        None => match choose_target(&app, "DayDream project", EXTENSION, &app.projects()) {
            Some(path) => path,
            None => return Ok(None),
        },
    };
    let mut s = app.lock();
    let revision = s.revision();
    let thumbnail = (!thumbnail.is_empty()).then_some(thumbnail.as_slice());
    let bytes = project::encode(s.model(), s.document(), s.view(), thumbnail).map_err(|e| e.to_string())?;
    project::write_atomic(&path, &bytes).map_err(|e| e.to_string())?;
    s.mark_saved(revision);
    drop(s);
    app.set_project_path(path);
    Ok(Some(state(&app)))
}

#[tauri::command(async)]
pub fn new_project(app: Shared, preset: String) -> Packet {
    let mut s = app.lock();
    let doc = daydream_core::command::new_document(s.model(), &preset, s.document().configuration).map_err(|e| e.to_string())?;
    let view = s.view().clone();
    s.open(doc, view).map_err(|e| e.to_string())?;
    let packet = scene::sync_packet(&mut s, false);
    drop(s);
    app.clear_project_path();
    app.drop_recovery();
    Ok(Response::new(packet))
}

#[tauri::command(async)]
pub fn export_glb(app: Shared, morphs: bool, hair: bool, texture_size: u32) -> Result<Option<String>, String> {
    let Some(path) = choose_target(&app, "glTF binary", "glb", &app.projects().join("exports")) else { return Ok(None) };
    let (model, doc) = {
        let s = app.lock();
        (s.model().clone(), s.document().clone())
    };
    let glb = export::glb(&model, &doc, Options { morphs, hair, texture_size }).map_err(|e| e.to_string())?;
    project::write_atomic(&path, &glb).map_err(|e| e.to_string())?;
    Ok(Some(format!("{}.glb, {:.1} MB", stem(&path), glb.len() as f64 / 1e6)))
}

#[tauri::command(async)]
pub fn save_png(app: Shared, request: Request) -> Result<Option<String>, String> {
    let png = body(&request)?;
    if !png.starts_with(b"\x89PNG") {
        return Err("the capture is not a PNG image".into());
    }
    let Some(path) = choose_target(&app, "PNG image", "png", &app.projects().join("captures")) else { return Ok(None) };
    project::write_atomic(&path, &png).map_err(|e| e.to_string())?;
    Ok(Some(format!("{}.png", stem(&path))))
}

/// Name of a character left unsaved by an earlier run.
#[tauri::command(async)]
pub fn recovery(app: Shared) -> Option<String> {
    if !app.undecided.load(Ordering::Relaxed) {
        return None;
    }
    let bytes = std::fs::read(app.recovery_path()).ok()?;
    let model = app.lock().model().clone();
    match project::decode(&model, &bytes) {
        Ok((doc, _)) => Some(doc.name),
        Err(_) => {
            app.drop_recovery();
            None
        }
    }
}

#[tauri::command(async)]
pub fn recover(app: Shared, accept: bool) -> Packet {
    let mut s = app.lock();
    if accept {
        let bytes = std::fs::read(app.recovery_path()).map_err(|e| e.to_string())?;
        let (doc, view) = project::decode(s.model(), &bytes).map_err(|e| e.to_string())?;
        s.open(doc, view).map_err(|e| e.to_string())?;
        s.mark_unsaved();
        // The file stays until the character is saved or replaced.
        app.undecided.store(false, Ordering::Relaxed);
    } else {
        app.drop_recovery();
    }
    Ok(Response::new(scene::sync_packet(&mut s, false)))
}

/// Close after the person chose to; `leave` keeps the window open.
#[tauri::command(async)]
pub fn quit(app: Shared, leave: Option<bool>) {
    if leave == Some(true) {
        return app.stay_open();
    }
    app.drop_recovery();
    app.handle.exit(0);
}
