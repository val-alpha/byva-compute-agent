use std::collections::{HashMap, VecDeque};
use std::path::PathBuf;
use std::process::Stdio;
use std::sync::Arc;
use std::time::Duration;

use chrono::Utc;
use tokio::io::{AsyncBufReadExt, BufReader};
use tokio::process::Command;
use tokio::sync::{Mutex, Semaphore, mpsc};
use tokio_util::sync::CancellationToken;
use uuid::Uuid;

use crate::client::BrainClient;
use crate::config::Config;
use crate::error::{Error, Result};
use crate::tasks::TrainShardPayload;

pub const LOG_TAIL_LINES: usize = 100;

#[derive(Debug, Clone)]
pub struct JobSpec {
    pub task_id: Uuid,
    pub group_id: Option<String>,
    pub shard_id: u32,
    pub shards_total: u32,
    pub dataset: Option<String>,
    pub output: Option<String>,
    pub cores: Option<u32>,
    pub args: Vec<String>,
}

impl JobSpec {
    pub fn from_task(task: &crate::tasks::Task, payload: &TrainShardPayload) -> Self {
        Self {
            task_id: task.id,
            group_id: payload
                .group_id
                .clone()
                .or_else(|| task.group_id.clone()),
            shard_id: payload.shard_id,
            shards_total: payload.shards_total,
            dataset: payload.dataset.clone(),
            output: payload.output.clone(),
            cores: payload.cores,
            args: payload.args.clone(),
        }
    }
}

#[derive(Debug, Clone)]
pub struct JobResult {
    pub task_id: Uuid,
    pub group_id: Option<String>,
    pub success: bool,
    pub exit_code: Option<i32>,
    pub duration: Duration,
    pub log_tail: Vec<String>,
    pub output_path: Option<String>,
}

pub struct JobRunner {
    inner: Arc<Inner>,
}

struct Inner {
    template: Vec<String>,
    workdir: PathBuf,
    max_jobs: usize,
    progress_interval: Duration,
    semaphore: Arc<Semaphore>,
    running: Mutex<HashMap<Uuid, CancellationToken>>,
    finished_tx: mpsc::UnboundedSender<JobResult>,
    finished_rx: Mutex<mpsc::UnboundedReceiver<JobResult>>,
    progress: Option<Arc<BrainClient>>,
}

impl JobRunner {
    pub fn new(config: &Config, progress: Option<Arc<BrainClient>>) -> Result<Self> {
        let raw = config.train_runner_cmd.as_deref().ok_or_else(|| {
            Error::Config(
                "TRAIN_RUNNER_CMD wajib diisi untuk menjalankan tipe tugas train-shard".into(),
            )
        })?;
        let template: Vec<String> = raw
            .split_whitespace()
            .map(str::to_string)
            .collect();
        if template.is_empty() {
            return Err(Error::Config("TRAIN_RUNNER_CMD tidak boleh kosong".into()));
        }
        let workdir = config.train_workdir.clone();
        if let Err(e) = std::fs::create_dir_all(&workdir) {
            tracing::warn!(
                "gagal membuat direktori kerja {}: {e}",
                workdir.display()
            );
        }
        let (finished_tx, finished_rx) = mpsc::unbounded_channel();
        Ok(Self {
            inner: Arc::new(Inner {
                template,
                workdir,
                max_jobs: config.max_jobs,
                progress_interval: config.progress_interval,
                semaphore: Arc::new(Semaphore::new(config.max_jobs)),
                running: Mutex::new(HashMap::new()),
                finished_tx,
                finished_rx: Mutex::new(finished_rx),
                progress,
            }),
        })
    }

    pub fn max_jobs(&self) -> usize {
        self.inner.max_jobs
    }

    pub async fn running_ids(&self) -> Vec<Uuid> {
        self.inner.running.lock().await.keys().copied().collect()
    }

    pub async fn active_count(&self) -> usize {
        self.inner.running.lock().await.len()
    }

    pub async fn take_finished(&self) -> Vec<JobResult> {
        let mut guard = self.inner.finished_rx.lock().await;
        let mut results = Vec::new();
        while let Ok(result) = guard.try_recv() {
            results.push(result);
        }
        results
    }

