//! Drives the server over HTTP the way an MCP client does.

use std::future::Future;
use std::path::{Path, PathBuf};
use std::pin::Pin;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, OnceLock};

use daydream_core::{Command, Model, Origin, Session};
use daydream_mcp::{CaptureRequest, Host, Server};
use reqwest::{Client, StatusCode};
use serde_json::{Value, json};

const TOKEN: &str = "test-token-test-token-test-token-0001";

struct TestHost {
    session: Mutex<Session>,
    folder: tempfile::TempDir,
    path: Mutex<Option<PathBuf>>,
    changes: AtomicUsize,
}

impl Host for TestHost {
    fn session(&self) -> &Mutex<Session> {
        &self.session
    }
    fn changed(&self) {
        self.changes.fetch_add(1, Ordering::Relaxed);
    }
    fn capture(&self, r: CaptureRequest) -> Pin<Box<dyn Future<Output = Result<Vec<u8>, String>> + Send + '_>> {
        // Stands in for the viewport, which needs a window.
        let pixels = vec![90; (r.width * r.height * 3) as usize];
        Box::pin(async move { daydream_core::export::encode_png(r.width, r.height, &pixels).map_err(|e| e.to_string()) })
    }
    fn projects(&self) -> PathBuf {
        self.folder.path().to_owned()
    }
    fn project_path(&self) -> Option<PathBuf> {
        self.path.lock().unwrap().clone()
    }
    fn set_project_path(&self, path: PathBuf) {
        *self.path.lock().unwrap() = Some(path);
    }
}

fn model() -> Arc<Model> {
    static MODEL: OnceLock<Arc<Model>> = OnceLock::new();
    let assets = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../assets/character");
    MODEL.get_or_init(|| Arc::new(Model::load(&assets).unwrap())).clone()
}

struct Fixture {
    host: Arc<TestHost>,
    server: Server,
    http: Client,
}

impl Fixture {
    async fn new() -> Self {
        let host = Arc::new(TestHost {
            session: Mutex::new(Session::new(model()).unwrap()),
            folder: tempfile::tempdir().unwrap(),
            path: Mutex::default(),
            changes: AtomicUsize::new(0),
        });
        let server = Server::start(host.clone(), 0, TOKEN).await.unwrap();
        Self { host, server, http: Client::new() }
    }

    fn request(&self, body: &Value) -> reqwest::RequestBuilder {
        self.http
            .post(format!("http://{}/mcp", self.server.address()))
            .header("accept", "application/json, text/event-stream")
            .json(body)
    }

    async fn rpc(&self, method: &str, params: Value) -> Value {
        let body = json!({ "jsonrpc": "2.0", "id": 1, "method": method, "params": params });
        let r = self.request(&body).bearer_auth(TOKEN).send().await.unwrap();
        assert_eq!(r.status(), StatusCode::OK);
        r.json().await.unwrap()
    }

    async fn call(&self, tool: &str, args: Value) -> Value {
        self.rpc("tools/call", json!({ "name": tool, "arguments": args })).await["result"].clone()
    }

    async fn ok(&self, tool: &str, args: Value) -> Value {
        let r = self.call(tool, args).await;
        assert_ne!(r["isError"], json!(true), "{tool}: {r}");
        r["structuredContent"].clone()
    }

