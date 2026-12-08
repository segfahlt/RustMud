use super::*;

/// Runs queued AI calls in the background; each reply comes back on the
/// channel the main loop listens to.
pub(super) struct AiRunner {
    client: reqwest::Client,
    cfg:    Arc<AiConfig>,
    counts: Arc<Mutex<DailyCounts>>,
}

impl AiRunner {
    pub(super) fn new(cfg: AiConfig) -> Self {
        AiRunner { client: reqwest::Client::new(), cfg: Arc::new(cfg), counts: Arc::default() }
    }

    pub(super) fn start(&self, state: &mut GameState, tx: &tokio::sync::mpsc::Sender<AiReply>) {
        for req in std::mem::take(&mut state.ai_queue) {
            let (client, cfg, counts, tx) = (self.client.clone(), self.cfg.clone(), self.counts.clone(), tx.clone());
            tokio::spawn(async move {
                let reply = rustmud::ai::call(&client, &cfg, &counts, req).await;
                let _ = tx.send(reply).await;
            });
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    
    

    #[tokio::test]
    async fn the_ai_runner_sends_every_queued_request_back_as_a_reply() {
        let runner = AiRunner::new(AiConfig::default());
        let mut state = GameState::new(World::new());
        for character_id in ["a", "b"] {
            state.ai_queue.push(rustmud::ai::AiRequest {
                use_name: "missing".into(), client_id: 1, character_id: character_id.into(),
                purpose: rustmud::ai::Purpose::InitialDescription, system: String::new(), user: String::new(),
            });
        }
        let (tx, mut rx) = tokio::sync::mpsc::channel(4);
        runner.start(&mut state, &tx);
        assert!(state.ai_queue.is_empty());
        let mut got = [rx.recv().await.unwrap(), rx.recv().await.unwrap()];
        got.sort_by(|x, y| x.character_id.cmp(&y.character_id));
        assert_eq!(got[0].character_id, "a");
        assert_eq!(got[1].result, Err("use not configured".to_string()), "no network call for an unknown use");
    }
}
