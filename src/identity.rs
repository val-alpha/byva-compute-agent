use serde::{Deserialize, Serialize};
use std::fmt;

use crate::error::{Error, Result};

const MAX_AGENT_ID_LEN: usize = 64;

#[derive(Debug, Clone, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(try_from = "String", into = "String")]
pub struct AgentId(String);

impl AgentId {
    pub fn new(value: impl Into<String>) -> Result<Self> {
        let value = value.into().trim().to_lowercase();
        if value.is_empty() {
            return Err(Error::Config("id agent tidak boleh kosong".into()));
        }
        if value.len() > MAX_AGENT_ID_LEN {
            return Err(Error::Config(format!(
                "id agent terlalu panjang (maksimal {MAX_AGENT_ID_LEN} karakter)"
            )));
        }
        if value.starts_with('-') || value.ends_with('-') {
            return Err(Error::Config(format!(
                "id agent '{value}' tidak boleh dimulai atau diakhiri tanda '-'"
            )));
        }
        if !value
            .chars()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-')
        {
            return Err(Error::Config(format!(
                "id agent '{value}' hanya boleh berisi huruf kecil, angka, dan tanda '-'"
            )));
        }
        Ok(Self(value))
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl fmt::Display for AgentId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

impl From<AgentId> for String {
    fn from(value: AgentId) -> Self {
        value.0
    }
}

impl TryFrom<String> for AgentId {
    type Error = Error;

    fn try_from(value: String) -> Result<Self> {
        Self::new(value)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn id_valid_diterima() {
        for id in ["agent-1", "agent-2", "byva-worker-10", "a"] {
            let parsed = AgentId::new(id).expect("harus valid");
            assert_eq!(parsed.as_str(), id);
        }
        assert_eq!(AgentId::new(" Agent-1 ").unwrap().as_str(), "agent-1");
    }

    #[test]
    fn id_tidak_valid_ditolak() {
        for id in ["", "  ", "Agent 1", "agent_1", "-agent", "agent-", "amanah#1"] {
            assert!(AgentId::new(id).is_err(), "'{id}' harusnya ditolak");
        }
        let panjang = "a".repeat(MAX_AGENT_ID_LEN + 1);
        assert!(AgentId::new(panjang).is_err());
    }
}
