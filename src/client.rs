use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use rmcp::model::{
    CallToolRequestParams, CallToolResult, ClientCapabilities, ClientConfig, Implementation,
};
use rmcp::service::{RoleClient, RunningService, ServiceExt};
use rmcp::transport::streamable_http_client::{
    StreamableHttpClientTransport, StreamableHttpClientTransportConfig,
};
use serde_json::{Map, Value};

pub type JsonObject = Map<String, Value>;
use tokio::sync::Mutex;
use uuid::Uuid;

use crate::config::Config;
use crate::error::{Error, Result};
use crate::health::HealthState;

type ClientService = RunningService<RoleClient, ClientConfig>;

#[derive(Debug, Clone)]
pub struct NoteSummary {
    pub title: String,
    pub tags: Vec<String>,
    pub updated_at: Option<String>,
}

#[derive(Debug, Clone)]
pub struct Note {
    pub title: String,
    pub content: String,
    pub tags: Vec<String>,
    pub links: Vec<String>,
    pub backlinks: Vec<String>,
    pub updated_at: Option<String>,
}

#[derive(Debug, Clone)]
pub struct SearchHit {
    pub title: String,
    pub snippet: Option<String>,
}

#[derive(Debug, Clone)]
pub struct CheckReport {
    pub server_name: Option<String>,
    pub server_version: Option<String>,
    pub protocol_version: Option<String>,
    pub tools: Vec<String>,
}

pub struct BrainClient {
    config: Config,
    health: Arc<HealthState>,
    connected_flag: Arc<AtomicBool>,
    service: Mutex<Option<ClientService>>,
}

impl BrainClient {
    pub fn new(config: Config, health: Arc<HealthState>) -> Self {
        Self {
            config,
            health,
            connected_flag: Arc::new(AtomicBool::new(false)),
            service: Mutex::new(None),
        }
    }

    pub fn health(&self) -> Arc<HealthState> {
        self.health.clone()
    }

    pub fn connected(&self) -> bool {
        self.connected_flag.load(Ordering::Relaxed)
    }

    pub fn config(&self) -> &Config {
        &self.config
    }

    pub async fn connect(&self) -> Result<()> {
        let http = reqwest::Client::builder()
            .timeout(self.config.request_timeout)
            .user_agent(concat!("byva-compute-agent/", env!("CARGO_PKG_VERSION")))
            .build()
            .map_err(|e| Error::Mcp(format!("gagal membuat HTTP client: {e}")))?;

        let transport_config = StreamableHttpClientTransportConfig::with_uri(
            self.config.byva_mcp_url.clone(),
        )
        .auth_header(self.config.byva_token.clone())
        .reinit_on_expired_session(true)
        .control_request_timeout(self.config.request_timeout);

        let transport = StreamableHttpClientTransport::with_client(http, transport_config);
        let client_config = ClientConfig::new(
            ClientCapabilities::default(),
            Implementation::new("byva-compute-agent", env!("CARGO_PKG_VERSION")),
        );

        let service = client_config
            .serve(transport)
            .await
            .map_err(|e| Error::Mcp(format!("handshake MCP gagal: {e}")))?;

        tracing::info!(
            "terhubung ke MCP Byva-Brain di {} sebagai {}",
            self.config.byva_mcp_url,
            self.config.agent_id
        );
        *self.service.lock().await = Some(service);
        self.connected_flag.store(true, Ordering::Relaxed);
        Ok(())
    }

    pub async fn disconnect(&self) {
        let service = self.service.lock().await.take();
        if let Some(service) = service {
            if let Err(e) = service.cancel().await {
                tracing::warn!("gagal menutup sesi MCP dengan bersih: {e}");
            }
        }
        self.connected_flag.store(false, Ordering::Relaxed);
    }

