use std::future::Future;
use std::path::PathBuf;
use std::pin::Pin;
use std::sync::{Mutex, MutexGuard, PoisonError};

use daydream_core::Session;

pub const MAX_CAPTURE: u32 = 2048;

#[derive(Debug, Clone, Copy)]
pub struct CaptureRequest {
    pub width: u32,
    pub height: u32,
    /// Draw the rig handles over the image.
    pub rig: bool,
    /// Draw every strand and average many images, which takes seconds.
    pub film: bool,
}

/// What the server needs from the application around it.
pub trait Host: Send + Sync + 'static {
    fn session(&self) -> &Mutex<Session>;

    /// Called after every change so the interface can catch up.
    fn changed(&self);

    /// Render the shared view and return a PNG.
    fn capture(&self, request: CaptureRequest) -> Pin<Box<dyn Future<Output = Result<Vec<u8>, String>> + Send + '_>>;

    /// Folder holding projects and exports.
    fn projects(&self) -> PathBuf;

    /// Path of the open project, if it has been saved.
    fn project_path(&self) -> Option<PathBuf>;

    /// The session was saved to or loaded from `path`.
    fn set_project_path(&self, path: PathBuf);

    fn lock(&self) -> MutexGuard<'_, Session> {
        // Edits are all or nothing, so a panicking client leaves a valid state.
        self.session().lock().unwrap_or_else(PoisonError::into_inner)
    }
}
