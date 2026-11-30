use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use uuid::Uuid;

use crate::client::BrainClient;
use crate::error::{Error, Result};
use crate::identity::AgentId;

pub const TAG_APP: &str = "byva-compute-agent";
pub const TAG_MESSAGE: &str = "pesan";

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum MessageKind {
    Chat,
    Ack,
}

impl MessageKind {
    pub fn tag(&self) -> String {
        format!("kind-{}", self_tag(self))
    }
}

fn self_tag(kind: &MessageKind) -> &'static str {
    match kind {
        MessageKind::Chat => "chat",
        MessageKind::Ack => "ack",
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Message {
    pub version: u32,
    pub id: Uuid,
    pub kind: MessageKind,
    pub from: AgentId,
    pub to: AgentId,
    pub sent_at: DateTime<Utc>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reply_to: Option<Uuid>,
    pub body: String,
}

impl Message {
    pub fn new_chat(from: AgentId, to: AgentId, body: impl Into<String>) -> Self {
        Self {
            version: 1,
            id: Uuid::new_v4(),
            kind: MessageKind::Chat,
            from,
            to,
            sent_at: Utc::now(),
            reply_to: None,
            body: body.into(),
        }
    }

    pub fn reply(mut self, body: impl Into<String>) -> Self {
        self.reply_to = Some(self.id);
        self.id = Uuid::new_v4();
        self.body = body.into();
        self
    }

    pub fn note_title(&self) -> String {
        format!("Pesan/{}", self.id)
    }

    pub fn to_note_content(&self) -> String {
        serde_json::to_string_pretty(self).expect("pesan selalu bisa diserialisasi")
    }

    pub fn to_tags(&self) -> Vec<String> {
        vec![
            TAG_APP.to_string(),
            TAG_MESSAGE.to_string(),
            format!("to-{}", self.to),
            format!("from-{}", self.from),
            self.kind.tag(),
        ]
    }

    pub fn parse(raw: &str) -> Result<Self> {
        let message: Message = serde_json::from_str(raw)
            .map_err(|e| Error::Parse(format!("envelope pesan tidak valid: {e}")))?;
        if message.version != 1 {
            return Err(Error::Parse(format!(
                "versi pesan {} tidak didukung",
                message.version
            )));
        }
        Ok(message)
    }
}

pub fn note_title_for_message(id: Uuid) -> String {
    format!("Pesan/{id}")
}

pub async fn send_message(client: &BrainClient, message: &Message) -> Result<Uuid> {
    client
        .write_note(&message.note_title(), &message.to_note_content(), &message.to_tags())
        .await?;
    tracing::info!(
        "pesan {} dikirim: {} -> {}",
        message.id,
        message.from,
        message.to
    );
    Ok(message.id)
}

#[derive(Debug)]
pub struct InboxItem {
    pub title: String,
    pub message: Option<Message>,
}

pub async fn fetch_inbox(client: &BrainClient, agent: &AgentId) -> Result<Vec<InboxItem>> {
    let tag = format!("to-{agent}");
    let summaries = client.list_notes(Some(&tag)).await?;
    let mut items = Vec::with_capacity(summaries.len());
    for summary in summaries {
        match client.read_note(&summary.title).await {
            Ok(note) if note.tags.iter().any(|tag| tag == crate::tasks::TAG_TASK) => {
                tracing::debug!("catatan tugas '{}' dilewati dari kotak masuk pesan", summary.title);
            }
            Ok(note) => {
                let message = match Message::parse(&note.content) {
                    Ok(message) => Some(message),
                    Err(e) => {
                        tracing::warn!(
                            "catatan '{}' dilewati karena {}: {}",
                            summary.title,
                            e,
                            first_line(&note.content)
                        );
                        None
                    }
                };
                items.push(InboxItem {
                    title: summary.title,
                    message,
                });
            }
            Err(e) => {
                tracing::warn!("gagal membaca catatan '{}': {e}", summary.title);
                items.push(InboxItem {
                    title: summary.title,
                    message: None,
                });
            }
        }
    }
    Ok(items)
}

pub async fn acknowledge(client: &BrainClient, note_title: &str) -> Result<()> {
    client.delete_note(note_title).await.map(|_| ())
}

fn first_line(text: &str) -> String {
    text.lines().next().unwrap_or("").chars().take(80).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn serialisasi_deserialisasi_putar_balik() {
        let message = Message::new_chat(
            AgentId::new("agent-1").unwrap(),
            AgentId::new("agent-2").unwrap(),
            "halo dari agent 1",
        );
        let raw = message.to_note_content();
        let parsed = Message::parse(&raw).unwrap();
        assert_eq!(parsed.id, message.id);
        assert_eq!(parsed.from, message.from);
        assert_eq!(parsed.to, message.to);
        assert_eq!(parsed.body, "halo dari agent 1");
        assert_eq!(parsed.kind, MessageKind::Chat);
    }

    #[test]
    fn parse_pesan_rusak_ditolak() {
        assert!(Message::parse("bukan json").is_err());
        assert!(Message::parse("{\"version\": 99}").is_err());
    }

    #[test]
    fn format_judul_catatan_deterministik() {
        let id = Uuid::nil();
        assert_eq!(note_title_for_message(id), "Pesan/00000000-0000-0000-0000-000000000000");
    }

    #[test]
    fn tag_pesan_lengkap() {
        let message = Message::new_chat(
            AgentId::new("agent-1").unwrap(),
            AgentId::new("agent-2").unwrap(),
            "tes",
        );
        let tags = message.to_tags();
        assert!(tags.contains(&"byva-compute-agent".to_string()));
        assert!(tags.contains(&"pesan".to_string()));
        assert!(tags.contains(&"to-agent-2".to_string()));
        assert!(tags.contains(&"from-agent-1".to_string()));
        assert!(tags.contains(&"kind-chat".to_string()));
    }

    #[test]
    fn balasan_menautkan_pesan_asal() {
        let message = Message::new_chat(
            AgentId::new("agent-2").unwrap(),
            AgentId::new("agent-1").unwrap(),
            "pertama",
        );
        let asal = message.id;
        let balasan = message.reply("terima kasih");
        assert_eq!(balasan.reply_to, Some(asal));
        assert_ne!(balasan.id, asal);
        assert_eq!(balasan.from.as_str(), "agent-2");
        assert_eq!(balasan.to.as_str(), "agent-1");
    }
}
