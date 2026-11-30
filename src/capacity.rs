use std::time::Duration;

use chrono::{DateTime, Utc};

use crate::client::BrainClient;
use crate::error::Result;
use crate::identity::AgentId;
use crate::shared_memory as memory;

#[derive(Debug, Clone)]
pub struct NodeCapacity {
    pub cores: u32,
    pub mem_total_mb: Option<u64>,
}

pub fn detect() -> NodeCapacity {
    let cores = std::thread::available_parallelism()
        .map(|n| n.get() as u32)
        .unwrap_or(1);
    NodeCapacity {
        cores: cores.max(1),
        mem_total_mb: read_meminfo(),
    }
}

fn read_meminfo() -> Option<u64> {
    let content = std::fs::read_to_string("/proc/meminfo").ok()?;
    for line in content.lines() {
        if let Some(rest) = line.strip_prefix("MemTotal:") {
            let kb: u64 = rest
                .trim()
                .trim_end_matches("kB")
                .trim()
                .parse()
                .unwrap_or(0);
            if kb > 0 {
                return Some(kb / 1024);
            }
            return None;
        }
    }
    None
}

pub fn node_key(agent: &AgentId, leaf: &str) -> String {
    format!("node.{}.{}", agent, leaf)
}

pub async fn register_capacity(
    client: &BrainClient,
    agent: &AgentId,
    capacity: &NodeCapacity,
    max_jobs: usize,
) -> Result<()> {
    memory::set_value(
        client,
        &node_key(agent, "cores"),
        &capacity.cores.to_string(),
        agent,
    )
    .await?;
    if let Some(mb) = capacity.mem_total_mb {
        memory::set_value(client, &node_key(agent, "mem_mb"), &mb.to_string(), agent).await?;
    }
    memory::set_value(
        client,
        &node_key(agent, "jobs"),
        &max_jobs.to_string(),
        agent,
    )
    .await?;
    tracing::info!(
        "kapasitas node {agent} terdaftar: {} core, {} MB, {max_jobs} slot job",
        capacity.cores,
        capacity.mem_total_mb.unwrap_or(0)
    );
    Ok(())
}

pub async fn send_heartbeat(
    client: &BrainClient,
    agent: &AgentId,
    running_jobs: usize,
) -> Result<()> {
    let value = format!("{}|{}", Utc::now().to_rfc3339(), running_jobs);
    memory::set_value(client, &node_key(agent, "heartbeat"), &value, agent).await?;
    Ok(())
}

pub fn parse_heartbeat(value: &str) -> Option<(DateTime<Utc>, Option<u32>)> {
    let mut parts = value.splitn(2, '|');
    let at = DateTime::parse_from_rfc3339(parts.next()?.trim())
        .ok()?
        .with_timezone(&Utc);
    let jobs = parts.next().and_then(|s| s.trim().parse().ok());
    Some((at, jobs))
}

pub async fn last_heartbeat(
    client: &BrainClient,
    agent: &AgentId,
) -> Result<Option<(DateTime<Utc>, Option<u32>)>> {
    match memory::get_value(client, &node_key(agent, "heartbeat")).await? {
        Some(entry) => Ok(parse_heartbeat(&entry.value)),
        None => Ok(None),
    }
}

#[derive(Debug, Clone)]
pub struct LiveNode {
    pub agent: AgentId,
    pub cores: Option<u32>,
    pub mem_mb: Option<u64>,
    pub max_jobs: Option<u32>,
    pub jobs_running: Option<u32>,
    pub last_seen: DateTime<Utc>,
}

