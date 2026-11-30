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
    #[serde(rename = "train-shard")]
    TrainShard,
}

/// Payload tipe tugas `train-shard`: parameter terkontrol untuk menjalankan
/// satu shard job training di node pelaksana. Perintahnya sendiri dikonfigurasi
/// lokal di node (TRAIN_RUNNER_CMD) sehingga brain tidak bisa menjalankan
/// perintah arbitrer.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct TrainShardPayload {
    pub shard_id: u32,
    pub shards_total: u32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub dataset: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub output: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cores: Option<u32>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub args: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub group_id: Option<String>,
}

impl TrainShardPayload {
    pub fn from_task(task: &Task) -> Result<Self> {
        serde_json::from_value(task.payload.clone())
            .map_err(|e| Error::Parse(format!("payload train-shard tidak valid: {e}")))
    }

    /// Validasi jalur relatif: tanpa komponen `..`, tanpa jalur absolut,
    /// agar job tidak bisa keluar dari direktori kerja node.
    pub fn validate(&self) -> Result<()> {
        if self.shards_total == 0 {
            return Err(Error::Parse("shards_total tidak boleh 0".into()));
        }
        if self.shard_id >= self.shards_total {
            return Err(Error::Parse(format!(
                "shard_id {} di luar rentang 0..{}",
                self.shard_id, self.shards_total
            )));
        }
        for (field, value) in [("dataset", &self.dataset), ("output", &self.output)] {
            if let Some(path) = value {
                validate_rel_path(field, path)?;
            }
        }
        Ok(())
    }
}

