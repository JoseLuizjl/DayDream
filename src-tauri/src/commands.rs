//! Editing commands of the desktop interface.

use std::sync::Arc;

use daydream_core::command::RigTarget;
use daydream_core::groom::brush::GroomBrush;
use daydream_core::pick::{Hit, Ray};
use daydream_core::sculpt::Brush;
use daydream_core::view::ViewPatch;
use daydream_core::{Command, Origin, Session, scene};
use daydream_mcp::Host;
use glam::Vec3;
use percent_encoding::percent_decode_str;
use tauri::State;
use tauri::ipc::{InvokeBody, Request, Response};

use crate::app::{App, lock};

pub type Shared<'a> = State<'a, Arc<App>>;
pub type Packet = Result<Response, String>;

/// Run an edit and answer with the state it leads to.
pub fn edit(app: &App, f: impl FnOnce(&mut Session) -> daydream_core::Result<()>) -> Packet {
    let mut s = app.lock();
    f(&mut s).map_err(|e| e.to_string())?;
    Ok(Response::new(scene::sync_packet(&mut s, false)))
}

#[tauri::command(async)]
pub fn catalog(app: Shared) -> serde_json::Value {
    scene::catalog(app.lock().model())
}

#[tauri::command(async)]
pub fn model_bundle(app: Shared) -> Response {
    let model = app.lock().model().clone();
    Response::new(scene::model_bundle(&model))
}

#[tauri::command(async)]
pub fn hair_bundle(app: Shared, id: String, draft: bool) -> Packet {
    // Building strands takes a while; work on a copy so editing can continue.
    let (model, group) = {
        let s = app.lock();
        (s.model().clone(), s.document().hair.group(&id).map_err(|e| e.to_string())?.clone())
    };
    Ok(Response::new(scene::hair_bundle(&model, &group, draft)))
}

/// Advance the hair motion preview and answer with the guides to draw.
#[tauri::command(async)]
pub fn hair_frame(app: Shared, dt: f32) -> Response {
    let mut live = lock(&app.hair);
    let next = app.lock().hair_input(live.revision());
    if let Some(next) = next {
        live.update(next);
    }
    if dt > 0.0 {
        live.step(dt);
    }
    Response::new(live.packet())
}

/// Make the hair as it hangs in the motion preview the groomed shape.
#[tauri::command(async)]
pub fn keep_hair(app: Shared) -> Packet {
    let shapes = {
        let mut live = lock(&app.hair);
        let next = app.lock().hair_input(live.revision());
        if let Some(next) = next {
            live.update(next);
        }
        live.shapes()
    };
    if shapes.is_empty() {
        return Err("no hair is moving; turn on simulation first".into());
    }
    edit(&app, |s| s.keep_hair(&shapes, Origin::Interface))
}

#[tauri::command(async)]
pub fn texture(app: Shared, name: String) -> Packet {
    const NAMES: [&str; 8] =
        ["skin_tissue", "skin_surface", "skin_normal", "bust_tissue", "bust_surface", "bust_normal", "pores", "iris"];
    let known = NAMES.iter().find(|n| **n == name).ok_or("unknown texture")?;
    let folder = app.lock().model().directory.clone();
    std::fs::read(folder.join(format!("{known}.png"))).map(Response::new).map_err(|e| e.to_string())
}

#[tauri::command(async)]
pub fn sync(app: Shared, full: bool) -> Response {
    Response::new(scene::sync_packet(&mut app.lock(), full))
}

#[tauri::command(async)]
pub fn execute(app: Shared, command: Command) -> Packet {
    edit(&app, |s| s.execute(&command, Origin::Interface))
}

#[tauri::command(async)]
pub fn set_view(app: Shared, patch: ViewPatch) -> Packet {
    edit(&app, |s| s.set_view(&patch))
}

#[tauri::command(async)]
pub fn undo(app: Shared) -> Packet {
    edit(&app, |s| s.undo().map(drop))
}

#[tauri::command(async)]
pub fn redo(app: Shared) -> Packet {
    edit(&app, |s| s.redo().map(drop))
}

#[tauri::command(async)]
pub fn begin_edit(app: Shared, label: String) -> Packet {
    edit(&app, |s| s.begin(&label, Origin::Interface))
}

#[tauri::command(async)]
pub fn end_edit(app: Shared, keep: bool) -> Packet {
    edit(&app, |s| if keep { s.commit(Origin::Interface) } else { s.cancel(Origin::Interface) })
}

#[tauri::command(async)]
pub fn take_over(app: Shared) -> Packet {
    edit(&app, |s| {
        s.take_over();
        Ok(())
    })
}

#[tauri::command(async)]
pub fn pick(app: Shared, ray: Ray) -> Option<Hit> {
    app.lock().pick(ray)
}

#[tauri::command(async)]
pub fn begin_stroke(app: Shared, brush: Brush, ray: Ray) -> Result<Option<Hit>, String> {
    app.lock().begin_stroke(brush, ray).map_err(|e| e.to_string())
}

#[tauri::command(async)]
pub fn move_stroke(app: Shared, ray: Ray, frames: f32) -> Packet {
    edit(&app, |s| s.move_stroke(ray, frames))
}

#[tauri::command(async)]
pub fn begin_groom(app: Shared, group: String, brush: GroomBrush, ray: Ray) -> Result<Option<Vec3>, String> {
    app.lock().begin_groom(&group, brush, ray).map_err(|e| e.to_string())
}

#[tauri::command(async)]
pub fn move_groom(app: Shared, ray: Ray, frames: f32) -> Packet {
    edit(&app, |s| s.move_groom(ray, frames))
}

#[tauri::command(async)]
pub fn begin_handle(app: Shared, handle: String, target: RigTarget, symmetric: bool) -> Result<Vec3, String> {
    app.lock().begin_handle(&handle, target, symmetric).map_err(|e| e.to_string())
}

#[tauri::command(async)]
pub fn move_handle(app: Shared, displacement: Vec3) -> Packet {
    edit(&app, |s| s.move_handle(displacement))
}

pub fn header(request: &Request, name: &str) -> Option<String> {
    let raw = request.headers().get(name)?.to_str().ok()?;
    percent_decode_str(raw).decode_utf8().ok().map(Into::into)
}

pub fn body(request: &Request) -> Result<Vec<u8>, String> {
    match request.body() {
        InvokeBody::Raw(bytes) => Ok(bytes.clone()),
        InvokeBody::Json(_) => Err("expected binary data".into()),
    }
}

#[tauri::command(async)]
pub fn capture_result(app: Shared, request: Request) -> Result<(), String> {
    let id = header(&request, "id").and_then(|v| v.parse().ok()).ok_or("missing capture id")?;
    let result = match header(&request, "error") {
        Some(e) => Err(e),
        None => body(&request),
    };
    app.finish_capture(id, result);
    Ok(())
}