    async fn call_tool(&self, tool: &str, arguments: Option<JsonObject>) -> Result<Value> {
        let mut attempts = 0u32;
        let mut delay = self.config.retry_base_delay;
        loop {
            attempts += 1;
            let result = self.call_tool_once(tool, arguments.clone()).await;
            match result {
                Ok(value) => {
                    self.health.record_success();
                    return Ok(value);
                }
                Err(e) if e.is_retryable() && attempts <= self.config.max_retries => {
                    self.health.record_failure(format!("{tool}: {e}"));
                    tracing::warn!(
                        "panggilan {tool} gagal (percobaan {attempts}/{}): {e}; ulangi dalam {:?}",
                        self.config.max_retries,
                        delay
                    );
                    tokio::time::sleep(delay).await;
                    delay = (delay * 2).min(self.config.retry_max_delay);
                }
                Err(e) => {
                    self.health.record_failure(format!("{tool}: {e}"));
                    if attempts > 1 {
                        return Err(Error::Transient {
                            attempts,
                            last_error: e.to_string(),
                        });
                    }
                    return Err(e);
                }
            }
        }
    }

    async fn call_tool_once(&self, tool: &str, arguments: Option<JsonObject>) -> Result<Value> {
        let guard = self.service.lock().await;
        let service = match guard.as_ref() {
            Some(service) => service,
            None => {
                drop(guard);
                self.connect().await?;
                return Box::pin(self.call_tool_once(tool, arguments)).await;
            }
        };

        let tool_name: std::borrow::Cow<'static, str> = tool.to_string().into();
        let mut params = CallToolRequestParams::new(tool_name);
        if let Some(arguments) = arguments {
            params = params.with_arguments(arguments);
        }
        let result = match tokio::time::timeout(
            self.config.request_timeout * 2,
            service.call_tool(params),
        )
        .await
        {
            Ok(Ok(result)) => result,
            Ok(Err(e)) => {
                drop(guard);
                self.drop_broken_service().await;
                return Err(Error::Mcp(format!("panggilan tool '{tool}' gagal: {e}")));
            }
            Err(_) => {
                drop(guard);
                self.drop_broken_service().await;
                return Err(Error::Timeout(format!(
                    "panggilan tool '{tool}' melebihi batas waktu"
                )));
            }
        };
        parse_tool_result(tool, &result)
    }

    async fn drop_broken_service(&self) {
        let mut guard = self.service.lock().await;
        if let Some(service) = guard.take() {
            if let Err(e) = service.cancel().await {
                tracing::debug!("penutupan sesi MCP: {e}");
            }
        }
        self.connected_flag.store(false, Ordering::Relaxed);
    }

    pub async fn check(&self) -> Result<CheckReport> {
        let mut attempts = 0u32;
        let mut delay = self.config.retry_base_delay;
        loop {
            match self.connect().await {
                Ok(()) => break,
                Err(e) if e.is_retryable() && attempts < self.config.max_retries => {
                    attempts += 1;
                    tracing::warn!(
                        "koneksi gagal (percobaan {attempts}/{}): {e}; ulangi dalam {:?}",
                        self.config.max_retries,
                        delay
                    );
                    tokio::time::sleep(delay).await;
                    delay = (delay * 2).min(self.config.retry_max_delay);
                }
                Err(e) => return Err(e),
            }
        }
        let guard = self.service.lock().await;
        let service = guard
            .as_ref()
            .ok_or_else(|| Error::Mcp("layanan tidak tersedia".into()))?;
        let peer = service.peer_info();
        let info = peer.as_ref();
        let tools = service.list_tools(Default::default()).await.map_err(|e| {
            Error::Mcp(format!("gagal mengambil daftar tool: {e}"))
        })?;
        let server_info = info.and_then(|i| i.server_info.clone());
        Ok(CheckReport {
            server_name: server_info.as_ref().map(|s| s.name.clone()),
            server_version: server_info.as_ref().map(|s| s.version.clone()),
            protocol_version: info.map(|i| i.protocol_version.to_string()),
            tools: tools.tools.iter().map(|t| t.name.to_string()).collect(),
        })
    }

