use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use uuid::Uuid;

use crate::client::BrainClient;
use crate::error::{Error, Result};
use crate::identity::AgentId;
use crate::messaging::TAG_APP;

pub const TAG_TASK: &str = "tugas";

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum TaskKind {
    Echo,
    Ping,
    Sum,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TaskStatus {
    Assigned,
    InProgress,
    Completed,
    Failed,
}

impl TaskStatus {
    pub fn tag(&self) -> String {
        format!(
            "status-{}",
            match self {
                TaskStatus::Assigned => "assigned",
                TaskStatus::InProgress => "in_progress",
                TaskStatus::Completed => "completed",
                TaskStatus::Failed => "failed",
            }
        )
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TaskResult {
    pub ok: bool,
    pub message: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub data: Option<Value>,
}

impl TaskResult {
    pub fn ok(message: impl Into<String>, data: Option<Value>) -> Self {
        Self {
            ok: true,
            message: message.into(),
            data,
        }
    }

    pub fn failed(message: impl Into<String>) -> Self {
        Self {
            ok: false,
            message: message.into(),
            data: None,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Task {
    pub version: u32,
    pub id: Uuid,
    pub title: String,
    pub kind: TaskKind,
    #[serde(default)]
    pub payload: Value,
    pub status: TaskStatus,
    pub assigned_by: AgentId,
    pub assigned_to: AgentId,
    pub created_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub result: Option<TaskResult>,
}

impl Task {
    pub fn new(
        title: impl Into<String>,
        kind: TaskKind,
        payload: Value,
        assigned_by: AgentId,
        assigned_to: AgentId,
    ) -> Self {
        let now = Utc::now();
        Self {
            version: 1,
            id: Uuid::new_v4(),
            title: title.into(),
            kind,
            payload,
            status: TaskStatus::Assigned,
            assigned_by,
            assigned_to,
            created_at: now,
            updated_at: now,
            result: None,
        }
    }

    pub fn note_title(&self) -> String {
        format!("Tugas/{}", self.id)
    }

    pub fn to_note_content(&self) -> String {
        serde_json::to_string_pretty(self).expect("tugas selalu bisa diserialisasi")
    }

    pub fn to_tags(&self) -> Vec<String> {
        vec![
            TAG_APP.to_string(),
            TAG_TASK.to_string(),
            format!("to-{}", self.assigned_to),
            format!("from-{}", self.assigned_by),
            self.status.tag(),
        ]
    }

    pub fn parse(raw: &str) -> Result<Self> {
        let task: Task = serde_json::from_str(raw)
            .map_err(|e| Error::Parse(format!("envelope tugas tidak valid: {e}")))?;
        if task.version != 1 {
            return Err(Error::Parse(format!(
                "versi tugas {} tidak didukung",
                task.version
            )));
        }
        Ok(task)
    }

    pub fn set_status(&mut self, status: TaskStatus) {
        self.status = status;
        self.updated_at = Utc::now();
    }

    pub fn finish(&mut self, result: TaskResult) {
        self.set_status(if result.ok {
            TaskStatus::Completed
        } else {
            TaskStatus::Failed
        });
        self.result = Some(result);
    }

    pub fn execute(&self) -> TaskResult {
        match self.kind {
            TaskKind::Echo => {
                let text = self
                    .payload
                    .get("text")
                    .and_then(Value::as_str)
                    .unwrap_or_default()
                    .to_string();
                TaskResult::ok(
                    "tugas echo selesai",
                    Some(Value::String(text)),
                )
            }
            TaskKind::Ping => TaskResult::ok(
                "pong",
                Some(serde_json::json!({
                    "agent": self.assigned_to,
                    "at": Utc::now().to_rfc3339(),
                })),
            ),
            TaskKind::Sum => {
                let (Some(a), Some(b)) = (
                    self.payload.get("a").and_then(Value::as_f64),
                    self.payload.get("b").and_then(Value::as_f64),
                ) else {
                    return TaskResult::failed("payload sum membutuhkan angka 'a' dan 'b'");
                };
                TaskResult::ok("penjumlahan selesai", Some(serde_json::json!(a + b)))
            }
        }
    }
}

pub fn note_title_for_task(id: Uuid) -> String {
    format!("Tugas/{id}")
}

pub async fn assign_task(client: &BrainClient, task: &Task) -> Result<Uuid> {
    client
        .write_note(&task.note_title(), &task.to_note_content(), &task.to_tags())
        .await?;
    tracing::info!(
        "tugas {} ({:?}) didelegasikan: {} -> {}",
        task.id,
        task.kind,
        task.assigned_by,
        task.assigned_to
    );
    Ok(task.id)
}

pub async fn update_task(client: &BrainClient, task: &Task) -> Result<()> {
    client
        .write_note(&task.note_title(), &task.to_note_content(), &task.to_tags())
        .await
}

pub async fn fetch_tasks(
    client: &BrainClient,
    for_agent: Option<&AgentId>,
    status: Option<TaskStatus>,
) -> Result<Vec<Task>> {
    let mut tasks = Vec::new();
    if let Some(agent) = for_agent {
        let tag = format!("to-{agent}");
        for summary in client.list_notes(Some(&tag)).await? {
            if let Some(task) = try_read_task(client, &summary.title).await? {
                tasks.push(task);
            }
        }
    } else {
        for summary in client.list_notes(Some(TAG_TASK)).await? {
            if let Some(task) = try_read_task(client, &summary.title).await? {
                tasks.push(task);
            }
        }
    }
    if let Some(status) = status {
        tasks.retain(|task| task.status == status);
    }
    tasks.sort_by(|a, b| b.created_at.cmp(&a.created_at));
    Ok(tasks)
}

async fn try_read_task(client: &BrainClient, title: &str) -> Result<Option<Task>> {
    let note = match client.read_note(title).await {
        Ok(note) => note,
        Err(e) => {
            tracing::warn!("gagal membaca catatan tugas '{title}': {e}");
            return Ok(None);
        }
    };
    if !note.tags.iter().any(|tag| tag == TAG_TASK) {
        return Ok(None);
    }
    match Task::parse(&note.content) {
        Ok(task) => Ok(Some(task)),
        Err(e) => {
            tracing::warn!("catatan tugas '{title}' tidak valid: {e}");
            Ok(None)
        }
    }
}

pub async fn get_task(client: &BrainClient, id: Uuid) -> Result<Task> {
    let title = note_title_for_task(id);
    let note = client
        .read_note(&title)
        .await
        .map_err(|e| match e {
            Error::Tool { .. } => Error::TaskNotFound { id: id.to_string() },
            other => other,
        })?;
    Task::parse(&note.content)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TaskRunSummary {
    pub processed: u32,
    pub completed: u32,
    pub failed: u32,
}

pub async fn process_assigned_tasks(client: &BrainClient, agent: &AgentId) -> Result<TaskRunSummary> {
    let status_filter = Some(TaskStatus::Assigned);
    let tasks = fetch_tasks(client, Some(agent), status_filter).await?;
    let mut summary = TaskRunSummary {
        processed: 0,
        completed: 0,
        failed: 0,
    };
    for mut task in tasks {
        tracing::info!(
            "mengeksekusi tugas {} ({:?}) dari {}",
            task.id,
            task.kind,
            task.assigned_by
        );
        task.set_status(TaskStatus::InProgress);
        if let Err(e) = update_task(client, &task).await {
            tracing::warn!("gagal menyimpan status in_progress untuk {}: {e}", task.id);
        }
        let result = task.execute();
        task.finish(result);
        match update_task(client, &task).await {
            Ok(()) => {
                summary.processed += 1;
                if task.status == TaskStatus::Completed {
                    summary.completed += 1;
                } else {
                    summary.failed += 1;
                }
            }
            Err(e) => {
                summary.failed += 1;
                tracing::error!("gagal melaporkan hasil tugas {}: {e}", task.id);
            }
        }
    }
    Ok(summary)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn task(kind: TaskKind, payload: Value) -> Task {
        Task::new(
            "tugas uji",
            kind,
            payload,
            AgentId::new("agent-1").unwrap(),
            AgentId::new("agent-2").unwrap(),
        )
    }

    #[test]
    fn putar_balik_tugas() {
        let tugas = task(TaskKind::Sum, json!({"a": 2, "b": 40}));
        let raw = tugas.to_note_content();
        let parsed = Task::parse(&raw).unwrap();
        assert_eq!(parsed.id, tugas.id);
        assert_eq!(parsed.kind, TaskKind::Sum);
        assert_eq!(parsed.status, TaskStatus::Assigned);
    }

    #[test]
    fn eksekusi_echo_ping_sum() {
        let hasil = task(TaskKind::Echo, json!({"text": "halo"})).execute();
        assert!(hasil.ok);
        assert_eq!(hasil.data, Some(json!("halo")));

        let hasil = task(TaskKind::Ping, json!({})).execute();
        assert!(hasil.ok);
        assert_eq!(hasil.message, "pong");

        let hasil = task(TaskKind::Sum, json!({"a": 2, "b": 40})).execute();
        assert!(hasil.ok);
        assert_eq!(hasil.data, Some(json!(42.0)));
    }

    #[test]
    fn sum_tanpa_payload_gagal() {
        let hasil = task(TaskKind::Sum, json!({})).execute();
        assert!(!hasil.ok);
    }

    #[test]
    fn status_selesai_mengikuti_hasil() {
        let mut tugas = task(TaskKind::Ping, json!({}));
        tugas.finish(TaskResult::ok("berhasil", None));
        assert_eq!(tugas.status, TaskStatus::Completed);
        tugas.finish(TaskResult::failed("gagal"));
        assert_eq!(tugas.status, TaskStatus::Failed);
        assert!(tugas.to_tags().contains(&"status-failed".to_string()));
    }

    #[test]
    fn tag_status_in_progress() {
        let mut tugas = task(TaskKind::Ping, json!({}));
        tugas.set_status(TaskStatus::InProgress);
        assert!(tugas.to_tags().contains(&"status-in_progress".to_string()));
    }
}
