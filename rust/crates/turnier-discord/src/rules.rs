use std::time::{Duration, Instant};

use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use tokio::sync::Mutex;
use turnier_config::Config;

const CACHE_TTL: Duration = Duration::from_secs(300);
const FAILURE_TTL: Duration = Duration::from_secs(60);
const PAGE_SIZE: usize = 100;
const MAX_PAGES: usize = 10;

#[derive(Debug, Clone, Serialize)]
pub struct RulesResponse {
    pub markdown: Option<String>,
    pub fetched_at: Option<DateTime<Utc>>,
    pub stale: bool,
    pub discord_url: String,
}

#[derive(Clone)]
struct Document {
    markdown: String,
    fetched_at: DateTime<Utc>,
}

#[derive(Default)]
struct CacheState {
    last_good: Option<Document>,
    next_attempt: Option<Instant>,
    stale: bool,
}

#[derive(Deserialize)]
struct Message {
    id: String,
    content: String,
    #[serde(rename = "type")]
    kind: u8,
}

pub struct RulesCache {
    client: Option<reqwest::Client>,
    token: String,
    endpoint: String,
    discord_url: String,
    request_timeout: Duration,
    state: Mutex<CacheState>,
}

impl RulesCache {
    pub fn from_config(config: &Config) -> Self {
        let request_timeout = Duration::from_secs(config.network.steam_discord_request_seconds);
        let client = reqwest::Client::builder()
            .no_proxy()
            .timeout(request_timeout)
            .redirect(reqwest::redirect::Policy::none())
            .build()
            .ok();
        let channel = config.discord_rules_channel_id;
        let endpoint = format!(
            "{}/channels/{channel}/messages",
            config.steam.discord_api_base_url.trim_end_matches('/')
        );
        Self {
            client,
            token: config.discord_bot_token.clone(),
            endpoint,
            discord_url: format!(
                "https://discord.com/channels/{}/{channel}",
                config.discord_guild_id
            ),
            request_timeout,
            state: Mutex::new(CacheState::default()),
        }
    }

    pub async fn get(&self) -> RulesResponse {
        let mut state = self.state.lock().await;
        if state.next_attempt.is_none_or(|next| Instant::now() >= next) {
            let fetched = tokio::time::timeout(self.request_timeout, self.fetch())
                .await
                .map_err(|_| "request timed out".to_string())
                .and_then(|result| result);
            match fetched {
                Ok(markdown) => {
                    state.last_good = Some(Document {
                        markdown,
                        fetched_at: Utc::now(),
                    });
                    state.stale = false;
                    state.next_attempt = Some(Instant::now() + CACHE_TTL);
                }
                Err(reason) => {
                    tracing::warn!(
                        reason,
                        cached = state.last_good.is_some(),
                        "Discord rules refresh failed"
                    );
                    state.stale = state.last_good.is_some();
                    state.next_attempt = Some(Instant::now() + FAILURE_TTL);
                }
            }
        }
        RulesResponse {
            markdown: state
                .last_good
                .as_ref()
                .map(|document| document.markdown.clone()),
            fetched_at: state.last_good.as_ref().map(|document| document.fetched_at),
            stale: state.stale,
            discord_url: self.discord_url.clone(),
        }
    }

