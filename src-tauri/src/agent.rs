//! Turns MCP access on and off.

use std::sync::Arc;

use daydream_mcp::Server;
use serde::Serialize;
use tauri::Emitter;

use crate::app::{App, lock};
use crate::commands::Shared;
use crate::settings::new_token;

#[derive(Serialize)]
pub struct AgentStatus {
    enabled: bool,
    running: bool,
    port: u16,
    url: String,
    token: String,
    error: Option<String>,
}

async fn status(app: &App) -> AgentStatus {
    let s = app.settings();
    AgentStatus {
        enabled: s.agent_enabled,
        running: app.server.lock().await.is_some(),
        port: s.agent_port,
        url: format!("http://127.0.0.1:{}/mcp", s.agent_port),
        token: s.agent_token,
        error: lock(&app.server_error).clone(),
    }
}

/// Bring the server in line with the settings.
pub async fn apply(app: &Arc<App>) {
    let mut slot = app.server.lock().await;
    if let Some(running) = slot.take() {
        running.stop().await;
    }
    let s = app.settings();
    let started = match s.agent_enabled {
        true => Server::start(app.clone(), s.agent_port, &s.agent_token).await.map(Some),
        false => Ok(None),
    };
    let (server, error) = match started {
        Ok(server) => (server, None),
        Err(e) => (None, Some(e)),
    };
    *slot = server;
    *lock(&app.server_error) = error;
    drop(slot);
    let _ = app.handle.emit("agent-changed", ());
}

#[tauri::command]
pub async fn agent_status(app: Shared<'_>) -> Result<AgentStatus, String> {
    Ok(status(&app).await)
}

#[tauri::command]
pub async fn configure_agent(app: Shared<'_>, enabled: bool, port: u16) -> Result<AgentStatus, String> {
    if port < 1024 {
        return Err("choose a port from 1024 to 65535".into());
    }
    let token = new_token()?;
    app.change_settings(|s| {
        s.agent_enabled = enabled;
        s.agent_port = port;
        if s.agent_token.is_empty() {
            s.agent_token = token;
        }
    })?;
    apply(&app).await;
    Ok(status(&app).await)
}

#[tauri::command]
pub async fn renew_agent_token(app: Shared<'_>) -> Result<AgentStatus, String> {
    let token = new_token()?;
    app.change_settings(|s| s.agent_token = token)?;
    apply(&app).await;
    Ok(status(&app).await)
}
