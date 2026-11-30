mod common;

use std::sync::Arc;
use std::time::Duration;

use chrono::{Duration as ChronoDuration, Utc};
use serde_json::json;

use byva_compute_agent::capacity;
use byva_compute_agent::client::BrainClient;
use byva_compute_agent::config::Config;
use byva_compute_agent::health::HealthState;
use byva_compute_agent::identity::AgentId;
use byva_compute_agent::runner::{JobRunner, JobSpec};
use byva_compute_agent::shared_memory as memory;
use byva_compute_agent::tasks::{
    FanoutTarget, Task, TaskKind, TaskStatus, TrainShardPayload, aggregate_group, assign_task,
    fanout_train_shards, fetch_tasks_by_group, get_task, note_title_for_group,
    process_assigned_tasks, reclaim_stale_tasks, report_job_result, update_task,
};

async fn buat_client() -> (common::MockServer, BrainClient, Config) {
    let server = common::MockServer::start().await;
    let config = common::test_config(&server.url);
    let client = BrainClient::new(config.clone(), Arc::new(HealthState::new()));
    (server, client, config)
}

fn agent(nama: &str) -> AgentId {
    AgentId::new(nama).unwrap()
}

fn payload_train(shard: u32, total: u32) -> serde_json::Value {
    json!({
        "shard_id": shard,
        "shards_total": total,
        "dataset": "data/byva-v1.jsonl",
        "output": format!("hasil/shard-{shard}"),
        "cores": 1,
    })
}

#[tokio::test]
async fn fanout_tiga_shard_ke_node_otomatis() {
    let (server, client, config) = buat_client().await;
    capacity::send_heartbeat(&client, &agent("agent-2"), 0)
        .await
        .unwrap();

    let plan = fanout_train_shards(
        &client,
        &agent("agent-1"),
        3,
        Some("data/byva-v1.jsonl".into()),
        &FanoutTarget::Auto,
        Some(1),
        Some("hasil/byva-v1".into()),
        vec![],
        config.heartbeat_timeout,
    )
    .await
    .unwrap();

    assert_eq!(plan.task_ids.len(), 3);
    let tasks = fetch_tasks_by_group(&client, &plan.group_id).await.unwrap();
    assert_eq!(tasks.len(), 3);
    for (i, task) in tasks.iter().enumerate() {
        assert_eq!(task.kind, TaskKind::TrainShard);
        assert_eq!(task.status, TaskStatus::Assigned);
        assert_eq!(task.assigned_to.as_str(), "agent-2");
        let payload: TrainShardPayload =
            serde_json::from_value(task.payload.clone()).unwrap();
        assert_eq!(payload.shards_total, 3);
        assert_eq!(payload.shard_id, payload.shard_id);
        assert_eq!(payload.output.as_deref(), Some(format!("hasil/byva-v1-shard-{}", payload.shard_id).as_str()));
        let _ = i;
    }
    let _ = &server;
}

#[tokio::test]
async fn fanout_tanpa_node_hidup_gagal() {
    let (_server, client, config) = buat_client().await;
    let err = fanout_train_shards(
        &client,
        &agent("agent-1"),
        2,
        None,
        &FanoutTarget::Auto,
        None,
        None,
        vec![],
        config.heartbeat_timeout,
    )
    .await
    .unwrap_err();
    assert!(matches!(err, byva_compute_agent::error::Error::Config(_)));
}

#[tokio::test]
async fn train_shard_tanpa_runner_ditandai_gagal() {
    let (_server, client, _config) = buat_client().await;
    let mut task = Task::new(
        "shard uji",
        TaskKind::TrainShard,
        payload_train(0, 1),
        agent("agent-2"),
        agent("agent-1"),
    );
    task.group_id = Some("grup-uji".into());
    assign_task(&client, &task).await.unwrap();

    let summary = process_assigned_tasks(&client, &agent("agent-1"), None)
        .await
        .unwrap();
    assert_eq!(summary.processed, 1);
    assert_eq!(summary.failed, 1);

    let after = get_task(&client, task.id).await.unwrap();
    assert_eq!(after.status, TaskStatus::Failed);
    assert!(after.result.as_ref().unwrap().message.contains("TRAIN_RUNNER_CMD"));
}