    pub async fn list_notes(&self, tag: Option<&str>) -> Result<Vec<NoteSummary>> {
        let mut args = JsonObject::new();
        if let Some(tag) = tag {
            args.insert("tag".into(), Value::String(tag.to_string()));
        }
        let value = self.call_tool("list_notes", Some(args)).await?;
        let items = value
            .as_array()
            .cloned()
            .unwrap_or_default();
        Ok(items
            .into_iter()
            .filter_map(|item| {
                Some(NoteSummary {
                    title: item.get("title")?.as_str()?.to_string(),
                    tags: string_list(item.get("tags")),
                    updated_at: item
                        .get("updated_at")
                        .and_then(Value::as_str)
                        .map(str::to_string),
                })
            })
            .collect())
    }

    pub async fn read_note(&self, title: &str) -> Result<Note> {
        let mut args = JsonObject::new();
        args.insert("title".into(), Value::String(title.to_string()));
        let value = self.call_tool("read_note", Some(args)).await?;
        let title_value = value
            .get("title")
            .and_then(Value::as_str)
            .unwrap_or(title)
            .to_string();
        Ok(Note {
            title: title_value,
            content: value
                .get("content")
                .and_then(Value::as_str)
                .unwrap_or_default()
                .to_string(),
            tags: string_list(value.get("tags")),
            links: string_list(value.get("links")),
            backlinks: string_list(value.get("backlinks")),
            updated_at: value
                .get("updated_at")
                .and_then(Value::as_str)
                .map(str::to_string),
        })
    }

    pub async fn write_note(&self, title: &str, content: &str, tags: &[String]) -> Result<()> {
        let mut args = JsonObject::new();
        args.insert("title".into(), Value::String(title.to_string()));
        args.insert("content".into(), Value::String(content.to_string()));
        if !tags.is_empty() {
            args.insert(
                "tags".into(),
                Value::Array(tags.iter().map(|t| Value::String(t.clone())).collect()),
            );
        }
        self.call_tool("write_note", Some(args))
            .await
            .map(|_| ())
    }

    pub async fn append_note(&self, title: &str, content: &str) -> Result<()> {
        let mut args = JsonObject::new();
        args.insert("title".into(), Value::String(title.to_string()));
        args.insert("content".into(), Value::String(content.to_string()));
        self.call_tool("append_note", Some(args))
            .await
            .map(|_| ())
    }

    pub async fn delete_note(&self, title: &str) -> Result<bool> {
        let mut args = JsonObject::new();
        args.insert("title".into(), Value::String(title.to_string()));
        match self.call_tool("delete_note", Some(args)).await {
            Ok(_) => Ok(true),
            Err(Error::Tool { message, .. })
                if message.contains("tidak ditemukan")
                    || message.contains("not found")
                    || message.contains("not_found") =>
            {
                Ok(false)
            }
            Err(e) => Err(e),
        }
    }

    pub async fn search_notes(&self, query: &str, limit: Option<u64>) -> Result<Vec<SearchHit>> {
        let mut args = JsonObject::new();
        args.insert("query".into(), Value::String(query.to_string()));
        if let Some(limit) = limit {
            args.insert("limit".into(), Value::from(limit));
        }
        let value = self.call_tool("search_notes", Some(args)).await?;
        let items = value.as_array().cloned().unwrap_or_default();
        Ok(items
            .into_iter()
            .filter_map(|item| {
                Some(SearchHit {
                    title: item.get("title")?.as_str()?.to_string(),
                    snippet: item
                        .get("snippet")
                        .or_else(|| item.get("content"))
                        .and_then(Value::as_str)
                        .map(str::to_string),
                })
            })
            .collect())
    }

    pub async fn list_tags(&self) -> Result<Vec<(String, u64)>> {
        let value = self.call_tool("list_tags", None).await?;
        let items = value.as_array().cloned().unwrap_or_default();
        Ok(items
            .into_iter()
            .filter_map(|item| {
                if let Some(pair) = item.as_array() {
                    let name = pair.first()?.as_str()?.to_string();
                    let count = pair.get(1).and_then(Value::as_u64).unwrap_or(0);
                    Some((name, count))
                } else {
                    let name = item.get("tag")?.as_str()?.to_string();
                    let count = item.get("count").and_then(Value::as_u64).unwrap_or(0);
                    Some((name, count))
                }
            })
            .collect())
    }

