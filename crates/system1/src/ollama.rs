//! Ollama HTTP client and configuration.
//!
//! `tev1:4b` is a *decision* model. It does not support `/api/chat`; requests
//! go to `POST /v1/systemone` with a shared state and typed questions. Model
//! discovery uses `GET /api/tags`, which also reports each model's
//! capabilities so the client can fail clearly when the configured model is
//! not decision-capable.

use std::time::Duration;

use async_trait::async_trait;
use reqwest::Url;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::error::Error;
use crate::systemone::{DecisionBackend, SystemOneRequest, SystemOneResponse};

pub const DEFAULT_MODEL: &str = "tev1:4b";
pub const DEFAULT_BASE_URL: &str = "http://127.0.0.1:11434";

#[derive(Debug, Clone)]
pub struct OllamaConfig {
    /// Ollama base URL, e.g. `http://127.0.0.1:11434`.
    pub base_url: String,
    /// Model tag, e.g. `tev1:4b`. Must advertise the `decision` capability.
    pub model: String,
    /// End-to-end request timeout.
    pub request_timeout: Duration,
    /// TCP connect timeout.
    pub connect_timeout: Duration,
    /// How long Ollama keeps the model loaded between calls.
    pub keep_alive: String,
}

impl Default for OllamaConfig {
    fn default() -> Self {
        Self {
            base_url: DEFAULT_BASE_URL.to_string(),
            model: DEFAULT_MODEL.to_string(),
            // Decision models score each question with a full forward pass.
            // On CPU-only machines a 4B model can take many minutes for the
            // five-question profile, so the default is deliberately generous.
            request_timeout: Duration::from_secs(1_800),
            connect_timeout: Duration::from_secs(3),
            keep_alive: "10m".to_string(),
        }
    }
}

impl OllamaConfig {
    /// Read overrides from the environment.
    ///
    /// Supported variables: `SYSTEM1_OLLAMA_URL` (falls back to `OLLAMA_HOST`),
    /// `SYSTEM1_MODEL`, `SYSTEM1_TIMEOUT_SECS`, and `SYSTEM1_KEEP_ALIVE`.
    pub fn from_env() -> Result<Self, Error> {
        let mut config = Self::default();

        if let Ok(url) = std::env::var("SYSTEM1_OLLAMA_URL")
            .or_else(|_| std::env::var("OLLAMA_HOST"))
            .map(|value| value.trim().to_string())
            && !url.is_empty()
        {
            config.base_url = normalize_base_url(&url);
        }
        if let Ok(model) = std::env::var("SYSTEM1_MODEL")
            && !model.trim().is_empty()
        {
            config.model = model.trim().to_string();
        }
        if let Ok(value) = std::env::var("SYSTEM1_TIMEOUT_SECS") {
            match value.trim().parse::<u64>() {
                Ok(seconds) => {
                    config.request_timeout = Duration::from_secs(seconds.clamp(1, 3_600))
                }
                Err(_) => {
                    return Err(Error::Config(format!(
                        "SYSTEM1_TIMEOUT_SECS is not an integer: {value}"
                    )));
                }
            }
        }
        if let Ok(value) = std::env::var("SYSTEM1_KEEP_ALIVE")
            && !value.trim().is_empty()
        {
            config.keep_alive = value.trim().to_string();
        }

        config.validate()?;
        Ok(config)
    }

    fn validate(&mut self) -> Result<(), Error> {
        if self.model.trim().is_empty() {
            return Err(Error::Config("model must not be empty".to_string()));
        }
        if self.keep_alive.trim().is_empty() {
            return Err(Error::Config("keep_alive must not be empty".to_string()));
        }
        self.base_url = normalize_base_url(&self.base_url);
        let url = Url::parse(&self.base_url)
            .map_err(|error| Error::Config(format!("invalid Ollama URL: {error}")))?;
        if !matches!(url.scheme(), "http" | "https") {
            return Err(Error::Config(
                "Ollama URL must use http:// or https://".to_string(),
            ));
        }
        if self.request_timeout.is_zero() {
            return Err(Error::Config(
                "request timeout must be positive".to_string(),
            ));
        }
        Ok(())
    }
}

