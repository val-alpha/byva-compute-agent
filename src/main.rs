use std::path::PathBuf;

use clap::{Parser, Subcommand, ValueEnum};
use serde_json::json;

use byva_compute_agent::commands::{Ctx, receive, send};
use byva_compute_agent::config::Config;
use byva_compute_agent::error::Result;
use byva_compute_agent::identity::AgentId;
use byva_compute_agent::messaging::MessageKind;
use byva_compute_agent::shared_memory as memory;
use byva_compute_agent::tasks::{TaskKind, TaskStatus};

#[derive(Parser)]
#[command(
    name = "byva-compute-agent",
    version,
    about = "Jembatan komunikasi dan komputasi antar agent melalui MCP Byva-Brain",
    after_help = "Konfigurasi dibaca dari variabel lingkungan (BYVA_MCP_URL, BYVA_TOKEN, AGENT_ID) atau file .env di direktori kerja."
)]
struct Cli {
    #[command(subcommand)]
    command: Command,
}

#[derive(Subcommand)]
enum Command {
    /// Periksa koneksi ke MCP Byva-Brain
    Check,
    /// Kirim pesan chat ke agent lain
    Send {
        /// Identitas agent tujuan (contoh: agent-2)
        #[arg(long, short)]
        to: String,
        /// Isi pesan
        #[arg(long, short)]
        message: Option<String>,
        /// Baca isi pesan dari stdin
        #[arg(long)]
        stdin: bool,
    },
    /// Baca dan proses kotak masuk satu kali
    Receive {
        /// Batas jumlah catatan yang diproses
        #[arg(long)]
        limit: Option<usize>,
    },
    /// Jalankan daemon: polling kotak masuk + endpoint kesehatan
    Serve,
    /// Delegasi dan pelaporan tugas antar agent
    Task {
        #[command(subcommand)]
        action: TaskAction,
    },
    /// Memori bersama antar agent melalui Byva-Brain
    Memory {
        #[command(subcommand)]
        action: MemoryAction,
    },
}

#[derive(Subcommand)]
enum TaskAction {
    /// Delegasikan tugas baru ke agent lain
    Assign {
        /// Identitas agent pelaksana
        #[arg(long, short)]
        to: String,
        /// Judul tugas
        #[arg(long, short)]
        title: String,
        /// Jenis tugas bawaan
        #[arg(long, short, value_enum, default_value = "echo")]
        kind: TaskKindArg,
        /// Teks payload (untuk kind=echo)
        #[arg(long)]
        text: Option<String>,
        /// Angka pertama (untuk kind=sum)
        #[arg(long)]
        a: Option<f64>,
        /// Angka kedua (untuk kind=sum)
        #[arg(long)]
        b: Option<f64>,
    },
    /// Daftar tugas
    List {
        /// Saring menurut agent pelaksana
        #[arg(long)]
        to: Option<String>,
        /// Saring menurut status
        #[arg(long, value_enum)]
        status: Option<TaskStatusArg>,
    },
    /// Tampilkan satu tugas
    Status {
        /// UUID tugas
        #[arg(long)]
        id: uuid::Uuid,
    },
    /// Perbarui status tugas secara manual
    Update {
        /// UUID tugas
        #[arg(long)]
        id: uuid::Uuid,
        /// Status baru
        #[arg(long, value_enum)]
        status: TaskStatusArg,
        /// Catatan hasil
        #[arg(long)]
        result: Option<String>,
    },
}

#[derive(ValueEnum, Clone, Copy, Debug)]
enum TaskKindArg {
    Echo,
    Ping,
    Sum,
}

impl From<TaskKindArg> for TaskKind {
    fn from(value: TaskKindArg) -> Self {
        match value {
            TaskKindArg::Echo => TaskKind::Echo,
            TaskKindArg::Ping => TaskKind::Ping,
            TaskKindArg::Sum => TaskKind::Sum,
        }
    }
}

#[derive(ValueEnum, Clone, Copy, Debug)]
enum TaskStatusArg {
    Assigned,
    InProgress,
    Completed,
    Failed,
}