    async fn refused(&self, tool: &str, args: Value) -> String {
        let r = self.call(tool, args).await;
        assert_eq!(r["isError"], json!(true), "{tool} should fail: {r}");
        r["content"][0]["text"].as_str().unwrap().to_owned()
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn only_authorized_local_clients_get_in() {
    let f = Fixture::new().await;
    assert!(f.server.address().ip().is_loopback());
    let body = json!({ "jsonrpc": "2.0", "id": 1, "method": "tools/list" });
    assert_eq!(f.request(&body).send().await.unwrap().status(), StatusCode::UNAUTHORIZED);
    assert_eq!(f.request(&body).bearer_auth("wrong").send().await.unwrap().status(), StatusCode::UNAUTHORIZED);
    let page = f.request(&body).bearer_auth(TOKEN).header("origin", "http://localhost:3000").send().await.unwrap();
    assert_eq!(page.status(), StatusCode::FORBIDDEN);
    let rebound = f.request(&body).bearer_auth(TOKEN).header("host", "attacker.example").send().await.unwrap();
    assert_eq!(rebound.status(), StatusCode::FORBIDDEN);
    assert!(Server::start(f.host.clone(), 0, "short").await.is_err());
}

#[tokio::test(flavor = "multi_thread")]
async fn stopping_frees_the_port() {
    let f = Fixture::new().await;
    let address = f.server.address();
    f.server.stop().await;
    assert!(std::net::TcpListener::bind(address).is_ok());
}

#[tokio::test(flavor = "multi_thread")]
async fn tools_are_described() {
    let f = Fixture::new().await;
    let hello = json!({ "protocolVersion": "2025-06-18", "capabilities": {}, "clientInfo": { "name": "test", "version": "0" } });
    let info = f.rpc("initialize", hello).await;
    assert_eq!(info["result"]["serverInfo"]["name"], "daydream");
    let tools = f.rpc("tools/list", json!({})).await["result"]["tools"].as_array().unwrap().clone();
    assert!(tools.iter().all(|t| t["description"].as_str().is_some_and(|d| d.len() > 20)));
    let names: Vec<_> = tools.iter().map(|t| t["name"].as_str().unwrap()).collect();
    for wanted in [
        "get_character",
        "set_shape",
        "move_rig_handles",
        "sculpt",
        "set_expression",
        "set_hairstyle",
        "groom_hair",
        "capture_viewport",
        "export_glb",
        "undo",
    ] {
        assert!(names.contains(&wanted), "{wanted} missing");
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn edits_share_state_and_history_with_the_interface() {
    let f = Fixture::new().await;
    f.ok("create_character", json!({ "preset": "leila", "configuration": "head_neck" })).await;
    f.ok("set_shape", json!({ "values": { "nose_width": 0.4 } })).await;
    f.ok("move_rig_handles", json!({ "moves": [{ "handle": "chin", "displacement": [0, -2, 1] }] })).await;
    f.ok("sculpt", json!({ "strokes": [{ "tool": "inflate", "radius": 18, "strength": 0.5, "at": { "handle": "cheek_l" } }] })).await;
    f.ok("set_expression", json!({ "preset": "smile", "intensity": 0.7, "gaze": { "yaw": 10, "pitch": 0 } })).await;
    f.ok("set_appearance", json!({ "freckles": 0.4 })).await;

    let c = f.ok("get_character", json!({})).await;
    assert_eq!(c["configuration"], "head_neck");
    assert!(c["measurements_mm"]["mouth_width"].as_f64().unwrap() > 30.0);
    assert!(c["sculpt"]["vertices"].as_u64().unwrap() > 20);
    let gui = json!({ "type": "set_gaze", "yaw": 0, "pitch": 0 });
    let gui: Command = serde_json::from_value(gui).unwrap();
    f.host.lock().execute(&gui, Origin::Interface).unwrap();
    let undone = f.ok("undo", json!({ "steps": 2 })).await;
    assert_eq!(undone["undone"], json!(["Gaze", "Appearance"]));
    f.ok("redo", json!({})).await;
    assert_eq!(f.host.lock().document().appearance.freckles, 0.4);
    assert!(f.host.changes.load(Ordering::Relaxed) >= 8);
}

#[tokio::test(flavor = "multi_thread")]
async fn hair_is_styled_groomed_and_settled() {
    let f = Fixture::new().await;
    let options = f.ok("list_options", json!({ "section": "hair" })).await;
    assert!(options["styles"].as_array().unwrap().iter().any(|s| s["id"] == "bob" && s["area"] == "scalp"));
    f.ok("set_hairstyle", json!({ "style": "bob" })).await;
    f.ok("set_hairstyle", json!({ "style": "stubble" })).await;
    let settings = json!({ "group": "scalp", "shape": { "curl": 0.6 }, "material": { "melanin": 0.4 }, "physics": { "hold": 0.1 } });
    f.ok("set_hair", settings).await;
    let comb = json!({ "tool": "comb", "radius": 40, "strength": 1, "at": { "handle": "temple_l" }, "displacement": [25, 0, -20] });
    f.ok("groom_hair", json!({ "group": "hair", "strokes": [comb] })).await;
    f.ok("settle_hair", json!({ "group": "hair", "seconds": 0.3 })).await;

    let c = f.ok("get_character", json!({})).await;
    let of = |id: &str| c["hair"].as_array().unwrap().iter().find(|g| g["id"] == id).cloned().unwrap();
    assert_eq!(of("hair")["style"], "bob");
    assert!(of("hair")["guides"]["mean_length_mm"].as_f64().unwrap() > 80.0);
    assert!((of("hair")["shape"]["curl"].as_f64().unwrap() - 0.6).abs() < 1e-5);
    assert_eq!(of("beard")["style"], "stubble");
    assert_eq!(f.ok("undo", json!({ "steps": 3 })).await["undone"], json!(["Settle hair", "Comb hair", "Hair"]));
    f.ok("remove_hair", json!({ "group": "beard" })).await;

    assert!(f.refused("set_hairstyle", json!({ "style": "mohawk" })).await.contains("bob"));
    assert!(f.refused("set_hair", json!({ "group": "tail", "shape": { "curl": 1 } })).await.contains("hair"));
    assert!(f.refused("set_hair", json!({ "group": "hair", "shape": { "curl": 7 } })).await.contains("curl"));
    assert!(f.refused("set_hair", json!({ "group": "hair", "curl": 1 })).await.contains("under shape"));
    assert_eq!(f.call("settle_hair", json!({ "group": "hair", "time": 1 })).await["structuredContent"], Value::Null);
}

#[tokio::test(flavor = "multi_thread")]
async fn grouped_edits_undo_together() {
    let f = Fixture::new().await;
    let before = f.host.lock().document().clone();
    f.ok("begin_group", json!({ "label": "Stronger jaw" })).await;
    f.ok("set_shape", json!({ "values": { "jaw_width": 0.5 } })).await;
    f.ok("set_shape", json!({ "values": { "chin_width": 0.3 } })).await;
    f.ok("end_group", json!({ "keep": true })).await;
    assert_eq!(f.ok("undo", json!({})).await["undone"], json!(["Stronger jaw"]));
    assert_eq!(*f.host.lock().document(), before);

    let bad = json!({ "label": "x", "edits": [{ "type": "set_parameters", "values": { "jaw_width": 0.5 } }, { "type": "set_gaze", "yaw": 500, "pitch": 0 }] });
    assert!(f.refused("edit_character", bad).await.contains("nothing was changed"));
    assert_eq!(*f.host.lock().document(), before);
}

#[tokio::test(flavor = "multi_thread")]
async fn mistakes_come_back_with_valid_names() {
    let f = Fixture::new().await;
    assert!(f.refused("set_shape", json!({ "values": { "nose": 1 } })).await.contains("nose_width"));
    assert!(f.refused("set_shape", json!({ "values": { "nose_width": 3 } })).await.contains("between -1 and 1"));
    assert!(f.refused("set_expression", json!({ "weights": { "grin": 1 } })).await.contains("lip_corner_puller_l"));
    f.refused("capture_viewport", json!({ "width": 9000 })).await;
}

#[tokio::test(flavor = "multi_thread")]
async fn captures_are_images() {
    let f = Fixture::new().await;
    let r = f.call("capture_viewport", json!({ "width": 128, "height": 96, "view": { "preset": "left_profile", "focus": "nose" } })).await;
    assert_eq!(r["content"][0]["type"], "image");
    assert_eq!(r["content"][0]["mimeType"], "image/png");
    assert_eq!(f.host.lock().view().camera.azimuth, 90.0);
}

#[tokio::test(flavor = "multi_thread")]
async fn files_stay_in_the_projects_folder() {
    let f = Fixture::new().await;
    for bad in ["../escape", "C:\\Windows\\x", "nul", "a/b"] {
        f.refused("save_project", json!({ "name": bad })).await;
        f.refused("export_glb", json!({ "name": bad })).await;
        f.refused("open_project", json!({ "name": bad, "discard_changes": true })).await;
    }
    f.ok("set_shape", json!({ "values": { "nose_width": 0.4 } })).await;
    f.ok("save_project", json!({ "name": "Study 1" })).await;
    assert_eq!(f.ok("list_projects", json!({})).await, json!({ "projects": ["Study 1"], "open": "Study 1" }));
    f.ok("set_shape", json!({ "values": { "nose_width": -0.4 } })).await;
    assert!(f.refused("open_project", json!({ "name": "Study 1" })).await.contains("unsaved"));
    f.ok("open_project", json!({ "name": "Study 1", "discard_changes": true })).await;
    assert_eq!(f.host.lock().document().identity.parameters["nose_width"], [0.4, 0.4]);

    std::fs::write(f.host.projects().join("Other.daydream"), b"mine").unwrap();
    assert!(f.refused("save_project", json!({ "name": "Other" })).await.contains("already exists"));
    let out = f.ok("export_glb", json!({ "name": "head", "texture_size": 512, "morph_targets": false })).await;
    assert_eq!(out["exported"], "exports/head.glb");
    assert!(std::fs::read(f.host.projects().join("exports/head.glb")).unwrap().starts_with(b"glTF"));
    f.refused("export_glb", json!({ "name": "head" })).await;
}
