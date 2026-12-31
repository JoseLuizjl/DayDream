use std::net::{Ipv4Addr, SocketAddr};
use std::sync::Arc;

use axum::extract::{Request, State};
use axum::http::{StatusCode, header};
use axum::middleware::{self, Next};
use axum::response::{IntoResponse, Response};
use rmcp::transport::streamable_http_server::session::local::LocalSessionManager;
use rmcp::transport::streamable_http_server::{StreamableHttpServerConfig, StreamableHttpService};
use tokio::net::TcpListener;
use tokio::task::JoinHandle;
use tokio_util::sync::CancellationToken;

use crate::host::Host;
use crate::tools::Tools;

/// A running server. Dropping it stops listening.
pub struct Server {
    address: SocketAddr,
    stop: CancellationToken,
    task: JoinHandle<()>,
}

/// Tokens guard a local service; insist on enough entropy to resist guessing.
pub fn valid_token(token: &str) -> bool {
    token.len() >= 32 && token.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
}

impl Server {
    /// Listen on `127.0.0.1:port`; port 0 picks a free one.
    pub async fn start(host: Arc<dyn Host>, port: u16, token: &str) -> Result<Self, String> {
        if !valid_token(token) {
            return Err("the access token must have at least 32 URL-safe characters".into());
        }
        let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, port))
            .await
            .map_err(|e| format!("port {port} is not available: {e}"))?;
        let address = listener.local_addr().map_err(|e| e.to_string())?;
        let stop = CancellationToken::new();
        // Every request stands alone: no session can outlive its token. Any
        // request carrying a browser Origin is refused.
        let config = StreamableHttpServerConfig::default()
            .with_legacy_session_mode(false)
            .with_json_response(true)
            .with_max_request_body_bytes(1 << 20)
            .with_cancellation_token(stop.child_token())
            .enforce_origin_validation();
        let service = StreamableHttpService::new(move || Ok(Tools::new(host.clone())), Arc::new(LocalSessionManager::default()), config);
        let expected: Arc<str> = format!("Bearer {token}").into();
        let app = axum::Router::new().nest_service("/mcp", service).layer(middleware::from_fn_with_state(expected, authorize));
        let signal = stop.clone();
        let task = tokio::spawn(async move {
            let _ = axum::serve(listener, app).with_graceful_shutdown(signal.cancelled_owned()).await;
        });
        Ok(Self { address, stop, task })
    }

    pub fn address(&self) -> SocketAddr {
        self.address
    }

    /// Stop accepting requests and wait until the port is free.
    pub async fn stop(mut self) {
        self.stop.cancel();
        if tokio::time::timeout(std::time::Duration::from_secs(2), &mut self.task).await.is_err() {
            self.task.abort();
        }
    }
}

impl Drop for Server {
    fn drop(&mut self) {
        self.stop.cancel();
        self.task.abort();
    }
}

async fn authorize(State(expected): State<Arc<str>>, request: Request, next: Next) -> Response {
    let given = request.headers().get(header::AUTHORIZATION).map(|v| v.as_bytes()).unwrap_or_default();
    if same(given, expected.as_bytes()) {
        next.run(request).await
    } else {
        (StatusCode::UNAUTHORIZED, [(header::WWW_AUTHENTICATE, "Bearer")], "missing or wrong access token").into_response()
    }
}

/// Compare without revealing how many bytes match.
fn same(a: &[u8], b: &[u8]) -> bool {
    a.len() == b.len() && a.iter().zip(b).fold(0, |d, (x, y)| d | (x ^ y)) == 0
}
