//! Preferences kept between runs.

use std::path::{Path, PathBuf};

use base64::Engine;
use daydream_core::project::write_atomic;
use serde::{Deserialize, Serialize};

pub const DEFAULT_PORT: u16 = 7345;
const RECENT: usize = 8;

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    pub agent_enabled: bool,
    pub agent_port: u16,
    pub agent_token: String,
    pub recent: Vec<PathBuf>,
}

impl Default for Settings {
    fn default() -> Self {
        Self { agent_enabled: false, agent_port: DEFAULT_PORT, agent_token: String::new(), recent: Vec::new() }
    }
}

impl Settings {
    /// Unreadable settings fall back to defaults; access stays off.
    pub fn load(path: &Path) -> Self {
        std::fs::read(path).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default()
    }

    pub fn save(&self, path: &Path) -> Result<(), String> {
        if let Some(folder) = path.parent() {
            std::fs::create_dir_all(folder).map_err(|e| e.to_string())?;
        }
        let json = serde_json::to_vec_pretty(self).map_err(|e| e.to_string())?;
        write_atomic(path, &json).map_err(|e| e.to_string())
    }

    pub fn remember(&mut self, path: &Path) {
        self.recent.retain(|p| p != path);
        self.recent.insert(0, path.to_owned());
        self.recent.truncate(RECENT);
    }
}

pub fn new_token() -> Result<String, String> {
    let mut bytes = [0u8; 32];
    getrandom::fill(&mut bytes).map_err(|e| e.to_string())?;
    Ok(base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(bytes))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn settings_survive_a_restart_and_damage() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("nested/settings.json");
        assert!(!Settings::load(&path).agent_enabled);
        let mut s = Settings { agent_enabled: true, ..Default::default() };
        for i in 0..12 {
            s.remember(Path::new(&format!("{}.daydream", i % 10)));
        }
        assert_eq!(s.recent.len(), RECENT);
        assert_eq!(s.recent[0], Path::new("1.daydream"));
        s.save(&path).unwrap();
        assert_eq!(Settings::load(&path).recent, s.recent);
        std::fs::write(&path, b"{ broken").unwrap();
        assert!(!Settings::load(&path).agent_enabled);
    }

    #[test]
    fn tokens_are_accepted_and_unique() {
        let (a, b) = (new_token().unwrap(), new_token().unwrap());
        assert!(daydream_mcp::valid_token(&a));
        assert_ne!(a, b);
    }
}