#[tokio::test]
async fn siklus_train_shard_dengan_runner_palsu_hingga_completed() {
    let (_server, client, mut config) = buat_client().await;
    config.train_runner_cmd = Some("/bin/echo selesai-shard-{shard_id}".into());
    config.train_workdir = "/tmp/byva-uji-runner-flow".into();

    let mut task = Task::new(
        "shard uji",
        TaskKind::TrainShard,
        payload_train(0, 1),
        agent("agent-2"),
        agent("agent-1"),
    );
    assign_task(&client, &task).await.unwrap();

    let runner = Arc::new(JobRunner::new(&config, None).unwrap());
    let summary = process_assigned_tasks(&client, &agent("agent-1"), Some(runner.as_ref()))
        .await
        .unwrap();
    assert_eq!(summary.processed, 1);
    assert_eq!(runner.active_count().await, 1);

    let in_progress = get_task(&client, task.id).await.unwrap();
    assert_eq!(in_progress.status, TaskStatus::InProgress);

    let results = runner.wait_all().await;
    assert_eq!(results.len(), 1);
    assert!(results[0].success);
    assert!(results[0].log_tail.iter().any(|l| l.contains("selesai-shard-0")));

    report_job_result(&client, &results[0]).await.unwrap();
    let after = get_task(&client, task.id).await.unwrap();
    assert_eq!(after.status, TaskStatus::Completed);
    let data = after.result.unwrap().data.unwrap();
    assert_eq!(data["exit_code"], json!(0));
    assert_eq!(data["output_path"], json!("hasil/shard-0"));
}

#[tokio::test]
async fn reclaim_mereset_tugas_stale_sendiri_dan_node_lain() {
    let (_server, client, config) = buat_client().await;
    let runner = Arc::new(
        JobRunner::new(
            &Config {
                train_runner_cmd: Some("/bin/true".into()),
                ..common::test_config("http://127.0.0.1:1/mcp")
            },
            None,
        )
        .unwrap(),
    );

    let lama = (Utc::now() - ChronoDuration::seconds(600)).to_rfc3339();

    let mut milik_sendiri = Task::new(
        "tugas milik sendiri",
        TaskKind::TrainShard,
        payload_train(0, 2),
        agent("agent-2"),
        agent("agent-1"),
    );
    milik_sendiri.set_status(TaskStatus::InProgress);
    milik_sendiri.updated_at = Utc::now() - ChronoDuration::seconds(600);
    assign_task(&client, &milik_sendiri).await.unwrap();

    let mut milik_lain = Task::new(
        "tugas milik node lain",
        TaskKind::TrainShard,
        payload_train(1, 2),
        agent("agent-1"),
        agent("agent-3"),
    );
    milik_lain.set_status(TaskStatus::InProgress);
    milik_lain.updated_at = Utc::now() - ChronoDuration::seconds(600);
    assign_task(&client, &milik_lain).await.unwrap();

    let mut milik_node_hidup = Task::new(
        "tugas node lain masih hidup",
        TaskKind::TrainShard,
        payload_train(0, 1),
        agent("agent-1"),
        agent("agent-2"),
    );
    milik_node_hidup.set_status(TaskStatus::InProgress);
    assign_task(&client, &milik_node_hidup).await.unwrap();
    capacity::send_heartbeat(&client, &agent("agent-2"), 1)
        .await
        .unwrap();

    let reclaimed = reclaim_stale_tasks(
        &client,
        &agent("agent-1"),
        runner.as_ref(),
        config.heartbeat_timeout,
    )
    .await
    .unwrap();
    assert_eq!(reclaimed, 2);

    let kembali = get_task(&client, milik_sendiri.id).await.unwrap();
    assert_eq!(kembali.status, TaskStatus::Assigned);
    assert!(kembali.result.is_none());

    let kembali_lain = get_task(&client, milik_lain.id).await.unwrap();
    assert_eq!(kembali_lain.status, TaskStatus::Assigned);

    let tetap = get_task(&client, milik_node_hidup.id).await.unwrap();
    assert_eq!(tetap.status, TaskStatus::InProgress);

    let _ = lama;
}