impl From<TaskStatusArg> for TaskStatus {
    fn from(value: TaskStatusArg) -> Self {
        match value {
            TaskStatusArg::Assigned => TaskStatus::Assigned,
            TaskStatusArg::InProgress => TaskStatus::InProgress,
            TaskStatusArg::Completed => TaskStatus::Completed,
            TaskStatusArg::Failed => TaskStatus::Failed,
        }
    }
}

#[derive(Subcommand)]
enum MemoryAction {
    /// Simpan atau perbarui nilai memori
    Set {
        #[arg(long, short)]
        key: String,
        #[arg(long, short)]
        value: String,
    },
    /// Baca nilai memori
    Get {
        #[arg(long, short)]
        key: String,
    },
    /// Hapus nilai memori
    Delete {
        #[arg(long, short)]
        key: String,
    },
    /// Daftar kunci memori
    List,
}

fn load_config() -> Result<Config> {
    let env_path = PathBuf::from(".env");
    if env_path.exists() {
        match Config::load_dotenv(&env_path) {
            Ok(loaded) => {
                tracing::debug!("file .env dimuat: {loaded} variabel baru");
            }
            Err(e) => {
                tracing::warn!("{e}");
            }
        }
    }
    Config::from_env()
}

async fn run() -> Result<i32> {
    let cli = Cli::parse();
    let config = load_config()?;
    let ctx = Ctx::new(config);

    let result = match &cli.command {
        Command::Check => {
            let report = ctx.client.check().await?;
            println!("Koneksi ke MCP Byva-Brain: OK");
            println!("  server   : {} v{}", report.server_name.unwrap_or_else(|| "?".into()), report.server_version.unwrap_or_else(|| "?".into()));
            println!("  protokol : {}", report.protocol_version.unwrap_or_else(|| "?".into()));
            println!("  tool     : {}", report.tools.join(", "));
            Ok(0)
        }
        Command::Send { to, message, stdin } => {
            let body = if *stdin {
                use std::io::Read;
                let mut buffer = String::new();
                std::io::stdin()
                    .read_to_string(&mut buffer)
                    .map_err(|e| byva_compute_agent::error::Error::Internal(format!("gagal membaca stdin: {e}")))?;
                buffer
            } else {
                message
                    .clone()
                    .ok_or_else(|| byva_compute_agent::error::Error::Config(
                        "--message wajib diisi atau gunakan --stdin".into(),
                    ))?
            };
            send::run(
                &ctx,
                send::SendArgs {
                    to: AgentId::new(to.clone())?,
                    body,
                    kind: MessageKind::Chat,
                },
            )
            .await?;
            Ok(0)
        }
        Command::Receive { limit } => {
            receive::run_receive(&ctx, *limit).await?;
            Ok(0)
        }
        Command::Serve => {
            receive::run_serve(&ctx).await?;
            Ok(0)
        }
        Command::Task { action } => run_task(&ctx, action).await,
        Command::Memory { action } => run_memory(&ctx, action).await,
    };

    ctx.shutdown().await;
    result
}