pub fn validate_rel_path(field: &str, path: &str) -> Result<()> {
    if path.is_empty() {
        return Err(Error::Parse(format!("jalur {field} kosong")));
    }
    let candidate = std::path::Path::new(path);
    if candidate.is_absolute() {
        return Err(Error::Parse(format!(
            "jalur {field} '{path}' harus relatif terhadap direktori kerja"
        )));
    }
    if candidate.components().any(|c| c == std::path::Component::ParentDir) {
        return Err(Error::Parse(format!(
            "jalur {field} '{path}' tidak boleh mengandung '..'"
        )));
    }
    Ok(())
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
    pub group_id: Option<String>,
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
            group_id: None,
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

    /// Eksekusi tugas bawaan yang aman. Tipe `train-shard` butuh runner
    /// proses (crate::runner) dan tidak bisa dieksekusi lewat fungsi ini.
    pub fn execute(&self) -> Result<TaskResult> {
        match self.kind {
            TaskKind::TrainShard => Err(Error::Internal(
                "tipe tugas train-shard harus dieksekusi oleh runner".into(),
            )),
            TaskKind::Echo => {
                let text = self
                    .payload
                    .get("text")
                    .and_then(Value::as_str)
                    .unwrap_or_default()
                    .to_string();
                Ok(TaskResult::ok(
                    "tugas echo selesai",
                    Some(Value::String(text)),
                ))
            }
            TaskKind::Ping => Ok(TaskResult::ok(
                "pong",
                Some(serde_json::json!({
                    "agent": self.assigned_to,
                    "at": Utc::now().to_rfc3339(),
                })),
            )),
            TaskKind::Sum => {
                let (Some(a), Some(b)) = (
                    self.payload.get("a").and_then(Value::as_f64),
                    self.payload.get("b").and_then(Value::as_f64),
                ) else {
                    return Ok(TaskResult::failed(
                        "payload sum membutuhkan angka 'a' dan 'b'",
                    ));
                };
                Ok(TaskResult::ok(
                    "penjumlahan selesai",
                    Some(serde_json::json!(a + b)),
                ))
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

pub async fn process_assigned_tasks(
    client: &BrainClient,
    agent: &AgentId,
    runner: Option<&crate::runner::JobRunner>,
) -> Result<TaskRunSummary> {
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
        if task.kind == TaskKind::TrainShard {
            handle_train_shard(client, agent, runner, &mut task, &mut summary).await;
            continue;
        }
        task.set_status(TaskStatus::InProgress);
        if let Err(e) = update_task(client, &task).await {
            tracing::warn!("gagal menyimpan status in_progress untuk {}: {e}", task.id);
        }
        let result = match task.execute() {
            Ok(result) => result,
            Err(e) => TaskResult::failed(e.to_string()),
        };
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

async fn handle_train_shard(
    client: &BrainClient,
    agent: &AgentId,
    runner: Option<&crate::runner::JobRunner>,
    task: &mut Task,
    summary: &mut TaskRunSummary,
) {
    let Some(runner) = runner else {
        task.finish(TaskResult::failed(
            "node ini tidak mengonfigurasi TRAIN_RUNNER_CMD sehingga tipe train-shard tidak bisa dieksekusi",
        ));
        if let Err(e) = update_task(client, task).await {
            tracing::error!("gagal melaporkan kegagalan tugas {}: {e}", task.id);
        }
        summary.processed += 1;
        summary.failed += 1;
        return;
    };
    let payload = match TrainShardPayload::from_task(task).and_then(|p| {
        p.validate()?;
        Ok(p)
    }) {
        Ok(payload) => payload,
        Err(e) => {
            task.finish(TaskResult::failed(format!("payload train-shard tidak valid: {e}")));
            if let Err(e) = update_task(client, task).await {
                tracing::error!("gagal melaporkan kegagalan tugas {}: {e}", task.id);
            }
            summary.processed += 1;
            summary.failed += 1;
            return;
        }
    };
    task.set_status(TaskStatus::InProgress);
    if let Err(e) = update_task(client, task).await {
        tracing::warn!("gagal menyimpan status in_progress untuk {}: {e}", task.id);
    }
    let spec = crate::runner::JobSpec::from_task(task, &payload);
    match runner.spawn(spec).await {
        Ok(()) => {
            summary.processed += 1;
            tracing::info!(
                "tugas train-shard {} dijadwalkan di {agent} (shard {}/{}), hasil akan dilaporkan setelah selesai",
                task.id, payload.shard_id, payload.shards_total
            );
        }
        Err(e) => {
            task.finish(TaskResult::failed(format!("gagal memulai job training: {e}")));
            if let Err(e) = update_task(client, task).await {
                tracing::error!("gagal melaporkan kegagalan tugas {}: {e}", task.id);
            }
            summary.processed += 1;
            summary.failed += 1;
        }
    }
}

pub async fn report_job_result(client: &BrainClient, job: &crate::runner::JobResult) -> Result<()> {
    let mut task = get_task(client, job.task_id).await?;
    let mut data = serde_json::json!({
        "exit_code": job.exit_code,
        "duration_secs": job.duration.as_secs_f64().round() as u64,
        "log_tail": job.log_tail,
    });
    if let Some(output) = &job.output_path {
        data["output_path"] = Value::String(output.clone());
    }
    if let Some(group) = &job.group_id {
        data["group_id"] = Value::String(group.clone());
    }
    if job.success {
        task.finish(TaskResult::ok("shard training selesai", Some(data)));
    } else {
        task.result = Some(TaskResult {
            ok: false,
            message: format!(
                "job training gagal (exit code: {})",
                job.exit_code.map(|c| c.to_string()).unwrap_or_else(|| "dibatalkan".into())
            ),
            data: Some(data),
        });
        task.set_status(TaskStatus::Failed);
    }
    update_task(client, &task).await
}

pub async fn fetch_tasks_by_group(client: &BrainClient, group: &str) -> Result<Vec<Task>> {
    let group = crate::shared_memory::validate_key(group)?;
    let all = fetch_tasks(client, None, None).await?;
    Ok(all
        .into_iter()
        .filter(|task| task.group_id.as_deref() == Some(group.as_str()))
        .collect())
}

#[derive(Debug, Clone)]
pub struct GroupReport {
    pub group_id: String,
    pub total: usize,
    pub completed: usize,
    pub failed: usize,
    pub pending: usize,
    pub all_done: bool,
}

pub const TAG_REPORT: &str = "laporan";

pub fn note_title_for_group(group: &str) -> String {
    format!("Laporan/{group}")
}

pub async fn aggregate_group(client: &BrainClient, group: &str) -> Result<GroupReport> {
    let group = crate::shared_memory::validate_key(group)?;
    let tasks = fetch_tasks_by_group(client, &group).await?;
    if tasks.is_empty() {
        return Err(Error::NotFound(format!(
            "tidak ada tugas dengan group_id '{group}'"
        )));
    }
    let completed = tasks.iter().filter(|t| t.status == TaskStatus::Completed).count();
    let failed = tasks.iter().filter(|t| t.status == TaskStatus::Failed).count();
    let pending = tasks
        .iter()
        .filter(|t| t.status == TaskStatus::Assigned || t.status == TaskStatus::InProgress)
        .count();
    let report = GroupReport {
        group_id: group.clone(),
        total: tasks.len(),
        completed,
        failed,
        pending,
        all_done: pending == 0,
    };
    if !report.all_done {
        tracing::info!(
            "grup {group} belum selesai: {} pending, laporan belum ditulis",
            report.pending
        );
        return Ok(report);
    }
    let mut content = format!(
        "# Laporan grup shard {group}\n\n| shard | tugas | status | hasil |\n|---|---|---|---|\n"
    );
    for task in &tasks {
        let shard = task
            .payload
            .get("shard_id")
            .and_then(Value::as_u64)
            .map(|v| v.to_string())
            .unwrap_or_else(|| "-".into());
        let (status, hasil): (String, String) = match (&task.status, &task.result) {
            (TaskStatus::Completed, Some(r)) => ("completed".into(), r.message.clone()),
            (TaskStatus::Failed, Some(r)) => ("failed".into(), r.message.clone()),
            (status, _) => (format!("{status:?}").to_lowercase(), "-".into()),
        };
        content.push_str(&format!("| {shard} | {id} | {status} | {hasil} |\n", id = task.id));
    }
    client
        .write_note(
            &note_title_for_group(&group),
            &content,
            &[TAG_APP.into(), TAG_REPORT.into(), group.clone()],
        )
        .await?;
    tracing::info!("laporan grup {group} ditulis ({} selesai, {} gagal)", report.completed, report.failed);
    Ok(report)
}

#[derive(Debug, Clone)]
pub enum FanoutTarget {
    Auto,
    Agent(AgentId),
}

#[derive(Debug, Clone)]
pub struct FanoutPlan {
    pub group_id: String,
    pub task_ids: Vec<Uuid>,
    pub targets: Vec<AgentId>,
}

pub async fn fanout_train_shards(
    client: &BrainClient,
    from: &AgentId,
    shards: u32,
    dataset: Option<String>,
    target: &FanoutTarget,
    cores: Option<u32>,
    output_prefix: Option<String>,
    args: Vec<String>,
    heartbeat_timeout: std::time::Duration,
) -> Result<FanoutPlan> {
    if shards == 0 {
        return Err(Error::Config("jumlah shard harus minimal 1".into()));
    }
    let group_id = crate::client::new_id().to_string();
    let nodes = match target {
        FanoutTarget::Agent(agent) => {
            vec![(agent.clone(), 0u32, 1u32)]
        }
        FanoutTarget::Auto => {
            let mut nodes: Vec<(AgentId, u32, u32)> = crate::capacity::live_nodes(client, heartbeat_timeout)
                .await?
                .into_iter()
                .map(|node| {
                    (
                        node.agent,
                        node.jobs_running.unwrap_or(0),
                        node.cores.unwrap_or(1).max(1),
                    )
                })
                .collect();
            nodes.sort_by(|a, b| {
                (a.1 as f32 / a.2 as f32)
                    .total_cmp(&(b.1 as f32 / b.2 as f32))
                    .then_with(|| a.0.as_str().cmp(b.0.as_str()))
            });
            nodes
                .into_iter()
                .map(|(agent, _, _)| (agent, 0u32, 1u32))
                .collect()
        }
    };
    if nodes.is_empty() {
        return Err(Error::Config(
            "tidak ada node komputasi yang hidup; pastikan agent lain menjalankan 'serve' atau gunakan --to <agent> eksplisit".into(),
        ));
    }

    let mut plans = Vec::with_capacity(shards as usize);
    for shard_id in 0..shards {
        let (assigned_to, _, _) = &nodes[(shard_id as usize) % nodes.len()];
        let output = output_prefix
            .as_ref()
            .map(|prefix| format!("{prefix}-shard-{shard_id}"));
        let payload = TrainShardPayload {
            shard_id,
            shards_total: shards,
            dataset: dataset.clone(),
            output,
            cores,
            args: args.clone(),
            group_id: Some(group_id.clone()),
        };
        payload.validate()?;
        plans.push((assigned_to.clone(), payload));
    }

    let mut plan = FanoutPlan {
        group_id,
        task_ids: Vec::with_capacity(shards as usize),
        targets: Vec::with_capacity(shards as usize),
    };
    for (shard_id, (assigned_to, payload)) in plans.into_iter().enumerate() {
        let payload_value = serde_json::to_value(&payload)
            .map_err(|e| Error::Internal(format!("payload train-shard gagal diserialisasi: {e}")))?;
        let mut task = Task::new(
            format!("train-shard {}/{}", shard_id + 1, shards),
            TaskKind::TrainShard,
            payload_value,
            from.clone(),
            assigned_to.clone(),
        );
        task.group_id = Some(plan.group_id.clone());
        let id = assign_task(client, &task).await?;
        plan.task_ids.push(id);
        plan.targets.push(task.assigned_to.clone());
    }
    Ok(plan)
}

pub async fn reclaim_stale_tasks(
    client: &BrainClient,
    agent: &AgentId,
    runner: &crate::runner::JobRunner,
    heartbeat_timeout: std::time::Duration,
) -> Result<u32> {
    let timeout = chrono::Duration::from_std(heartbeat_timeout)
        .map_err(|e| Error::Internal(format!("heartbeat_timeout tidak valid: {e}")))?;
    let cutoff = Utc::now() - timeout;
    let tasks = fetch_tasks(client, None, Some(TaskStatus::InProgress)).await?;
    let running = runner.running_ids().await;
    let mut reclaimed = 0u32;
    for mut task in tasks {
        if running.contains(&task.id) {
            continue;
        }
        let stale_self = task.assigned_to == *agent && task.updated_at < cutoff;
        let stale_other = task.assigned_to != *agent
            && match crate::capacity::last_heartbeat(client, &task.assigned_to).await {
                Ok(Some((at, _))) => at < cutoff,
                Ok(None) => task.updated_at < cutoff,
                Err(e) => {
                    tracing::debug!(
                        "tidak bisa memeriksa heartbeat {}: lewati reclaim tugas {}",
                        task.assigned_to,
                        task.id
                    );
                    let _ = e;
                    false
                }
            };
        if !(stale_self || stale_other) {
            continue;
        }
        tracing::info!(
            "tugas {} direset ke assigned (node {} tidak aktif atau pekerjaan hilang)",
            task.id,
            task.assigned_to
        );
        task.set_status(TaskStatus::Assigned);
        task.result = None;
        match update_task(client, &task).await {
            Ok(()) => reclaimed += 1,
            Err(e) => tracing::warn!("gagal mereset tugas {}: {e}", task.id),
        }
    }
    Ok(reclaimed)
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
        let hasil = task(TaskKind::Echo, json!({"text": "halo"})).execute().unwrap();
        assert!(hasil.ok);
        assert_eq!(hasil.data, Some(json!("halo")));

        let hasil = task(TaskKind::Ping, json!({})).execute().unwrap();
        assert!(hasil.ok);
        assert_eq!(hasil.message, "pong");

        let hasil = task(TaskKind::Sum, json!({"a": 2, "b": 40})).execute().unwrap();
        assert!(hasil.ok);
        assert_eq!(hasil.data, Some(json!(42.0)));
    }

    #[test]
    fn sum_tanpa_payload_gagal() {
        let hasil = task(TaskKind::Sum, json!({})).execute().unwrap();
        assert!(!hasil.ok);
    }

    #[test]
    fn train_shard_tidak_eksekusi_tanpa_runner() {
        let payload = json!({
            "shard_id": 0,
            "shards_total": 2,
        });
        let err = task(TaskKind::TrainShard, payload).execute().unwrap_err();
        assert!(matches!(err, Error::Internal(_)));
    }

    #[test]
    fn payload_train_shard_putar_balik() {
        let payload = json!({
            "shard_id": 1,
            "shards_total": 4,
            "dataset": "data/byva-v1-2026.jsonl",
            "output": "hasil/shard-1",
            "cores": 2,
            "args": ["--epochs", "3"],
            "group_id": "0f0e0d0c-0000-0000-0000-000000000000",
        });
        let tugas = task(TaskKind::TrainShard, payload.clone());
        let parsed = TrainShardPayload::from_task(&tugas).unwrap();
        assert_eq!(parsed.shard_id, 1);
        assert_eq!(parsed.shards_total, 4);
        assert_eq!(parsed.dataset.as_deref(), Some("data/byva-v1-2026.jsonl"));
        assert_eq!(parsed.args, vec!["--epochs", "3"]);
        assert!(parsed.validate().is_ok());
        assert!(tugas.group_id.is_none());
    }

    #[test]
    fn payload_train_shard_tidak_valid_ditolak() {
        let buat = |payload: Value| {
            let tugas = task(TaskKind::TrainShard, payload);
            TrainShardPayload::from_task(&tugas).and_then(|p| {
                p.validate()?;
                Ok(p)
            })
        };
        assert!(buat(json!({"shard_id": 0, "shards_total": 0})).is_err());
        assert!(buat(json!({"shard_id": 3, "shards_total": 2})).is_err());
        assert!(buat(json!({"shard_id": 0, "shards_total": 2, "dataset": "/etc/passwd"})).is_err());
        assert!(buat(json!({"shard_id": 0, "shards_total": 2, "output": "../keluar"})).is_err());
    }

    #[test]
    fn jalur_relatif_divalidasi() {
        assert!(validate_rel_path("output", "hasil/shard-0").is_ok());
        assert!(validate_rel_path("output", "").is_err());
        assert!(validate_rel_path("output", "/tmp/absolut").is_err());
        assert!(validate_rel_path("output", "a/../b").is_err());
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
