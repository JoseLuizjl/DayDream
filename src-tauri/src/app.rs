//! Application state shared by the window and the MCP server.

use std::collections::HashMap;
use std::future::Future;
use std::path::PathBuf;
use std::pin::Pin;
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use daydream_core::groom::live::Live;
use daydream_core::{Model, Session, project};
use daydream_mcp::{CaptureRequest, Host, Server};
use serde::Serialize;
use tauri::{AppHandle, Emitter, Manager};
use tokio::sync::oneshot;

use crate::settings::Settings;

const AUTOSAVE: Duration = Duration::from_secs(15);
const CAPTURE_TIMEOUT: Duration = Duration::from_secs(20);
const FILM_TIMEOUT: Duration = Duration::from_secs(180);

type Reply = oneshot::Sender<Result<Vec<u8>, String>>;

pub struct App {
    pub handle: AppHandle,
    session: Mutex<Session>,
    /// Hair motion preview. Locked before the session when both are needed.
    pub hair: Mutex<Live>,
    path: Mutex<Option<PathBuf>>,
    settings: Mutex<Settings>,
    settings_path: PathBuf,
    recovery_path: PathBuf,
    projects: PathBuf,
    captures: Mutex<HashMap<u32, Reply>>,
    next_capture: AtomicU32,
    autosaved: AtomicU64,
    asked_to_close: AtomicBool,
    /// A recovery file from an earlier run waits for the person's decision.
    pub undecided: AtomicBool,
    pub server: tokio::sync::Mutex<Option<Server>>,
    pub server_error: Mutex<Option<String>>,
}

pub fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(PoisonError::into_inner)
}

impl App {
    pub fn new(handle: AppHandle, model: Arc<Model>) -> Result<Arc<Self>, Box<dyn std::error::Error>> {
        let paths = handle.path();
        let settings_path = paths.app_config_dir()?.join("settings.json");
        let recovery_path = paths.app_local_data_dir()?.join("recovery.daydream");
        let projects = paths.document_dir()?.join("DayDream");
        let undecided = AtomicBool::new(recovery_path.is_file());
        Ok(Arc::new(Self {
            session: Mutex::new(Session::new(model)?),
            hair: Mutex::default(),
            settings: Mutex::new(Settings::load(&settings_path)),
            path: Mutex::default(),
            settings_path,
            recovery_path,
            projects,
            captures: Mutex::default(),
            next_capture: AtomicU32::new(1),
            autosaved: AtomicU64::new(1),
            asked_to_close: AtomicBool::new(false),
            undecided,
            server: tokio::sync::Mutex::default(),
            server_error: Mutex::default(),
            handle,
        }))
    }

    pub fn settings(&self) -> Settings {
        lock(&self.settings).clone()
    }

    pub fn change_settings(&self, f: impl FnOnce(&mut Settings)) -> Result<(), String> {
        let mut s = lock(&self.settings);
        f(&mut s);
        s.save(&self.settings_path)
    }

    pub fn clear_project_path(&self) {
        *lock(&self.path) = None;
    }

    pub fn recovery_path(&self) -> &PathBuf {
        &self.recovery_path
    }

    pub fn drop_recovery(&self) {
        self.undecided.store(false, Ordering::Relaxed);
        let _ = std::fs::remove_file(&self.recovery_path);
    }

    /// Ask once; a second attempt closes the window even if the interface does
    /// not answer. Unsaved work is then kept for recovery.
    pub fn should_ask_before_closing(&self) -> bool {
        if !self.lock().status().dirty {
            if !self.undecided.load(Ordering::Relaxed) {
                self.drop_recovery();
            }
            return false;
        }
        if self.asked_to_close.swap(true, Ordering::Relaxed) {
            let _ = self.autosave();
            return false;
        }
        true
    }

    pub fn stay_open(&self) {
        self.asked_to_close.store(false, Ordering::Relaxed);
    }

    /// Write unsaved work next to the settings when it changed since last time.
    pub fn autosave(&self) -> Result<(), String> {
        let (revision, bytes) = {
            let s = self.lock();
            let status = s.status();
            if !status.dirty || status.revision == self.autosaved.load(Ordering::Relaxed) || self.undecided.load(Ordering::Relaxed) {
                return Ok(());
            }
            (status.revision, project::encode(s.model(), s.document(), s.view(), None).map_err(|e| e.to_string())?)
        };
        if let Some(folder) = self.recovery_path.parent() {
            std::fs::create_dir_all(folder).map_err(|e| e.to_string())?;
        }
        project::write_atomic(&self.recovery_path, &bytes).map_err(|e| e.to_string())?;
        self.autosaved.store(revision, Ordering::Relaxed);
        Ok(())
    }

    pub fn start_autosave(self: Arc<Self>) {
        std::thread::spawn(move || {
            loop {
                std::thread::sleep(AUTOSAVE);
                if let Err(e) = self.autosave() {
                    let _ = self.handle.emit("autosave-failed", e);
                }
            }
        });
    }

    pub fn finish_capture(&self, id: u32, result: Result<Vec<u8>, String>) {
        if let Some(reply) = lock(&self.captures).remove(&id) {
            let _ = reply.send(result);
        }
    }
}

#[derive(Clone, Serialize)]
struct CaptureEvent {
    id: u32,
    width: u32,
    height: u32,
    rig: bool,
    film: bool,
}

impl Host for App {
    fn session(&self) -> &Mutex<Session> {
        &self.session
    }

    fn changed(&self) {
        let _ = self.handle.emit("changed", ());
    }

    fn capture(&self, r: CaptureRequest) -> Pin<Box<dyn Future<Output = Result<Vec<u8>, String>> + Send + '_>> {
        Box::pin(async move {
            let id = self.next_capture.fetch_add(1, Ordering::Relaxed);
            let (send, receive) = oneshot::channel();
            lock(&self.captures).insert(id, send);
            let event = CaptureEvent { id, width: r.width, height: r.height, rig: r.rig, film: r.film };
            self.handle.emit("capture", event).map_err(|e| e.to_string())?;
            let result = tokio::time::timeout(if r.film { FILM_TIMEOUT } else { CAPTURE_TIMEOUT }, receive).await;
            lock(&self.captures).remove(&id);
            match result {
                Ok(Ok(png)) => png,
                _ => Err("the viewport did not answer; make sure the DayDream window is open and has finished loading".into()),
            }
        })
    }

    fn projects(&self) -> PathBuf {
        self.projects.clone()
    }

    fn project_path(&self) -> Option<PathBuf> {
        lock(&self.path).clone()
    }

    fn set_project_path(&self, path: PathBuf) {
        // A failed settings write only costs the recent files entry.
        let _ = self.change_settings(|s| s.remember(&path));
        *lock(&self.path) = Some(path);
        self.drop_recovery();
        let _ = self.handle.emit("files-changed", ());
    }
}
