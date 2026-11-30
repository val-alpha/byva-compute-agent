mod common;

use common::{MockServer, test_config};
use serde_json::json;

use byva_compute_agent::client::BrainClient;
use byva_compute_agent::error::Error;
use byva_compute_agent::health::HealthState;

fn client_for(server: &MockServer) -> BrainClient {
    BrainClient::new(test_config(&server.url), HealthState::new().into())
}

#[tokio::test]
async fn koneksi_dan_daftar_tool() {
    let server = MockServer::start().await;
    let client = client_for(&server);
    let report = client.check().await.expect("koneksi harus berhasil");
    assert_eq!(report.server_name.as_deref(), Some("byva-brain-mock"));
    assert!(report.tools.contains(&"write_note".to_string()));
    assert!(report.tools.len() >= 8);
    client.disconnect().await;
}

#[tokio::test]
async fn write_read_list_delete_catatan() {
    let server = MockServer::start().await;
    let client = client_for(&server);

    client
        .write_note(
            "Pesan/uji-1",
            r#"{"version":1}"#,
            &["byva-compute-agent".into(), "to-agent-2".into()],
        )
        .await
        .expect("write_note");

    let note = client.read_note("Pesan/uji-1").await.expect("read_note");
    assert_eq!(note.title, "Pesan/uji-1");
    assert!(note.tags.contains(&"to-agent-2".to_string()));

    let summaries = client.list_notes(Some("to-agent-2")).await.unwrap();
    assert_eq!(summaries.len(), 1);
    assert_eq!(summaries[0].title, "Pesan/uji-1");

    assert!(client.delete_note("Pesan/uji-1").await.unwrap());
    let summaries = client.list_notes(Some("to-agent-2")).await.unwrap();
    assert!(summaries.is_empty());
    client.disconnect().await;
}

#[tokio::test]
async fn autentikasi_token_salah_ditolak() {
    let server = MockServer::start().await;
    let mut cfg = test_config(&server.url);
    cfg.byva_token = "token-salah".into();
    let client = BrainClient::new(cfg, HealthState::new().into());
    let err = client.check().await.expect_err("harus gagal 401");
    assert!(matches!(err, Error::Mcp(_)), "dapat: {err:?}");
}

#[tokio::test]
async fn retry_kesalahan_sementara_5xx() {
    let server = MockServer::start().await;
    server.state.lock().unwrap().fail_next_post = 2;

    let client = client_for(&server);
    let report = client.check().await.expect("harus berhasil setelah retry");
    assert_eq!(report.server_name.as_deref(), Some("byva-brain-mock"));
}

#[tokio::test]
async fn sesi_kedaluwarsa_dipulihkan_otomatis() {
    let server = MockServer::start().await;
    let client = client_for(&server);
    client.check().await.expect("koneksi awal");

    server.state.lock().unwrap().expire_session_once = 1;
    client
        .write_note("Pesan/uji-reconnect", "isi", &["uji".into()])
        .await
        .expect("panggilan setelah sesi kedaluwarsa harus dipulihkan");
    assert!(client.connected());
    client.disconnect().await;
}

#[tokio::test]
async fn search_dan_backlinks() {
    let server = MockServer::start().await;
    let client = client_for(&server);

    client
        .write_note(
            "Tugas/1",
            "laporan berkaitan dengan [[Suhu Gudang]]",
            &["tugas".into()],
        )
        .await
        .unwrap();
    client
        .write_note("Suhu Gudang", "Suhu Gudang saat ini 27 derajat", &["memori".into()])
        .await
        .unwrap();

    let hits = client.search_notes("suhu gudang", None).await.unwrap();
    assert_eq!(hits.len(), 2);

    let backlinks = client.get_backlinks("Suhu Gudang").await.unwrap();
    assert_eq!(backlinks, vec!["Tugas/1".to_string()]);

    let tags = client.list_tags().await.unwrap();
    assert!(tags.iter().any(|(tag, count)| tag == "tugas" && *count == 1));
}

