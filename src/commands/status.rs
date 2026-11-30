use crate::error::Result;
use crate::messaging::fetch_inbox;
use crate::tasks::{self, TaskStatus};

use super::Ctx;

pub async fn run(ctx: &Ctx) -> Result<()> {
    let report = ctx.client.check().await?;

    println!("Status Byva-Compute-Agent");
    println!("  agent          : {}", ctx.config.agent_id);
    println!("  endpoint MCP   : {}", ctx.config.byva_mcp_url);
    println!("  server         : {} v{}", report.server_name.unwrap_or_else(|| "?".into()), report.server_version.unwrap_or_else(|| "?".into()));
    println!("  protokol MCP   : {}", report.protocol_version.unwrap_or_else(|| "?".into()));
    println!("  tool tersedia  : {} ({})", report.tools.len(), report.tools.join(", "));

    match fetch_inbox(&ctx.client, &ctx.config.agent_id).await {
        Ok(items) => println!("  kotak masuk    : {} catatan", items.len()),
        Err(e) => println!("  kotak masuk    : gagal dibaca ({e})"),
    }

    match tasks::fetch_tasks(&ctx.client, None, None).await {
        Ok(all) => {
            println!("  tugas tercatat : {}", all.len());
            for status in [
                TaskStatus::Assigned,
                TaskStatus::InProgress,
                TaskStatus::Completed,
                TaskStatus::Failed,
            ] {
                let count = all.iter().filter(|t| t.status == status).count();
                println!("    {:<11}: {}", format!("{status:?}").to_lowercase(), count);
            }
        }
        Err(e) => println!("  tugas tercatat : gagal dibaca ({e})"),
    }

    match ctx.client.list_tags().await {
        Ok(tags) => {
            let total: u64 = tags.iter().map(|(_, c)| c).sum();
            println!("  catatan brain  : ~{total} ({} tag)", tags.len());
        }
        Err(e) => println!("  catatan brain  : gagal dibaca ({e})"),
    }

    Ok(())
}
