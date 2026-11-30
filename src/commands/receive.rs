use crate::error::Result;
use crate::messaging::{InboxItem, Message, MessageKind, acknowledge, fetch_inbox};
use crate::tasks;

use super::Ctx;
use std::io::Write;

#[derive(Debug, Clone, Copy, Default)]
pub struct PollSummary {
    pub messages: u32,
    pub tasks_processed: u32,
    pub tasks_completed: u32,
    pub tasks_failed: u32,
}

pub async fn poll_once(ctx: &Ctx, limit: Option<usize>) -> Result<PollSummary> {
    let mut summary = PollSummary::default();

    let items = fetch_inbox(&ctx.client, &ctx.config.agent_id).await?;
    let mut handled = 0usize;
    for item in &items {
        if let Some(limit) = limit {
            if handled >= limit {
                break;
            }
        }
        if process_item(ctx, item, &mut summary).await? {
            handled += 1;
        }
    }

    let run = tasks::process_assigned_tasks(&ctx.client, &ctx.config.agent_id).await?;
    summary.tasks_processed = run.processed;
    summary.tasks_completed = run.completed;
    summary.tasks_failed = run.failed;

    if summary.messages > 0 || summary.tasks_processed > 0 {
        tracing::info!(
            "siklus pemrosesan: {} pesan, {} tugas selesai, {} tugas gagal",
            summary.messages,
            summary.tasks_completed,
            summary.tasks_failed
        );
    }
    Ok(summary)
}

async fn process_item(ctx: &Ctx, item: &InboxItem, summary: &mut PollSummary) -> Result<bool> {
    let Some(message) = item.message.as_ref() else {
        return Ok(false);
    };
    match message.kind {
        MessageKind::Chat => {
            print_chat(message);
            summary.messages += 1;
            acknowledge(&ctx.client, &item.title).await?;
            Ok(true)
        }
        MessageKind::Ack => Ok(false),
    }
}

fn print_chat(message: &Message) {
    let mut out = std::io::stdout().lock();
    let _ = writeln!(out, "=== Pesan baru ===");
    let _ = writeln!(out, "id    : {}", message.id);
    let _ = writeln!(out, "dari  : {}", message.from);
    let _ = writeln!(out, "waktu : {}", message.sent_at.to_rfc3339());
    if let Some(reply_to) = message.reply_to {
        let _ = writeln!(out, "balasan atas: {reply_to}");
    }
    let _ = writeln!(out, "isi   : {}", message.body);
    let _ = writeln!(out);
    let _ = out.flush();
}

pub async fn run_receive(ctx: &Ctx, limit: Option<usize>) -> Result<()> {
    let summary = poll_once(ctx, limit).await?;
    println!(
        "Kotak masuk {}: {} pesan dibaca, {} tugas diproses ({} selesai, {} gagal).",
        ctx.config.agent_id,
        summary.messages,
        summary.tasks_processed,
        summary.tasks_completed,
        summary.tasks_failed
    );
    Ok(())
}

pub async fn run_serve(ctx: &Ctx) -> Result<()> {
    let connected = ctx.connected.clone();
    let health_addr = ctx.config.health_bind_addr;
    let health_state = ctx.health.clone();
    let agent = ctx.config.agent_id.clone();

    let _ = crate::health::spawn_health_server(
        health_state,
        Some(agent.clone()),
        connected.clone(),
        health_addr,
    )
    .await;

    let mut sigterm =
        tokio::signal::unix::signal(tokio::signal::unix::SignalKind::terminate())
            .expect("mendaftar SIGTERM");
    let interval = ctx.config.poll_interval;

    tracing::info!(
        "mode serve dimulai: agent {} polling setiap {:?}",
        agent,
        interval
    );

    loop {
        match poll_once(ctx, None).await {
            Ok(_summary) => {
                connected.store(ctx.client.connected(), std::sync::atomic::Ordering::Relaxed);
            }
            Err(e) => {
                connected.store(false, std::sync::atomic::Ordering::Relaxed);
                tracing::error!("siklus pemrosesan gagal (akan dicoba lagi): {e}");
            }
        }
        tokio::select! {
            _ = tokio::time::sleep(interval) => {}
            _ = tokio::signal::ctrl_c() => {
                tracing::info!("menerima sinyal berhenti (SIGINT), menutup...");
                break;
            }
            _ = sigterm.recv() => {
                tracing::info!("menerima sinyal berhenti (SIGTERM), menutup...");
                break;
            }
        }
    }
    ctx.shutdown().await;
    Ok(())
}