#[tokio::test]
async fn alur_pesan_dua_arah_antar_agent() {
    let server = MockServer::start().await;
    let client = client_for(&server);

    let mut pesan = byva_compute_agent::messaging::Message::new_chat(
        byva_compute_agent::identity::AgentId::new("agent-2").unwrap(),
        byva_compute_agent::identity::AgentId::new("agent-1").unwrap(),
        "laporan dari agent 2",
    );
    pesan.kind = byva_compute_agent::messaging::MessageKind::Chat;
    byva_compute_agent::messaging::send_message(&client, &pesan)
        .await
        .unwrap();

    let agent1 = byva_compute_agent::identity::AgentId::new("agent-1").unwrap();
    let inbox = byva_compute_agent::messaging::fetch_inbox(&client, &agent1)
        .await
        .unwrap();
    assert_eq!(inbox.len(), 1);
    let received = inbox[0].message.as_ref().expect("pesan harus terurai");
    assert_eq!(received.body, "laporan dari agent 2");
    assert_eq!(received.from.as_str(), "agent-2");

    byva_compute_agent::messaging::acknowledge(&client, &inbox[0].title)
        .await
        .unwrap();
    let inbox = byva_compute_agent::messaging::fetch_inbox(&client, &agent1)
        .await
        .unwrap();
    assert!(inbox.is_empty());
}

#[tokio::test]
async fn siklus_delegasi_tugas_end_to_end() {
    let server = MockServer::start().await;
    let client = client_for(&server);
    let agent1 = byva_compute_agent::identity::AgentId::new("agent-1").unwrap();
    let agent2 = byva_compute_agent::identity::AgentId::new("agent-2").unwrap();

    let task = byva_compute_agent::tasks::Task::new(
        "hitung penjumlahan",
        byva_compute_agent::tasks::TaskKind::Sum,
        json!({ "a": 19, "b": 23 }),
        agent1.clone(),
        agent2.clone(),
    );
    let id = byva_compute_agent::tasks::assign_task(&client, &task).await.unwrap();

    let tasks = byva_compute_agent::tasks::fetch_tasks(&client, Some(&agent2), Some(
        byva_compute_agent::tasks::TaskStatus::Assigned,
    ))
    .await
    .unwrap();
    assert_eq!(tasks.len(), 1);

    let summary = byva_compute_agent::tasks::process_assigned_tasks(&client, &agent2, None)
        .await
        .unwrap();
    assert_eq!(summary.processed, 1);
    assert_eq!(summary.completed, 1);

    let done = byva_compute_agent::tasks::get_task(&client, id).await.unwrap();
    assert_eq!(done.status, byva_compute_agent::tasks::TaskStatus::Completed);
    assert_eq!(done.result.as_ref().unwrap().data, Some(json!(42.0)));
}

#[tokio::test]
async fn memori_bersama_set_get_delete() {
    let server = MockServer::start().await;
    let client = client_for(&server);
    let agent1 = byva_compute_agent::identity::AgentId::new("agent-1").unwrap();

    byva_compute_agent::shared_memory::set_value(&client, "suhu-node-1", "27.5", &agent1)
        .await
        .unwrap();

    let entry = byva_compute_agent::shared_memory::get_value(&client, "suhu-node-1")
        .await
        .unwrap()
        .expect("nilai harus ada");
    assert_eq!(entry.value, "27.5");

    let keys = byva_compute_agent::shared_memory::list_keys(&client).await.unwrap();
    assert_eq!(keys.len(), 1);
    assert_eq!(keys[0].key, "suhu-node-1");

    assert!(byva_compute_agent::shared_memory::delete_value(&client, "suhu-node-1")
        .await
        .unwrap());
    assert!(byva_compute_agent::shared_memory::get_value(&client, "suhu-node-1")
        .await
        .unwrap()
        .is_none());
}

#[tokio::test]
async fn pesan_tanpa_envelope_valid_dilewati() {
    let server = MockServer::start().await;
    let client = client_for(&server);
    server.set_note(
        "Pesan/rusak",
        "ini bukan json envelope",
        &["byva-compute-agent", "pesan", "to-agent-1"],
    );

    let agent1 = byva_compute_agent::identity::AgentId::new("agent-1").unwrap();
    let inbox = byva_compute_agent::messaging::fetch_inbox(&client, &agent1)
        .await
        .unwrap();
    assert_eq!(inbox.len(), 1);
    assert!(inbox[0].message.is_none(), "pesan rusak tidak boleh terurai");
}