    pub async fn get_backlinks(&self, title: &str) -> Result<Vec<String>> {
        let mut args = JsonObject::new();
        args.insert("title".into(), Value::String(title.to_string()));
        let value = self.call_tool("get_backlinks", Some(args)).await?;
        let items = value.as_array().cloned().unwrap_or_default();
        Ok(items
            .into_iter()
            .filter_map(|item| {
                if let Some(text) = item.as_str() {
                    Some(text.to_string())
                } else {
                    item.get("title")?.as_str().map(str::to_string)
                }
            })
            .collect())
    }
}

fn string_list(value: Option<&Value>) -> Vec<String> {
    value
        .and_then(Value::as_array)
        .map(|items| {
            items
                .iter()
                .filter_map(|v| v.as_str().map(str::to_string))
                .collect()
        })
        .unwrap_or_default()
}

fn parse_tool_result(tool: &str, result: &CallToolResult) -> Result<Value> {
    if let Some(true) = result.is_error {
        let message = result
            .content
            .iter()
            .find_map(|block| block.as_text().map(|t| t.text.clone()))
            .unwrap_or_else(|| "alasan tidak diketahui".into());
        return Err(Error::Tool {
            tool: tool.to_string(),
            message,
        });
    }
    if let Some(structured) = &result.structured_content {
        return Ok(structured.clone());
    }
    for block in &result.content {
        if let Some(text) = block.as_text() {
            return Ok(serde_json::from_str::<Value>(&text.text).unwrap_or_else(|_| {
                Value::String(text.text.clone())
            }));
        }
    }
    Ok(Value::Null)
}

pub fn new_id() -> Uuid {
    Uuid::new_v4()
}

#[cfg(test)]
mod tests {
    use super::*;
    use rmcp::model::ContentBlock;
    use std::time::Duration;
    use crate::config::Config;
    use crate::identity::AgentId;
        fn test_config() -> Config {
        Config {
            byva_mcp_url: "http://127.0.0.1:1/mcp".into(),
            byva_token: "t".into(),
            agent_id: AgentId::new("agent-1").unwrap(),
            peer_agent_id: None,
            request_timeout: Duration::from_millis(200),
            poll_interval: Duration::from_millis(10),
            max_retries: 1,
            retry_base_delay: Duration::from_millis(1),
            retry_max_delay: Duration::from_millis(5),
            health_bind_addr: "127.0.0.1:0".parse().unwrap(),
            train_runner_cmd: None,
            train_workdir: "/tmp/byva-uji-jobs".into(),
            max_jobs: 1,
            heartbeat_timeout: Duration::from_secs(120),
            progress_interval: Duration::from_millis(50),
        }
    }

    #[tokio::test]
    async fn panggilan_ke_server_mati_menghasilkan_transient_setelah_retry() {
        let client = BrainClient::new(test_config(), Arc::new(HealthState::new()));
        let start = std::time::Instant::now();
        let err = client.list_notes(None).await.unwrap_err();
        assert!(matches!(err, Error::Transient { .. }), "dapat: {err:?}");
        assert!(start.elapsed() >= Duration::from_millis(2));
        assert!(!client.connected());
    }

    #[test]
    fn parse_hasil_tool_dengan_is_error() {
        let result = CallToolResult::error(vec![ContentBlock::text("catatan hilang")]);
        let err = parse_tool_result("read_note", &result).unwrap_err();
        assert!(matches!(err, Error::Tool { message, .. } if message == "catatan hilang"));
    }

    #[test]
    fn parse_hasil_tool_teks_json() {
        let result = CallToolResult::success(vec![ContentBlock::text(r#"[{"title":"A"}]"#)]);
        let value = parse_tool_result("list_notes", &result).unwrap();
        assert_eq!(value[0]["title"], "A");
    }

    #[test]
    fn parse_hasil_teks_kosong_menghasilkan_null() {
        let result = CallToolResult::success(vec![]);
        let value = parse_tool_result("write_note", &result).unwrap();
        assert_eq!(value, Value::Null);
    }
}
