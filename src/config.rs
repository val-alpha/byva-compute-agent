use std::net::SocketAddr;
use std::path::{Path, PathBuf};
use std::time::Duration;

use crate::error::{Error, Result};
use crate::identity::AgentId;

pub const DEFAULT_MCP_PATH: &str = "/mcp";
pub const DEFAULT_HEALTH_ADDR: &str = "127.0.0.1:8080";

#[derive(Debug, Clone)]
pub struct Config {
    pub byva_mcp_url: String,
    pub byva_token: String,
    pub agent_id: AgentId,
    pub peer_agent_id: Option<AgentId>,
    pub request_timeout: Duration,
    pub poll_interval: Duration,
    pub max_retries: u32,
    pub retry_base_delay: Duration,
    pub retry_max_delay: Duration,
    pub health_bind_addr: SocketAddr,
    pub train_runner_cmd: Option<String>,
    pub train_workdir: PathBuf,
    pub max_jobs: usize,
    pub heartbeat_timeout: Duration,
    pub progress_interval: Duration,
}

impl Config {
    pub fn from_env() -> Result<Self> {
        Self::from_env_with(|key| std::env::var(key))
    }

    pub fn from_env_with<F>(get: F) -> Result<Self>
    where
        F: Fn(&str) -> std::result::Result<String, std::env::VarError>,
    {
        let env = EnvReader::new(get);

        let byva_mcp_url = env
            .get("BYVA_MCP_URL")?
            .trim_end_matches('/')
            .to_string();
        if byva_mcp_url.is_empty() {
            return Err(Error::Config(
                "BYVA_MCP_URL wajib diisi, contoh: https://byva-brain.vercel.app/mcp".into(),
            ));
        }
        Self::validate_url(&byva_mcp_url)?;

        let byva_token = env.get("BYVA_TOKEN")?;
        if byva_token.trim().is_empty() {
            return Err(Error::Config(
                "BYVA_TOKEN wajib diisi (Bearer token MCP Byva-Brain)".into(),
            ));
        }

        let agent_id = AgentId::new(env.get("AGENT_ID")?)?;
        let peer_agent_id = match env.get_opt("PEER_AGENT_ID") {
            Some(value) => Some(AgentId::new(value)?),
            None => None,
        };

        let request_timeout =
            read_duration(&env, "REQUEST_TIMEOUT_SECS", 30, Duration::from_secs)?;
        let poll_interval = read_duration(&env, "POLL_INTERVAL_SECS", 10, Duration::from_secs)?;
        let max_retries = read_u64(&env, "MAX_RETRIES", 5)? as u32;
        let retry_base_delay = read_duration(&env, "RETRY_BASE_DELAY_MS", 500, Duration::from_millis)?;
        let retry_max_delay = read_duration(&env, "RETRY_MAX_DELAY_MS", 30_000, Duration::from_millis)?;

        let health_bind_addr = env
            .get_opt("HEALTH_BIND_ADDR")
            .unwrap_or_else(|| DEFAULT_HEALTH_ADDR.to_string())
            .parse()
            .map_err(|e| Error::Config(format!("HEALTH_BIND_ADDR tidak valid: {e}")))?;

        let train_runner_cmd = env.get_opt("TRAIN_RUNNER_CMD");
        let train_workdir =
            PathBuf::from(env.get_opt("TRAIN_WORKDIR").unwrap_or_else(|| "byva-jobs".into()));
        let max_jobs = read_u64(&env, "MAX_JOBS", 1)? as usize;
        if max_jobs == 0 {
            return Err(Error::Config("MAX_JOBS harus minimal 1".into()));
        }
        let heartbeat_timeout =
            read_duration(&env, "HEARTBEAT_TIMEOUT_SECS", 120, Duration::from_secs)?;
        let progress_interval =
            read_duration(&env, "PROGRESS_INTERVAL_SECS", 30, Duration::from_secs)?;

        Ok(Self {
            byva_mcp_url,
            byva_token,
            agent_id,
            peer_agent_id,
            request_timeout,
            poll_interval,
            max_retries,
            retry_base_delay,
            retry_max_delay,
            health_bind_addr,
            train_runner_cmd,
            train_workdir,
            max_jobs,
            heartbeat_timeout,
            progress_interval,
        })
    }