    pub async fn wait_all(&self) -> Vec<JobResult> {
        let mut all = self.take_finished().await;
        loop {
            if self.active_count().await == 0 {
                tokio::time::sleep(Duration::from_millis(50)).await;
                let tail = self.take_finished().await;
                let empty = tail.is_empty();
                all.extend(tail);
                if empty {
                    break;
                }
                continue;
            }
            tokio::time::sleep(Duration::from_millis(100)).await;
        }
        all
    }

    pub async fn shutdown(&self) {
        let tokens: Vec<CancellationToken> = {
            let guard = self.inner.running.lock().await;
            guard.values().cloned().collect()
        };
        for token in tokens {
            token.cancel();
        }
    }

    pub async fn spawn(&self, spec: JobSpec) -> Result<()> {
        let argv = self.build_argv(&spec)?;
        let permit = self
            .inner
            .semaphore
            .clone()
            .acquire_owned()
            .await
            .map_err(|_| Error::Internal("semaphore runner ditutup".into()))?;
        let cancel = CancellationToken::new();
        self.inner
            .running
            .lock()
            .await
            .insert(spec.task_id, cancel.clone());
        tokio::spawn(run_job(
            self.inner.clone(),
            spec,
            argv,
            permit,
            cancel,
        ));
        Ok(())
    }

    fn build_argv(&self, spec: &JobSpec) -> Result<Vec<String>> {
        let optional: [(&str, Option<String>); 3] = [
            ("dataset", spec.dataset.clone()),
            ("output", spec.output.clone()),
            ("cores", spec.cores.map(|c| c.to_string())),
        ];
        let required: [(&str, String); 2] = [
            ("shard_id", spec.shard_id.to_string()),
            ("shards_total", spec.shards_total.to_string()),
        ];
        let mut argv = Vec::with_capacity(self.inner.template.len() + spec.args.len());
        for token in &self.inner.template {
            if token == "{args}" {
                argv.extend(spec.args.iter().cloned());
                continue;
            }
            let missing = optional
                .iter()
                .any(|(name, value)| value.is_none() && token.contains(&format!("{{{name}}}")));
            if missing {
                continue;
            }
            let mut expanded = String::with_capacity(token.len());
            let mut rest = token.as_str();
            loop {
                let Some(start) = rest.find('{') else {
                    expanded.push_str(rest);
                    break;
                };
                let Some(offset) = rest[start..].find('}') else {
                    return Err(Error::Config(format!(
                        "TRAIN_RUNNER_CMD tidak valid: kurung tidak tertutup di '{token}'"
                    )));
                };
                let end = start + offset;
                expanded.push_str(&rest[..start]);
                let name = &rest[start + 1..end];
                if let Some((_, value)) = required.iter().find(|(k, _)| *k == name) {
                    expanded.push_str(value);
                } else if let Some((_, value)) = optional.iter().find(|(k, _)| *k == name) {
                    expanded.push_str(value.as_deref().unwrap_or(""));
                } else {
                    return Err(Error::Config(format!(
                        "TRAIN_RUNNER_CMD memuat placeholder tidak dikenal '{{{name}}}'; yang tersedia: shard_id, shards_total, dataset, output, cores, args"
                    )));
                }
                rest = &rest[end + 1..];
            }
            argv.push(expanded);
        }
        if argv.is_empty() {
            return Err(Error::Config(
                "TRAIN_RUNNER_CMD menghasilkan daftar argumen kosong".into(),
            ));
        }
        Ok(argv)
    }
}

pub fn log_note_title(task_id: Uuid) -> String {
    format!("Log/{task_id}")
}

