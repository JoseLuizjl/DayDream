#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod agent;
mod app;
mod commands;
mod files;
mod settings;

use std::sync::Arc;

use daydream_core::Model;
use tauri::path::BaseDirectory;
use tauri::{Emitter, Manager, WindowEvent};

use crate::app::App;

fn main() {
    let app = tauri::Builder::default()
        .plugin(tauri_plugin_single_instance::init(|app, _, _| {
            if let Some(w) = app.get_webview_window("main") {
                let _ = w.unminimize();
                let _ = w.set_focus();
            }
        }))
        .plugin(tauri_plugin_dialog::init())
        .setup(|app| {
            let assets = app.path().resolve("character", BaseDirectory::Resource)?;
            let model = Arc::new(Model::load(&assets)?);
            let state = App::new(app.handle().clone(), model)?;
            app.manage(state.clone());
            state.clone().start_autosave();
            tauri::async_runtime::spawn(async move { agent::apply(&state).await });
            Ok(())
        })
        .on_window_event(|window, event| {
            if let WindowEvent::CloseRequested { api, .. } = event {
                let state = window.state::<Arc<App>>();
                if state.should_ask_before_closing() {
                    api.prevent_close();
                    let _ = window.emit("close-requested", ());
                }
            }
        })
        .invoke_handler(tauri::generate_handler![
            commands::catalog,
            commands::model_bundle,
            commands::hair_bundle,
            commands::hair_frame,
            commands::keep_hair,
            commands::texture,
            commands::sync,
            commands::execute,
            commands::set_view,
            commands::undo,
            commands::redo,
            commands::begin_edit,
            commands::end_edit,
            commands::take_over,
            commands::pick,
            commands::begin_stroke,
            commands::move_stroke,
            commands::begin_groom,
            commands::move_groom,
            commands::begin_handle,
            commands::move_handle,
            commands::capture_result,
            files::file_state,
            files::open_project,
            files::open_recent,
            files::save_project,
            files::new_project,
            files::export_glb,
            files::save_png,
            files::recovery,
            files::recover,
            files::quit,
            agent::agent_status,
            agent::configure_agent,
            agent::renew_agent_token,
        ])
        .run(tauri::generate_context!());
    if let Err(e) = app {
        eprintln!("DayDream could not start: {e}");
        std::process::exit(1);
    }
}