    async fn fetch(&self) -> Result<String, String> {
        let client = self.client.as_ref().ok_or("HTTP client unavailable")?;
        if self.token.trim().is_empty() {
            return Err("Discord bot token not configured".to_string());
        }
        let mut before: Option<u64> = None;
        let mut messages = Vec::new();
        for _ in 0..MAX_PAGES {
            let mut request = client
                .get(&self.endpoint)
                .header("Authorization", format!("Bot {}", self.token))
                .query(&[("limit", PAGE_SIZE.to_string())]);
            if let Some(id) = before {
                request = request.query(&[("before", id.to_string())]);
            }
            let response = request.send().await.map_err(|_| "Discord request failed")?;
            if !response.status().is_success() {
                return Err(format!(
                    "Discord returned HTTP {}",
                    response.status().as_u16()
                ));
            }
            let page: Vec<Message> = response
                .json()
                .await
                .map_err(|_| "Invalid Discord message response")?;
            let page_len = page.len();
            let mut oldest = None;
            for message in page {
                let id = message
                    .id
                    .parse::<u64>()
                    .map_err(|_| "Invalid Discord message ID")?;
                oldest = Some(oldest.map_or(id, |current: u64| current.min(id)));
                if matches!(message.kind, 0 | 19) && !message.content.trim().is_empty() {
                    messages.push((id, message.content));
                }
            }
            if page_len < PAGE_SIZE {
                messages.sort_unstable_by_key(|(id, _)| *id);
                messages.dedup_by_key(|(id, _)| *id);
                let markdown = messages
                    .into_iter()
                    .map(|(_, content)| content)
                    .collect::<Vec<_>>()
                    .join("\n\n");
                if markdown.trim().is_empty() {
                    return Err("Discord rules channel contains no text".to_string());
                }
                return Ok(markdown);
            }
            if oldest.is_none() || before.is_some_and(|id| oldest.is_some_and(|old| old >= id)) {
                return Err("Discord pagination did not advance".to_string());
            }
            before = oldest;
        }
        Err("Discord rules channel exceeds the bounded history".to_string())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use axum::{
        extract::State,
        http::StatusCode,
        response::{IntoResponse, Response},
        routing::get,
        Json, Router,
    };
    use serde_json::json;
    use std::sync::{
        atomic::{AtomicBool, AtomicUsize, Ordering},
        Arc,
    };

    #[derive(Default)]
    struct MockDiscord {
        fail: AtomicBool,
        calls: AtomicUsize,
    }

    async fn messages(State(state): State<Arc<MockDiscord>>) -> Response {
        state.calls.fetch_add(1, Ordering::SeqCst);
        if state.fail.load(Ordering::SeqCst) {
            return StatusCode::SERVICE_UNAVAILABLE.into_response();
        }
        Json(json!([
            {"id":"30","content":"## 2 Zweiter Abschnitt","type":0},
            {"id":"20","content":"","type":0},
            {"id":"10","content":"# Regeln\n\n## 1 Allgemeines","type":0}
        ]))
        .into_response()
    }

    #[tokio::test]
    async fn rules_are_ordered_cached_and_last_good_survives_failure() {
        let mock = Arc::new(MockDiscord::default());
        let app = Router::new()
            .route("/channels/{id}/messages", get(messages))
            .with_state(mock.clone());
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let server = tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
        let defaults = Config::default();
        let config = Config {
            discord_bot_token: "test-only".into(),
            steam: turnier_config::SteamConfig {
                discord_api_base_url: format!("http://{addr}"),
                ..defaults.steam
            },
            ..defaults
        };
        let cache = RulesCache::from_config(&config);

        let first = cache.get().await;
        assert_eq!(
            first.markdown.as_deref(),
            Some("# Regeln\n\n## 1 Allgemeines\n\n## 2 Zweiter Abschnitt")
        );
        assert!(!first.stale);
        assert!(first.fetched_at.is_some());
        assert_eq!(cache.get().await.markdown, first.markdown);
        assert_eq!(mock.calls.load(Ordering::SeqCst), 1);

        mock.fail.store(true, Ordering::SeqCst);
        cache.state.lock().await.next_attempt = None;
        let stale = cache.get().await;
        assert!(stale.stale);
        assert_eq!(stale.markdown, first.markdown);
        assert_eq!(stale.fetched_at, first.fetched_at);
        assert_eq!(cache.get().await.markdown, first.markdown);
        assert_eq!(mock.calls.load(Ordering::SeqCst), 2);

        let empty = RulesCache::from_config(&config).get().await;
        assert!(empty.markdown.is_none());
        assert!(empty.fetched_at.is_none());
        assert!(empty
            .discord_url
            .contains(&config.discord_rules_channel_id.to_string()));
        server.abort();
    }
}