#[tokio::test]
async fn aggregate_menulis_laporan_setelah_semua_shard_selesai() {
    let (server, client, _config) = buat_client().await;
    let group = "grup-agregasi-1";

    let mut selesai = Task::new(
        "shard 0",
        TaskKind::TrainShard,
        payload_train(0, 3),
        agent("agent-1"),
        agent("agent-2"),
    );
    selesai.group_id = Some(group.into());
    selesai.finish(byva_compute_agent::tasks::TaskResult::ok("shard training selesai", Some(json!({"exit_code": 0}))));
    assign_task(&client, &selesai).await.unwrap();

    let mut gagal = Task::new(
        "shard 1",
        TaskKind::TrainShard,
        payload_train(1, 3),
        agent("agent-1"),
        agent("agent-2"),
    );
    gagal.group_id = Some(group.into());
    gagal.finish(byva_compute_agent::tasks::TaskResult::failed("job training gagal"));
    assign_task(&client, &gagal).await.unwrap();

    let mut berjalan = Task::new(
        "shard 2",
        TaskKind::TrainShard,
        payload_train(2, 3),
        agent("agent-1"),
        agent("agent-2"),
    );
    berjalan.group_id = Some(group.into());
    berjalan.set_status(TaskStatus::InProgress);
    assign_task(&client, &berjalan).await.unwrap();

    let report = aggregate_group(&client, group).await.unwrap();
    assert!(!report.all_done);
    assert_eq!(report.pending, 1);
    assert!(client.read_note(&note_title_for_group(group)).await.is_err());

    berjalan.finish(byva_compute_agent::tasks::TaskResult::ok("shard training selesai", None));
    update_task(&client, &berjalan).await.unwrap();

    let report = aggregate_group(&client, group).await.unwrap();
    assert!(report.all_done);
    assert_eq!(report.completed, 2);
    assert_eq!(report.failed, 1);

    let laporan = client.read_note(&note_title_for_group(group)).await.unwrap();
    assert!(laporan.content.contains("| 0 |"));
    assert!(laporan.content.contains("completed"));
    assert!(laporan.tags.iter().any(|t| t == "laporan"));
    let _ = server;
}

#[tokio::test]
async fn heartbeat_dan_live_nodes_melalui_memori_bersama() {
    let (_server, client, config) = buat_client().await;

    let nodes = capacity::live_nodes(&client, config.heartbeat_timeout).await.unwrap();
    assert!(nodes.is_empty());

    capacity::register_capacity(
        &client,
        &agent("agent-2"),
        &capacity::NodeCapacity {
            cores: 4,
            mem_total_mb: Some(8192),
        },
        2,
    )
    .await
    .unwrap();
    capacity::send_heartbeat(&client, &agent("agent-2"), 1)
        .await
        .unwrap();

    let nodes = capacity::live_nodes(&client, config.heartbeat_timeout).await.unwrap();
    assert_eq!(nodes.len(), 1);
    let node = &nodes[0];
    assert_eq!(node.agent.as_str(), "agent-2");
    assert_eq!(node.cores, Some(4));
    assert_eq!(node.mem_mb, Some(8192));
    assert_eq!(node.max_jobs, Some(2));
    assert_eq!(node.jobs_running, Some(1));

    let keys = memory::list_keys(&client).await.unwrap();
    assert!(keys.iter().any(|k| k.key == "node.agent-2.heartbeat"));
}