fn normalize_base_url(raw: &str) -> String {
    let trimmed = raw.trim().trim_end_matches('/');
    let with_scheme = if trimmed.starts_with("http://") || trimmed.starts_with("https://") {
        trimmed.to_string()
    } else {
        format!("http://{trimmed}")
    };
    with_scheme.replace("://0.0.0.0", "://127.0.0.1")
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Health {
    pub base_url: String,
    pub model: String,
    pub model_present: bool,
    pub models: Vec<String>,
    /// Capabilities reported by `/api/tags` for the configured model.
    pub capabilities: Vec<String>,
    /// `Some(true)` when the model advertises `decision`; `None` when an older
    /// server reports no capabilities, so the caller may still try.
    pub decision_capable: Option<bool>,
}

pub struct OllamaClient {
    config: OllamaConfig,
    http: reqwest::Client,
    systemone_url: String,
    tags_url: String,
}

impl std::fmt::Debug for OllamaClient {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("OllamaClient")
            .field("base_url", &self.config.base_url)
            .field("model", &self.config.model)
            .finish()
    }
}

impl OllamaClient {
    pub fn new(mut config: OllamaConfig) -> Result<Self, Error> {
        config.validate()?;

        let http = reqwest::Client::builder()
            .connect_timeout(config.connect_timeout)
            .timeout(config.request_timeout)
            .user_agent(concat!("system1/", env!("CARGO_PKG_VERSION")))
            .build()
            .map_err(|error| Error::Config(format!("failed to build HTTP client: {error}")))?;

        let base = config.base_url.trim_end_matches('/');
        let systemone_url = format!("{base}/v1/systemone");
        let tags_url = format!("{base}/api/tags");

        Ok(Self {
            config,
            http,
            systemone_url,
            tags_url,
        })
    }

    pub fn from_env() -> Result<Self, Error> {
        Self::new(OllamaConfig::from_env()?)
    }

    pub fn config(&self) -> &OllamaConfig {
        &self.config
    }

    pub fn model(&self) -> &str {
        &self.config.model
    }

    /// Check connectivity, whether the configured model is installed, and
    /// whether it advertises the `decision` capability.
    pub async fn health(&self) -> Result<Health, Error> {
        let response = self
            .http
            .get(&self.tags_url)
            .send()
            .await
            .map_err(|error| self.transport_error(error))?;
        let status = response.status();
        let body = response
            .text()
            .await
            .map_err(|error| self.transport_error(error))?;

        if !status.is_success() {
            return Err(Error::HttpStatus {
                status: status.as_u16(),
                body: truncate(&body, 1_200),
            });
        }

        let parsed: TagsResponse = serde_json::from_str(&body).map_err(|error| {
            Error::InvalidResponse(format!("{error}; response began: {}", truncate(&body, 300)))
        })?;

        let mut names = Vec::new();
        let mut matching_capabilities = None;
        for model in parsed.models {
            let TagModel {
                name,
                model: model_name,
                capabilities,
            } = model;
            let Some(name) = name.or(model_name) else {
                continue;
            };
            if model_matches(&name, &self.config.model) {
                matching_capabilities = Some(capabilities);
            }
            names.push(name);
        }

        let model_present = matching_capabilities.is_some();
        let capabilities = matching_capabilities.unwrap_or_default();
        let decision_capable = decision_capability(&capabilities);

        Ok(Health {
            base_url: self.config.base_url.clone(),
            model: self.config.model.clone(),
            model_present,
            models: names,
            capabilities,
            decision_capable,
        })
    }

    /// Return the health report, or a clear error when the model is missing or
    /// cannot answer System One questions.
    pub async fn ensure_model(&self) -> Result<Health, Error> {
        let health = self.health().await?;
        if !health.model_present {
            return Err(Error::ModelMissing(self.config.model.clone()));
        }
        if health.decision_capable == Some(false) {
            return Err(Error::UnsupportedModel {
                model: self.config.model.clone(),
                capabilities: health.capabilities.clone(),
            });
        }
        Ok(health)
    }

    fn request_body(&self, request: &SystemOneRequest) -> Result<Value, Error> {
        let mut body = serde_json::to_value(request)
            .map_err(|error| Error::InvalidRequest(error.to_string()))?;
        let object = body.as_object_mut().ok_or_else(|| {
            Error::InvalidRequest("System One request did not serialize to an object".to_string())
        })?;
        object.insert("model".to_string(), json!(self.config.model));
        if !object.contains_key("keep_alive") {
            object.insert("keep_alive".to_string(), json!(self.config.keep_alive));
        }
        Ok(body)
    }

    fn transport_error(&self, error: reqwest::Error) -> Error {
        if error.is_connect() || error.is_timeout() {
            Error::Unreachable {
                url: self.config.base_url.clone(),
                source: error,
            }
        } else {
            Error::Request(error)
        }
    }
}

