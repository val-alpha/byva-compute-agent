use std::net::SocketAddr;
use std::sync::Mutex;

use axum::extract::State;
use axum::routing::get;
use axum::{Json, Router};
use chrono::{DateTime, Utc};
use serde::Serialize;

#[derive(Debug, Clone, Serialize)]
pub struct HealthSnapshot {
    pub status: &'static str,
    pub agent: Option<String>,
    pub connected: bool,
    pub last_success_at: Option<String>,
    pub last_error: Option<String>,
    pub last_error_at: Option<String>,
}

#[derive(Debug, Default)]
struct HealthInner {
    last_success: Option<DateTime<Utc>>,
    last_error: Option<(String, DateTime<Utc>)>,
}

#[derive(Debug, Default)]
pub struct HealthState {
    inner: Mutex<HealthInner>,
}

impl HealthState {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn record_success(&self) {
        let mut inner = self.inner.lock().expect("lock health");
        inner.last_success = Some(Utc::now());
    }

    pub fn record_failure(&self, message: impl Into<String>) {
        let mut inner = self.inner.lock().expect("lock health");
        inner.last_error = Some((message.into(), Utc::now()));
    }

    pub fn record_connection(&self, connected: bool) {
        if connected {
            self.record_success();
        } else {
            self.record_failure("koneksi terputus".to_string());
        }
    }

    pub fn snapshot(&self, agent: Option<&crate::identity::AgentId>, connected: bool) -> HealthSnapshot {
        let inner = self.inner.lock().expect("lock health");
        let (status, connected) = match (&inner.last_error, connected) {
            (None, true) => ("ok", true),
            (Some(_), true) => ("degraded", true),
            (Some(_), false) => ("error", false),
            (None, false) => ("starting", false),
        };
        HealthSnapshot {
            status,
            agent: agent.map(|a| a.to_string()),
            connected,
            last_success_at: inner.last_success.map(|t| t.to_rfc3339()),
            last_error: inner.last_error.as_ref().map(|(m, _)| m.clone()),
            last_error_at: inner.last_error.as_ref().map(|(_, t)| t.to_rfc3339()),
        }
    }
}

pub async fn spawn_health_server(
    state: std::sync::Arc<HealthState>,
    agent: Option<crate::identity::AgentId>,
    connected: std::sync::Arc<std::sync::atomic::AtomicBool>,
    addr: SocketAddr,
) -> std::io::Result<()> {
    let app = Router::new()
        .route("/health", get(health_handler))
        .with_state(HealthApp { state, agent, connected });
    let listener = tokio::net::TcpListener::bind(addr).await?;
    tracing::info!("endpoint kesehatan berjalan di http://{addr}/health");
    tokio::spawn(async move {
        if let Err(e) = axum::serve(listener, app).await {
            tracing::error!("server kesehatan berhenti: {e}");
        }
    });
    Ok(())
}

#[derive(Clone)]
struct HealthApp {
    state: std::sync::Arc<HealthState>,
    agent: Option<crate::identity::AgentId>,
    connected: std::sync::Arc<std::sync::atomic::AtomicBool>,
}

async fn health_handler(
    State(app): State<HealthApp>,
) -> Json<HealthSnapshot> {
    let connected = app
        .connected
        .load(std::sync::atomic::Ordering::Relaxed);
    Json(app.state.snapshot(app.agent.as_ref(), connected))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn status_mengikuti_koneksi_dan_error() {
        let state = HealthState::new();
        assert_eq!(state.snapshot(None, false).status, "starting");
        state.record_success();
        assert_eq!(state.snapshot(None, true).status, "ok");
        state.record_failure("server mati");
        assert_eq!(state.snapshot(None, true).status, "degraded");
        assert_eq!(
            state.snapshot(None, true).last_error.as_deref(),
            Some("server mati")
        );
    }
}