async fn run_job(
    inner: Arc<Inner>,
    spec: JobSpec,
    argv: Vec<String>,
    permit: tokio::sync::OwnedSemaphorePermit,
    cancel: CancellationToken,
) {
    let start = std::time::Instant::now();
    let log: Arc<Mutex<VecDeque<String>>> = Arc::new(Mutex::new(VecDeque::new()));

    let mut command = Command::new(&argv[0]);
    command
        .args(&argv[1..])
        .current_dir(&inner.workdir)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .kill_on_drop(true);

    let mut child = match command.spawn() {
        Ok(child) => child,
        Err(e) => {
            let _ = inner.finished_tx.send(JobResult {
                task_id: spec.task_id,
                group_id: spec.group_id.clone(),
                success: false,
                exit_code: None,
                duration: start.elapsed(),
                log_tail: vec![format!("gagal memulai proses '{}': {e}", argv[0])],
                output_path: spec.output.clone(),
            });
            inner.running.lock().await.remove(&spec.task_id);
            drop(permit);
            return;
        }
    };

    let mut readers = Vec::new();
    if let Some(stdout) = child.stdout.take() {
        readers.push(tokio::spawn(pump_stream(stdout, "[stdout]", log.clone())));
    }
    if let Some(stderr) = child.stderr.take() {
        readers.push(tokio::spawn(pump_stream(stderr, "[stderr]", log.clone())));
    }

    let progress_task = inner.progress.clone().map(|client| {
        tokio::spawn(progress_loop(
            client,
            spec.task_id,
            spec.shard_id,
            spec.shards_total,
            inner.progress_interval,
            cancel.clone(),
        ))
    });

    let exit = tokio::select! {
        status = child.wait() => match status {
            Ok(status) => Some(status),
            Err(e) => {
                tracing::error!("gagal menunggu proses tugas {}: {e}", spec.task_id);
                None
            }
        },
        _ = cancel.cancelled() => {
            tracing::warn!("tugas {} dibatalkan, proses dihentikan", spec.task_id);
            let _ = child.start_kill();
            child.wait().await.ok();
            None
        }
    };

    if let Some(task) = progress_task {
        task.abort();
    }
    for reader in readers {
        let _ = reader.await;
    }

    let duration = start.elapsed();
    let (success, exit_code) = match exit {
        Some(status) => (status.success(), status.code()),
        None => (false, None),
    };
    let log_tail: Vec<String> = log.lock().await.iter().cloned().collect();
    let output_path = spec.output.clone();

    if success {
        tracing::info!(
            "tugas {} selesai dalam {:?} (shard {}/{})",
            spec.task_id,
            duration,
            spec.shard_id,
            spec.shards_total
        );
    } else {
        tracing::warn!(
            "tugas {} berakhir gagal (exit code: {}) setelah {:?}",
            spec.task_id,
            exit_code.map(|c| c.to_string()).unwrap_or_else(|| "?" .into()),
            duration
        );
    }

    let _ = inner.finished_tx.send(JobResult {
        task_id: spec.task_id,
        group_id: spec.group_id.clone(),
        success,
        exit_code,
        duration,
        log_tail,
        output_path,
    });
    inner.running.lock().await.remove(&spec.task_id);
    drop(permit);
}

async fn pump_stream<S>(stream: S, prefix: &str, log: Arc<Mutex<VecDeque<String>>>)
where
    S: tokio::io::AsyncRead + Unpin,
{
    let mut lines = BufReader::new(stream).lines();
    while let Ok(Some(line)) = lines.next_line().await {
        let mut buffer = log.lock().await;
        if buffer.len() >= LOG_TAIL_LINES {
            buffer.pop_front();
        }
        buffer.push_back(format!("{prefix} {line}"));
    }
}