#[async_trait]
impl DecisionBackend for OllamaClient {
    fn model(&self) -> &str {
        &self.config.model
    }

    async fn answer(&self, request: &SystemOneRequest) -> Result<SystemOneResponse, Error> {
        let body = self.request_body(request)?;
        let response = self
            .http
            .post(&self.systemone_url)
            .json(&body)
            .send()
            .await
            .map_err(|error| self.transport_error(error))?;
        let status = response.status();
        let text = response
            .text()
            .await
            .map_err(|error| self.transport_error(error))?;

        if !status.is_success() {
            if status.as_u16() == 404 {
                return Err(Error::ModelMissing(self.config.model.clone()));
            }
            return Err(Error::HttpStatus {
                status: status.as_u16(),
                body: truncate(&text, 1_200),
            });
        }

        let parsed: SystemOneResponse = serde_json::from_str(&text).map_err(|error| {
            Error::InvalidResponse(format!("{error}; response began: {}", truncate(&text, 300)))
        })?;
        if parsed.answers.is_empty() {
            return Err(Error::EmptyResponse);
        }
        Ok(parsed)
    }
}

fn decision_capability(capabilities: &[String]) -> Option<bool> {
    if capabilities.is_empty() {
        None
    } else {
        Some(
            capabilities
                .iter()
                .any(|capability| capability.eq_ignore_ascii_case("decision")),
        )
    }
}

fn model_matches(candidate: &str, wanted: &str) -> bool {
    fn normalize(name: &str) -> &str {
        name.trim().strip_suffix(":latest").unwrap_or(name.trim())
    }
    normalize(candidate).eq_ignore_ascii_case(normalize(wanted))
}

fn truncate(text: &str, limit: usize) -> String {
    let mut output: String = text.chars().take(limit).collect();
    if text.chars().count() > limit {
        output.push('…');
    }
    output
}

#[derive(Debug, Deserialize)]
struct TagsResponse {
    #[serde(default)]
    models: Vec<TagModel>,
}

#[derive(Debug, Deserialize)]
struct TagModel {
    #[serde(default)]
    name: Option<String>,
    #[serde(default)]
    model: Option<String>,
    #[serde(default)]
    capabilities: Vec<String>,
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;

    use super::*;
    use crate::systemone::{Question, SystemOneRequest};

    #[test]
    fn normalizes_hosts() {
        assert_eq!(
            normalize_base_url("127.0.0.1:11434"),
            "http://127.0.0.1:11434"
        );
        assert_eq!(
            normalize_base_url("http://0.0.0.0:11434/"),
            "http://127.0.0.1:11434"
        );
    }

    #[test]
    fn matches_latest_suffix() {
        assert!(model_matches("tev1:4b", "tev1:4b"));
        assert!(model_matches("tev1:4b:latest", "tev1:4b"));
        assert!(!model_matches("llama3:8b", "tev1:4b"));
    }

    #[test]
    fn request_body_injects_model_and_keep_alive() {
        let client = OllamaClient::new(OllamaConfig::default()).unwrap();
        let request = SystemOneRequest::new(
            json!({"symbol": "BTCUSDT"}),
            BTreeMap::from([(
                "action".to_string(),
                Question::choice("Pick", [("buy", "Long"), ("hold", "Wait")]),
            )]),
        );
        let body = client.request_body(&request).unwrap();
        assert_eq!(body["model"], DEFAULT_MODEL);
        assert_eq!(body["keep_alive"], "10m");
        assert_eq!(body["state"]["symbol"], "BTCUSDT");
        assert_eq!(body["questions"]["action"]["type"], "choice");
    }

    #[test]
    fn classifies_decision_capability() {
        assert_eq!(decision_capability(&[]), None);
        assert_eq!(decision_capability(&["decision".to_string()]), Some(true));
        assert_eq!(
            decision_capability(&["completion".to_string(), "tools".to_string()]),
            Some(false)
        );
    }

    #[test]
    fn reads_capabilities_from_tags() {
        let body = r#"{
            "models": [
                {"name": "tev1:4b", "capabilities": ["decision"]},
                {"name": "qwen3.5:4b", "capabilities": ["completion", "tools"]}
            ]
        }"#;
        let parsed: TagsResponse = serde_json::from_str(body).unwrap();
        assert_eq!(parsed.models.len(), 2);
        assert_eq!(parsed.models[0].capabilities, vec!["decision"]);
    }
}
