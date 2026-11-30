pub mod receive;
pub mod send;
pub mod status;

use std::sync::atomic::AtomicBool;
use std::sync::Arc;

use crate::client::BrainClient;
use crate::config::Config;
use crate::health::HealthState;

pub struct Ctx {
    pub config: Config,
    pub client: BrainClient,
    pub health: Arc<HealthState>,
    pub connected: Arc<AtomicBool>,
}

impl Ctx {
    pub fn new(config: Config) -> Self {
        let health = Arc::new(HealthState::new());
        let client = BrainClient::new(config.clone(), health.clone());
        Self {
            config,
            client,
            health,
            connected: Arc::new(AtomicBool::new(false)),
        }
    }

    pub async fn shutdown(&self) {
        self.client.disconnect().await;
    }
}
