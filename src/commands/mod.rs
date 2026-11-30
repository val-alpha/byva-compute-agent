pub mod receive;
pub mod send;
pub mod status;

use std::sync::atomic::AtomicBool;
use std::sync::Arc;

use crate::client::BrainClient;
use crate::config::Config;
use crate::error::Result;
use crate::health::HealthState;
use crate::runner::JobRunner;

pub struct Ctx {
    pub config: Config,
    pub client: Arc<BrainClient>,
    pub health: Arc<HealthState>,
    pub connected: Arc<AtomicBool>,
    pub runner: Option<Arc<JobRunner>>,
}

impl Ctx {
    pub fn new(config: Config) -> Self {
        let health = Arc::new(HealthState::new());
        let client = Arc::new(BrainClient::new(config.clone(), health.clone()));
        Self {
            config,
            client,
            health,
            connected: Arc::new(AtomicBool::new(false)),
            runner: None,
        }
    }

    pub fn attach_runner(&mut self) -> Result<()> {
        if self.config.train_runner_cmd.is_some() && self.runner.is_none() {
            let runner = JobRunner::new(&self.config, Some(self.client.clone()))?;
            self.runner = Some(Arc::new(runner));
        }
        Ok(())
    }

    pub async fn shutdown(&self) {
        if let Some(runner) = &self.runner {
            runner.shutdown().await;
        }
        self.client.disconnect().await;
    }
}
