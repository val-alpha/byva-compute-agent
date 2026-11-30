#![allow(dead_code)]

use std::collections::BTreeMap;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use axum::Router;
use axum::extract::State;
use axum::http::{HeaderMap, StatusCode};
use axum::response::IntoResponse;
use axum::routing::post;
use serde_json::{Value, json};

pub const TEST_TOKEN: &str = "token-uji-integrasi";

#[derive(Clone, Debug, Default)]
pub struct MockNote {
    pub content: String,
    pub tags: Vec<String>,
    pub updated_at: String,
}

#[derive(Default)]
pub struct MockStateInner {
    pub notes: BTreeMap<String, MockNote>,
    pub session_id: Option<String>,
    pub fail_next_post: usize,
    pub expire_session_once: usize,
    pub auth_fail: bool,
    pub require_session: bool,
}

pub type MockState = Arc<Mutex<MockStateInner>>;

pub struct MockServer {
    pub url: String,
    pub state: MockState,
}

impl MockServer {
    pub async fn start() -> Self {
        let state: MockState = Arc::new(Mutex::new(MockStateInner::default()));
        let app = Router::new()
            .route("/mcp", post(handle_post).delete(handle_delete).get(handle_get))
            .with_state(state.clone());
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0")
            .await
            .expect("bind mock server");
        let addr = listener.local_addr().expect("alamat mock server");
        tokio::spawn(async move {
            let _ = axum::serve(listener, app).await;
        });
        Self {
            url: format!("http://{addr}/mcp"),
            state,
        }
    }

    pub fn set_note(&self, title: &str, content: &str, tags: &[&str]) {
        let mut state = self.state.lock().unwrap();
        state.notes.insert(
            title.to_string(),
            MockNote {
                content: content.to_string(),
                tags: tags.iter().map(|t| t.to_string()).collect(),
                updated_at: "2026-12-01T00:00:00Z".to_string(),
            },
        );
    }
}

async fn handle_get() -> impl IntoResponse {
    StatusCode::METHOD_NOT_ALLOWED
}

async fn handle_delete(State(state): State<MockState>) -> impl IntoResponse {
    state.lock().unwrap().session_id = None;
    StatusCode::OK
}

async fn handle_post(State(state): State<MockState>, headers: HeaderMap, body: String) -> impl IntoResponse {
    let auth = headers
        .get("authorization")
        .and_then(|v| v.to_str().ok())
        .unwrap_or_default();
    {
        let mut inner = state.lock().unwrap();
        if inner.auth_fail {
            return jsonrpc_status(StatusCode::UNAUTHORIZED, "akses ditolak");
        }
        if auth != format!("Bearer {TEST_TOKEN}") {
            return jsonrpc_status(StatusCode::UNAUTHORIZED, "token tidak valid");
        }
        if inner.fail_next_post > 0 {
            inner.fail_next_post -= 1;
            return jsonrpc_status(StatusCode::INTERNAL_SERVER_ERROR, "kesalahan server sementara");
        }
        if inner.expire_session_once > 0 {
            inner.expire_session_once -= 1;
            return jsonrpc_status(StatusCode::NOT_FOUND, "sesi kedaluwarsa");
        }
    }

    let message: Value = match serde_json::from_str(&body) {
        Ok(value) => value,
        Err(_) => return jsonrpc_status(StatusCode::BAD_REQUEST, "body bukan JSON"),
    };
    let method = message
        .get("method")
        .and_then(Value::as_str)
        .unwrap_or_default()
        .to_string();

    if method.starts_with("notifications/") {
        return StatusCode::ACCEPTED.into_response();
    }

    let id = message.get("id").cloned().unwrap_or(Value::Null);
    let mut inner = state.lock().unwrap();

    match method.as_str() {
        "initialize" => {
            let session = uuid::Uuid::new_v4().to_string();
            inner.session_id = Some(session.clone());
            let result = json!({
                "protocolVersion": "2025-06-18",
                "capabilities": { "tools": { "listChanged": false } },
                "serverInfo": { "name": "byva-brain-mock", "version": "0.1.0" },
            });
            let mut response = axum::Json(jsonrpc_result(id, result)).into_response();
            if let Ok(value) = session.parse() {
                response.headers_mut().insert("mcp-session-id", value);
            }
            return response;
        }
        "tools/list" => {
            let tools: Vec<Value> = [
                "list_notes", "read_note", "write_note", "append_note",
                "delete_note", "search_notes", "list_tags", "get_backlinks",
            ]
            .iter()
            .map(|name| {
                json!({
                    "name": name,
                    "inputSchema": { "type": "object" },
                })
            })
            .collect();
            jsonrpc_ok(id, json!({ "tools": tools }))
        }
        "tools/call" => {
            let params = message.get("params").cloned().unwrap_or(json!({}));
            let tool = params.get("name").and_then(Value::as_str).unwrap_or_default().to_string();
            let arguments = params.get("arguments").cloned().unwrap_or(json!({}));
            match run_tool(&mut inner, &tool, &arguments) {
                Ok(result) => jsonrpc_ok(
                    id,
                    json!({
                        "content": [{ "type": "text", "text": result.to_string() }],
                        "isError": false,
                    }),
                ),
                Err(message) => jsonrpc_ok(
                    id,
                    json!({
                        "content": [{ "type": "text", "text": message }],
                        "isError": true,
                    }),
                ),
            }
        }
        _ => jsonrpc_status(StatusCode::NOT_FOUND, "method tidak dikenal"),
    }
}