    pub fn load_dotenv(path: &Path) -> Result<usize> {
        let content = std::fs::read_to_string(path)
            .map_err(|e| Error::Config(format!("gagal membaca {}: {e}", path.display())))?;
        let mut loaded = 0usize;
        for (number, line) in content.lines().enumerate() {
            let line = line.trim();
            if line.is_empty() || line.starts_with('#') {
                continue;
            }
            let Some((key, value)) = line.split_once('=') else {
                tracing::warn!(
                    "baris {} di {} dilewati: tidak mengandung '='",
                    number + 1,
                    path.display()
                );
                continue;
            };
            let key = key.trim();
            if key.is_empty() {
                continue;
            }
            let value = value.trim();
            let value = value.strip_prefix('"').and_then(|v| v.strip_suffix('"')).unwrap_or(value);
            if std::env::var_os(key).is_none() {
                // Aman: dipanggil sebelum runtime multi-thread dimulai.
                unsafe { std::env::set_var(key, value) };
                loaded += 1;
            }
        }
        Ok(loaded)
    }

    pub fn peer_or_default(&self) -> AgentId {
        self.peer_agent_id.clone().unwrap_or_else(|| default_peer(&self.agent_id))
    }

    fn validate_url(url: &str) -> Result<()> {
        let lower = url.to_lowercase();
        if !(lower.starts_with("http://") || lower.starts_with("https://")) {
            return Err(Error::Config(format!(
                "BYVA_MCP_URL harus dimulai dengan http:// atau https:// (dapat: {url})"
            )));
        }
        if !lower.ends_with(DEFAULT_MCP_PATH) {
            tracing::warn!(
                "BYVA_MCP_URL tidak diakhiri dengan {DEFAULT_MCP_PATH}; pastikan ini endpoint MCP Byva-Brain"
            );
        }
        Ok(())
    }
}

fn default_peer(agent_id: &AgentId) -> AgentId {
    if agent_id.as_str() == "agent-1" {
        AgentId::new("agent-2").expect("agent-2 selalu valid")
    } else {
        AgentId::new("agent-1").expect("agent-1 selalu valid")
    }
}

struct EnvReader<F>
where
    F: Fn(&str) -> std::result::Result<String, std::env::VarError>,
{
    get: F,
}

impl<F> EnvReader<F>
where
    F: Fn(&str) -> std::result::Result<String, std::env::VarError>,
{
    fn new(get: F) -> Self {
        Self { get }
    }

    fn get(&self, key: &str) -> Result<String> {
        (self.get)(key).map_err(|_| Error::Config(format!("{key} wajib diisi")))
    }

    fn get_opt(&self, key: &str) -> Option<String> {
        (self.get)(key).ok().filter(|v| !v.trim().is_empty())
    }
}

fn read_u64<F>(env: &EnvReader<F>, key: &str, default: u64) -> Result<u64>
where
    F: Fn(&str) -> std::result::Result<String, std::env::VarError>,
{
    match env.get_opt(key) {
        Some(raw) => raw
            .parse()
            .map_err(|e| Error::Config(format!("{key} harus berupa angka: {e}"))),
        None => Ok(default),
    }
}