#[allow(clippy::too_many_arguments)]
async fn progress_loop(
    client: Arc<BrainClient>,
    task_id: Uuid,
    shard_id: u32,
    shards_total: u32,
    interval: Duration,
    cancel: CancellationToken,
) {
    let title = log_note_title(task_id);
    let mut ticker = tokio::time::interval(interval);
    ticker.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
    loop {
        tokio::select! {
            _ = ticker.tick() => {
                let at = Utc::now().to_rfc3339();
                let line = format!("[{at}] shard {shard_id}/{shards_total} masih berjalan");
                if let Err(e) = client.append_note(&title, &line).await {
                    tracing::debug!("gagal menulis progres tugas {task_id}: {e}");
                }
            }
            _ = cancel.cancelled() => break,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::Path;

    fn test_config(cmd: &str, workdir: &str) -> Config {
        crate::config::Config {
            byva_mcp_url: "http://127.0.0.1:1/mcp".into(),
            byva_token: "t".into(),
            agent_id: crate::identity::AgentId::new("agent-1").unwrap(),
            peer_agent_id: None,
            request_timeout: Duration::from_millis(200),
            poll_interval: Duration::from_millis(10),
            max_retries: 1,
            retry_base_delay: Duration::from_millis(1),
            retry_max_delay: Duration::from_millis(5),
            health_bind_addr: "127.0.0.1:0".parse().unwrap(),
            train_runner_cmd: Some(cmd.into()),
            train_workdir: workdir.into(),
            max_jobs: 2,
            heartbeat_timeout: Duration::from_secs(120),
            progress_interval: Duration::from_millis(50),
        }
    }

    fn spec(id: Uuid, shard: u32) -> JobSpec {
        JobSpec {
            task_id: id,
            group_id: None,
            shard_id: shard,
            shards_total: 4,
            dataset: Some("data/latih.jsonl".into()),
            output: Some("hasil/shard-3".into()),
            cores: Some(2),
            args: vec!["--flag-a".into(), "--flag-b".into()],
        }
    }

    #[test]
    fn template_placeholder_diganti_semua() {
        let runner = JobRunner::new(
            &test_config(
                "/bin/train --shard {shard_id} --total {shards_total} --data={dataset} --out={output} --cores={cores} {args}",
                "/tmp/byva-runner-uji-argv",
            ),
            None,
        )
        .unwrap();
        let argv = runner
            .build_argv(&spec(Uuid::nil(), 3))
            .unwrap();
        assert_eq!(
            argv,
            vec![
                "/bin/train",
                "--shard",
                "3",
                "--total",
                "4",
                "--data=data/latih.jsonl",
                "--out=hasil/shard-3",
                "--cores=2",
                "--flag-a",
                "--flag-b",
            ]
        );
    }

    #[test]
    fn placeholder_tidak_dikenal_ditolak() {
        let runner =
            JobRunner::new(&test_config("/bin/train {tidakada}", "/tmp/byva-runner-uji-argv2"), None)
                .unwrap();
        assert!(runner.build_argv(&spec(Uuid::nil(), 0)).is_err());
    }

    #[test]
    fn token_opsional_yang_hilang_dilewati() {
        let runner = JobRunner::new(
            &test_config("/bin/train --data={dataset} --out={output} --jobs", "/tmp/x"),
            None,
        )
        .unwrap();
        let mut spesifikasi = spec(Uuid::nil(), 0);
        spesifikasi.dataset = None;
        spesifikasi.output = None;
        let argv = runner.build_argv(&spesifikasi).unwrap();
        assert_eq!(argv, vec!["/bin/train", "--jobs"]);
    }

    #[tokio::test]
    async fn eksekusi_echo_sebagai_runner_palsu() {
        if !Path::new("/bin/echo").exists() {
            return;
        }
        let dir = std::env::temp_dir().join("byva-runner-uji-echo");
        std::fs::create_dir_all(&dir).unwrap();
        let runner = JobRunner::new(
            &test_config("/bin/echo shard-{shard_id} dari-{shards_total} {args}", dir.to_str().unwrap()),
            None,
        )
        .unwrap();
        runner.spawn(spec(Uuid::new_v4(), 1)).await.unwrap();
        let results = runner.wait_all().await;
        assert_eq!(results.len(), 1);
        assert!(results[0].success);
        assert_eq!(results[0].exit_code, Some(0));
        assert!(results[0]
            .log_tail
            .iter()
            .any(|line| line.contains("shard-1 dari-4 --flag-a --flag-b")));
    }

    #[tokio::test]
    async fn exit_code_gagal_terdeteksi() {
        if !Path::new("/bin/false").exists() {
            return;
        }
        let dir = std::env::temp_dir().join("byva-runner-uji-false");
        std::fs::create_dir_all(&dir).unwrap();
        let runner =
            JobRunner::new(&test_config("/bin/false", dir.to_str().unwrap()), None).unwrap();
        runner.spawn(spec(Uuid::new_v4(), 0)).await.unwrap();
        let results = runner.wait_all().await;
        assert_eq!(results.len(), 1);
        assert!(!results[0].success);
        assert_eq!(results[0].exit_code, Some(1));
    }

    #[tokio::test]
    async fn batas_job_serentak_dihormati() {
        if !Path::new("/bin/sleep").exists() {
            return;
        }
        let dir = std::env::temp_dir().join("byva-runner-uji-limit");
        std::fs::create_dir_all(&dir).unwrap();
        let runner = JobRunner::new(
            &test_config("/bin/sleep 0.3", dir.to_str().unwrap()),
            None,
        )
        .unwrap();
        for _ in 0..4 {
            runner.spawn(spec(Uuid::new_v4(), 0)).await.unwrap();
        }
        tokio::time::sleep(Duration::from_millis(80)).await;
        assert!(runner.active_count().await <= runner.max_jobs());
        let results = runner.wait_all().await;
        assert_eq!(results.len(), 4);
        assert!(results.iter().all(|r| r.success));
    }
}