fn run_tool(inner: &mut MockStateInner, tool: &str, args: &Value) -> Result<Value, String> {
    let arg = |name: &str| args.get(name).and_then(Value::as_str).unwrap_or_default();
    match tool {
        "write_note" => {
            let title = arg("title").to_string();
            if title.is_empty() {
                return Err("judul tidak boleh kosong".into());
            }
            let tags = args
                .get("tags")
                .and_then(Value::as_array)
                .map(|items| {
                    items
                        .iter()
                        .filter_map(Value::as_str)
                        .map(str::to_string)
                        .collect()
                })
                .unwrap_or_default();
            inner.notes.insert(
                title.clone(),
                MockNote {
                    content: arg("content").to_string(),
                    tags,
                    updated_at: "2026-12-01T00:00:00Z".to_string(),
                },
            );
            Ok(json!({ "written": title }))
        }
        "append_note" => {
            let title = arg("title").to_string();
            let note = inner
                .notes
                .get_mut(&title)
                .ok_or_else(|| format!("catatan '{title}' tidak ditemukan"))?;
            note.content.push('\n');
            note.content.push_str(arg("content"));
            Ok(json!({ "appended": title }))
        }
        "read_note" => {
            let title = arg("title");
            let note = inner
                .notes
                .get(title)
                .ok_or_else(|| format!("catatan '{title}' tidak ditemukan"))?;
            Ok(json!({
                "title": title,
                "content": note.content,
                "tags": note.tags,
                "links": [],
                "backlinks": [],
                "updated_at": note.updated_at,
            }))
        }
        "delete_note" => {
            let title = arg("title").to_string();
            if inner.notes.remove(&title).is_some() {
                Ok(json!({ "deleted": true }))
            } else {
                Err(format!("catatan '{title}' tidak ditemukan"))
            }
        }
        "list_notes" => {
            let filter = args.get("tag").and_then(Value::as_str);
            let items: Vec<Value> = inner
                .notes
                .iter()
                .filter(|(_, note)| filter.is_none_or(|tag| note.tags.iter().any(|t| t == tag)))
                .map(|(title, note)| {
                    json!({
                        "title": title,
                        "tags": note.tags,
                        "updated_at": note.updated_at,
                    })
                })
                .collect();
            Ok(Value::Array(items))
        }
        "search_notes" => {
            let query = arg("query").to_lowercase();
            let items: Vec<Value> = inner
                .notes
                .iter()
                .filter(|(_, note)| note.content.to_lowercase().contains(&query))
                .map(|(title, note)| {
                    json!({ "title": title, "snippet": note.content })
                })
                .collect();
            Ok(Value::Array(items))
        }
        "list_tags" => {
            let mut counts: BTreeMap<String, u64> = BTreeMap::new();
            for note in inner.notes.values() {
                for tag in &note.tags {
                    *counts.entry(tag.clone()).or_insert(0) += 1;
                }
            }
            Ok(Value::Array(
                counts
                    .into_iter()
                    .map(|(tag, count)| json!([tag, count]))
                    .collect(),
            ))
        }
        "get_backlinks" => {
            let title = arg("title").to_string();
            let needle = format!("[[{title}]]");
            let items: Vec<String> = inner
                .notes
                .iter()
                .filter(|(_, note)| note.content.contains(&needle))
                .map(|(title, _)| title.clone())
                .collect();
            Ok(Value::Array(items.into_iter().map(Value::String).collect()))
        }
        other => Err(format!("tool '{other}' tidak dikenal")),
    }
}

fn jsonrpc_result(id: Value, result: Value) -> Value {
    json!({ "jsonrpc": "2.0", "id": id, "result": result })
}

fn jsonrpc_ok(id: Value, result: Value) -> axum::response::Response {
    axum::Json(jsonrpc_result(id, result)).into_response()
}

fn jsonrpc_status(status: StatusCode, message: &str) -> axum::response::Response {
    (status, message.to_string()).into_response()
}

trait IntoResponseOwned {
    fn into_response_owned(self) -> axum::response::Response;
}

impl<T: IntoResponse> IntoResponseOwned for T {
    fn into_response_owned(self) -> axum::response::Response {
        self.into_response()
    }
}

pub fn test_config(url: &str) -> byva_compute_agent::config::Config {
    byva_compute_agent::config::Config {
        byva_mcp_url: url.to_string(),
        byva_token: TEST_TOKEN.to_string(),
        agent_id: byva_compute_agent::identity::AgentId::new("agent-1").unwrap(),
        peer_agent_id: None,
        request_timeout: Duration::from_secs(10),
        poll_interval: Duration::from_millis(20),
        max_retries: 4,
        retry_base_delay: Duration::from_millis(10),
        retry_max_delay: Duration::from_millis(100),
        health_bind_addr: "127.0.0.1:0".parse().unwrap(),
        train_runner_cmd: None,
        train_workdir: "/tmp/byva-uji-jobs".into(),
        max_jobs: 2,
        heartbeat_timeout: Duration::from_secs(120),
        progress_interval: Duration::from_millis(50),
    }
}
