use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};

use crate::client::BrainClient;
use crate::error::{Error, Result};
use crate::identity::AgentId;
use crate::messaging::TAG_APP;

pub const TAG_MEMORY: &str = "memori";
const MAX_KEY_LEN: usize = 96;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct MemoryEntry {
    pub version: u32,
    pub key: String,
    pub value: String,
    pub updated_by: AgentId,
    pub updated_at: DateTime<Utc>,
}

impl MemoryEntry {
    pub fn to_note_content(&self) -> String {
        serde_json::to_string_pretty(self).expect("memori selalu bisa diserialisasi")
    }
}

pub fn note_title_for_key(key: &str) -> String {
    format!("Memori/{key}")
}

pub fn validate_key(key: &str) -> Result<String> {
    let key = key.trim();
    if key.is_empty() {
        return Err(Error::Config("kunci memori tidak boleh kosong".into()));
    }
    if key.len() > MAX_KEY_LEN {
        return Err(Error::Config(format!(
            "kunci memori terlalu panjang (maksimal {MAX_KEY_LEN} karakter)"
        )));
    }
    if !key
        .chars()
        .all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '-'))
    {
        return Err(Error::Config(format!(
            "kunci memori '{key}' hanya boleh berisi huruf, angka, '.', '_', dan '-'"
        )));
    }
    Ok(key.to_string())
}

pub async fn set_value(
    client: &BrainClient,
    key: &str,
    value: &str,
    updated_by: &AgentId,
) -> Result<String> {
    let key = validate_key(key)?;
    let entry = MemoryEntry {
        version: 1,
        key: key.clone(),
        value: value.to_string(),
        updated_by: updated_by.clone(),
        updated_at: Utc::now(),
    };
    let title = note_title_for_key(&key);
    client
        .write_note(&title, &entry.to_note_content(), &[TAG_APP.into(), TAG_MEMORY.into()])
        .await?;
    tracing::info!("memori '{key}' diperbarui oleh {updated_by}");
    Ok(key)
}

pub async fn get_value(client: &BrainClient, key: &str) -> Result<Option<MemoryEntry>> {
    let key = validate_key(key)?;
    let title = note_title_for_key(&key);
    let note = match client.read_note(&title).await {
        Ok(note) => note,
        Err(e) => {
            if let Error::Tool { .. } = e {
                return Ok(None);
            }
            return Err(e);
        }
    };
    let entry: MemoryEntry = serde_json::from_str(&note.content)
        .map_err(|e| Error::Parse(format!("memori '{key}' tidak valid: {e}")))?;
    Ok(Some(entry))
}

pub async fn delete_value(client: &BrainClient, key: &str) -> Result<bool> {
    let key = validate_key(key)?;
    client.delete_note(&note_title_for_key(&key)).await
}

#[derive(Debug, Clone)]
pub struct MemoryListing {
    pub key: String,
    pub updated_by: Option<String>,
    pub updated_at: Option<String>,
}

pub async fn list_keys(client: &BrainClient) -> Result<Vec<MemoryListing>> {
    let summaries = client.list_notes(Some(TAG_MEMORY)).await?;
    let mut keys = Vec::with_capacity(summaries.len());
    for summary in summaries {
        let Some(rest) = summary.title.strip_prefix("Memori/") else {
            continue;
        };
        let entry = match client.read_note(&summary.title).await {
            Ok(note) => serde_json::from_str::<MemoryEntry>(&note.content).ok(),
            Err(_) => None,
        };
        keys.push(MemoryListing {
            key: rest.to_string(),
            updated_by: entry.as_ref().map(|e| e.updated_by.to_string()),
            updated_at: entry
                .as_ref()
                .map(|e| e.updated_at.to_rfc3339())
                .or(summary.updated_at),
        });
    }
    keys.sort_by(|a, b| a.key.cmp(&b.key));
    Ok(keys)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn kunci_valid_diterima() {
        for key in ["status-server", "ip.node.2", "KUNCI1", "a-b_c.d"] {
            assert!(validate_key(key).is_ok(), "'{key}' harusnya valid");
        }
    }

    #[test]
    fn kunci_tidak_valid_ditolak() {
        for key in ["", "  ", "ada spasi", "sl/ash", "kunci#1"] {
            assert!(validate_key(key).is_err(), "'{key}' harusnya ditolak");
        }
        assert!(validate_key(&"a".repeat(MAX_KEY_LEN + 1)).is_err());
    }

    #[test]
    fn judul_catatan_memori() {
        assert_eq!(note_title_for_key("status-server"), "Memori/status-server");
    }

    #[test]
    fn putar_balik_entri_memori() {
        let entry = MemoryEntry {
            version: 1,
            key: "suhu".into(),
            value: "27.5".into(),
            updated_by: AgentId::new("agent-1").unwrap(),
            updated_at: Utc::now(),
        };
        let parsed: MemoryEntry = serde_json::from_str(&entry.to_note_content()).unwrap();
        assert_eq!(parsed.value, "27.5");
        assert_eq!(parsed.updated_by.as_str(), "agent-1");
    }
}