async fn run_task(ctx: &Ctx, action: &TaskAction) -> Result<i32> {
    match action {
        TaskAction::Assign {
            to,
            title,
            kind,
            text,
            a,
            b,
        } => {
            let payload = match kind {
                TaskKindArg::Echo => json!({ "text": text.clone().unwrap_or_default() }),
                TaskKindArg::Ping => json!({}),
                TaskKindArg::Sum => json!({ "a": a, "b": b }),
            };
            let task = byva_compute_agent::tasks::Task::new(
                title.clone(),
                (*kind).into(),
                payload,
                ctx.config.agent_id.clone(),
                AgentId::new(to.clone())?,
            );
            let id = byva_compute_agent::tasks::assign_task(&ctx.client, &task).await?;
            println!("Tugas didelegasikan.");
            println!("  id    : {id}");
            println!("  ke    : {}", task.assigned_to);
            println!("  jenis : {:?}", task.kind);
            Ok(0)
        }
        TaskAction::List { to, status } => {
            let target = match to {
                Some(value) => Some(AgentId::new(value.clone())?),
                None => None,
            };
            let filter = status.map(TaskStatus::from);
            let tasks =
                byva_compute_agent::tasks::fetch_tasks(&ctx.client, target.as_ref(), filter).await?;
            println!("{} tugas ditemukan.", tasks.len());
            for task in tasks {
                println!(
                    "  {} | {:<11} | {:?} | {} -> {} | {}",
                    task.id,
                    format!("{:?}", task.status).to_lowercase(),
                    task.kind,
                    task.assigned_by,
                    task.assigned_to,
                    task.title
                );
                if let Some(result) = &task.result {
                    println!("      hasil: {} ({})", result.message, if result.ok { "ok" } else { "gagal" });
                }
            }
            Ok(0)
        }
        TaskAction::Status { id } => {
            let task = byva_compute_agent::tasks::get_task(&ctx.client, *id).await?;
            println!("Tugas {}", task.id);
            println!("  judul   : {}", task.title);
            println!("  status  : {:?}", task.status);
            println!("  jenis   : {:?}", task.kind);
            println!("  dari/ke : {} -> {}", task.assigned_by, task.assigned_to);
            println!("  dibuat  : {}", task.created_at.to_rfc3339());
            println!("  diperbarui: {}", task.updated_at.to_rfc3339());
            if let Some(result) = &task.result {
                println!("  hasil   : {} ({})", result.message, if result.ok { "ok" } else { "gagal" });
                if let Some(data) = &result.data {
                    println!("  data    : {data}");
                }
            }
            Ok(0)
        }
        TaskAction::Update {
            id,
            status,
            result,
        } => {
            let mut task = byva_compute_agent::tasks::get_task(&ctx.client, *id).await?;
            let new_status = TaskStatus::from(*status);
            task.set_status(new_status);
            if let Some(result) = result {
                task.finish(byva_compute_agent::tasks::TaskResult::ok(result.clone(), None));
            } else {
                task.set_status(new_status);
            }
            byva_compute_agent::tasks::update_task(&ctx.client, &task).await?;
            println!("Tugas {id} diperbarui ke status {:?}.", task.status);
            Ok(0)
        }
    }
}

async fn run_memory(ctx: &Ctx, action: &MemoryAction) -> Result<i32> {
    match action {
        MemoryAction::Set { key, value } => {
            let key = memory::set_value(&ctx.client, key, value, &ctx.config.agent_id).await?;
            println!("Memori '{key}' tersimpan.");
            Ok(0)
        }
        MemoryAction::Get { key } => match memory::get_value(&ctx.client, key).await? {
            Some(entry) => {
                println!("{} = {}", entry.key, entry.value);
                println!(
                    "  diperbarui {} oleh {}",
                    entry.updated_at.to_rfc3339(),
                    entry.updated_by
                );
                Ok(0)
            }
            None => {
                println!("Memori '{key}' tidak ditemukan.");
                Ok(1)
            }
        },
        MemoryAction::Delete { key } => {
            let removed = memory::delete_value(&ctx.client, key).await?;
            if removed {
                println!("Memori '{key}' dihapus.");
            } else {
                println!("Memori '{key}' memang tidak ada.");
            }
            Ok(0)
        }
        MemoryAction::List => {
            let keys = memory::list_keys(&ctx.client).await?;
            println!("{} kunci memori.", keys.len());
            for item in keys {
                println!(
                    "  {:<30} oleh {} ({})",
                    item.key,
                    item.updated_by.as_deref().unwrap_or("?"),
                    item.updated_at.as_deref().unwrap_or("?")
                );
            }
            Ok(0)
        }
    }
}

#[tokio::main]
async fn main() {
    tracing_subscriber::fmt()
        .with_env_filter(
            tracing_subscriber::EnvFilter::try_from_default_env()
                .unwrap_or_else(|_| tracing_subscriber::EnvFilter::new("info")),
        )
        .with_target(false)
        .init();

    let code = match run().await {
        Ok(code) => code,
        Err(e) => {
            eprintln!("Kesalahan: {e}");
            1
        }
    };
    std::process::exit(code);
}