fn read_duration<F>(
    env: &EnvReader<F>,
    key: &str,
    default_value: u64,
    to_duration: fn(u64) -> Duration,
) -> Result<Duration>
where
    F: Fn(&str) -> std::result::Result<String, std::env::VarError>,
{
    Ok(to_duration(read_u64(env, key, default_value)?))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashMap;

    fn env_map<'a>(pairs: &'a [(&'a str, &'a str)]) -> impl Fn(&str) -> std::result::Result<String, std::env::VarError> + 'a {
        let map: HashMap<String, String> = pairs
            .iter()
            .map(|(k, v)| (k.to_string(), v.to_string()))
            .collect();
        move |key| {
            map.get(key).cloned().ok_or_else(|| {
                std::env::VarError::NotPresent
            })
        }
    }

    fn minimal_pairs() -> Vec<(&'static str, &'static str)> {
        vec![
            ("BYVA_MCP_URL", "https://byva-brain.vercel.app/mcp"),
            ("BYVA_TOKEN", "token-rahasia"),
            ("AGENT_ID", "agent-1"),
        ]
    }

    #[test]
    fn konfigurasi_minimal_valid() {
        let cfg = Config::from_env_with(env_map(&minimal_pairs())).unwrap();
        assert_eq!(cfg.agent_id.as_str(), "agent-1");
        assert_eq!(cfg.peer_or_default().as_str(), "agent-2");
        assert_eq!(cfg.request_timeout, Duration::from_secs(30));
        assert_eq!(cfg.max_retries, 5);
        assert_eq!(cfg.health_bind_addr.to_string(), "127.0.0.1:8080");
    }

    #[test]
    fn peer_default_dibalik_untuk_agent2() {
        let mut pairs = minimal_pairs();
        pairs[2] = ("AGENT_ID", "agent-2");
        let cfg = Config::from_env_with(env_map(&pairs)).unwrap();
        assert_eq!(cfg.peer_or_default().as_str(), "agent-1");
    }

    #[test]
    fn url_wajib_ada_dan_valid() {
        let mut pairs = minimal_pairs();
        pairs.remove(0);
        assert!(Config::from_env_with(env_map(&pairs)).is_err());

        let pairs = vec![
            ("BYVA_MCP_URL", "ftp://byva-brain.vercel.app/mcp"),
            ("BYVA_TOKEN", "token"),
            ("AGENT_ID", "agent-1"),
        ];
        assert!(Config::from_env_with(env_map(&pairs)).is_err());
    }

    #[test]
    fn token_wajib_ada() {
        let mut pairs = minimal_pairs();
        pairs.remove(1);
        assert!(Config::from_env_with(env_map(&pairs)).is_err());
    }

    #[test]
    fn angka_tidak_valid_ditolak() {
        let pairs = vec![
            ("BYVA_MCP_URL", "https://b.co/mcp"),
            ("BYVA_TOKEN", "t"),
            ("AGENT_ID", "agent-1"),
            ("MAX_RETRIES", "banyak"),
        ];
        assert!(Config::from_env_with(env_map(&pairs)).is_err());
    }

    #[test]
    fn slug_env_file_dibaca() {
        let dir = std::env::temp_dir().join("byva-config-test");
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join(".env");
        std::fs::write(&path, "# komentar\nAGENT_ID=agent-9\nKUNCI_UJI=\"nilai\"\n").unwrap();
        assert_eq!(Config::load_dotenv(&path).unwrap(), 2);
        assert_eq!(std::env::var("AGENT_ID").as_deref(), Ok("agent-9"));
        assert_eq!(std::env::var("KUNCI_UJI").as_deref(), Ok("nilai"));
        unsafe {
            std::env::remove_var("KUNCI_UJI");
            std::env::remove_var("AGENT_ID");
        }
    }

    #[test]
    fn nilai_env_tidak_ditimpa_dotenv() {
        let dir = std::env::temp_dir().join("byva-config-test2");
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join(".env");
        std::fs::write(&path, "BYVA_UJI_ENV=tetap\n").unwrap();
        unsafe {
            std::env::set_var("BYVA_UJI_ENV", "asli");
            Config::load_dotenv(&path).unwrap();
            assert_eq!(std::env::var("BYVA_UJI_ENV").as_deref(), Ok("asli"));
            std::env::remove_var("BYVA_UJI_ENV");
        }
    }
}