pub async fn live_nodes(client: &BrainClient, timeout: Duration) -> Result<Vec<LiveNode>> {
    let timeout = chrono::Duration::from_std(timeout)
        .map_err(|e| crate::error::Error::Internal(format!("heartbeat_timeout tidak valid: {e}")))?;
    let cutoff = Utc::now() - timeout;
    let keys = memory::list_keys(client).await?;
    let mut nodes: Vec<LiveNode> = Vec::new();
    for listing in keys {
        let Some(rest) = listing.key.strip_prefix("node.") else {
            continue;
        };
        let Some((agent_name, leaf)) = rest.rsplit_once('.') else {
            continue;
        };
        if leaf != "heartbeat" {
            continue;
        }
        let Ok(agent) = AgentId::new(agent_name.to_string()) else {
            continue;
        };
        let Some(entry) = memory::get_value(client, &listing.key).await.ok().flatten() else {
            continue;
        };
        let Some((at, jobs)) = parse_heartbeat(&entry.value) else {
            continue;
        };
        if at < cutoff {
            continue;
        }
        let mut node = LiveNode {
            agent,
            cores: None,
            mem_mb: None,
            max_jobs: None,
            jobs_running: jobs,
            last_seen: at,
        };
        node.cores = read_node_value(client, &node.agent, "cores").await;
        node.mem_mb = read_node_value(client, &node.agent, "mem_mb").await;
        node.max_jobs = read_node_value(client, &node.agent, "jobs").await;
        nodes.push(node);
    }
    nodes.sort_by(|a, b| a.agent.as_str().cmp(b.agent.as_str()));
    Ok(nodes)
}

async fn read_node_value<T>(client: &BrainClient, agent: &AgentId, leaf: &str) -> Option<T>
where
    T: std::str::FromStr,
{
    let entry = memory::get_value(client, &node_key(agent, leaf))
        .await
        .ok()
        .flatten()?;
    entry.value.trim().parse().ok()
}

fn load_factor(node: &LiveNode) -> f32 {
    let cores = node.cores.unwrap_or(1).max(1) as f32;
    node.jobs_running.unwrap_or(0) as f32 / cores
}

pub fn pick_node<'a>(nodes: &'a [LiveNode]) -> Option<&'a LiveNode> {
    nodes.iter().min_by(|a, b| {
        load_factor(a)
            .total_cmp(&load_factor(b))
            .then_with(|| a.agent.as_str().cmp(b.agent.as_str()))
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn deteksi_kapasitas_minimal_satu_core() {
        let capacity = detect();
        assert!(capacity.cores >= 1);
    }

    #[test]
    fn kunci_node_menggunakan_titik() {
        let agent = AgentId::new("agent-2").unwrap();
        assert_eq!(node_key(&agent, "heartbeat"), "node.agent-2.heartbeat");
        assert!(memory::validate_key(&node_key(&agent, "cores")).is_ok());
    }

    #[test]
    fn heartbeat_putar_balik() {
        let now = Utc::now();
        let value = format!("{}|3", now.to_rfc3339());
        let (at, jobs) = parse_heartbeat(&value).unwrap();
        assert_eq!(at, now);
        assert_eq!(jobs, Some(3));

        let (at, jobs) = parse_heartbeat(&now.to_rfc3339()).unwrap();
        assert_eq!(at, now);
        assert_eq!(jobs, None);

        assert!(parse_heartbeat("bukan-waktu").is_none());
    }

    #[test]
    fn node_dengan_beban_terendah_dipilih() {
        let buat = |nama: &str, cores: Option<u32>, jobs: Option<u32>| LiveNode {
            agent: AgentId::new(nama).unwrap(),
            cores,
            mem_mb: None,
            max_jobs: None,
            jobs_running: jobs,
            last_seen: Utc::now(),
        };
        let nodes = vec![
            buat("agent-a", Some(4), Some(4)),
            buat("agent-b", Some(4), Some(0)),
            buat("agent-c", Some(1), Some(0)),
        ];
        assert_eq!(pick_node(&nodes).unwrap().agent.as_str(), "agent-b");
        let kosong: Vec<LiveNode> = Vec::new();
        assert!(pick_node(&kosong).is_none());
    }
}
