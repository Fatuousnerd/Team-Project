//! Types and backend trait for Ollama's System One decision endpoint.
//!
//! `tev1:4b` is a *decision* model: it does not generate chat text. It answers
//! typed questions (`choice`, `noul`, `score`) about a supplied state. The
//! engine asks a four-way action choice, a yes/no edge question, and three
//! score questions (sizing, stop, target), then maps the answers into a
//! trading decision.

use std::collections::BTreeMap;

use async_trait::async_trait;
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::error::Error;

/// A request to `POST /v1/systemone`. The model name is supplied by the
/// backend so a request can be reused with a different backend in tests.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SystemOneRequest {
    /// Text or JSON object containing everything the model may reason about.
    pub state: Value,
    /// Named questions. Tev1 accepts up to 24 choice candidates per question.
    pub questions: BTreeMap<String, Question>,
    /// Optional `keep_alive` override. The client falls back to its config.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub keep_alive: Option<String>,
}

impl SystemOneRequest {
    pub fn new(state: Value, questions: BTreeMap<String, Question>) -> Self {
        Self {
            state,
            questions,
            keep_alive: None,
        }
    }
}

/// A typed question. Serialized with an internal `"type"` tag:
/// `{"type":"choice","instructions":"...","criteria":{...}}`.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "lowercase")]
pub enum Question {
    Choice {
        instructions: String,
        /// Option key -> description. `None` serializes as a bare label.
        criteria: BTreeMap<String, Option<String>>,
    },
    Noul {
        instructions: String,
        #[serde(skip_serializing_if = "Option::is_none")]
        criteria: Option<NoulCriteria>,
    },
    Score {
        instructions: String,
        /// Ordered lowest -> highest; 2-10 entries.
        criteria: Vec<String>,
    },
}

impl Question {
    pub fn choice(
        instructions: impl Into<String>,
        criteria: impl IntoIterator<Item = (impl Into<String>, impl Into<String>)>,
    ) -> Self {
        Self::Choice {
            instructions: instructions.into(),
            criteria: criteria
                .into_iter()
                .map(|(key, description)| (key.into(), Some(description.into())))
                .collect(),
        }
    }

    pub fn score(
        instructions: impl Into<String>,
        criteria: impl IntoIterator<Item = impl Into<String>>,
    ) -> Self {
        Self::Score {
            instructions: instructions.into(),
            criteria: criteria.into_iter().map(Into::into).collect(),
        }
    }

    pub fn noul(
        instructions: impl Into<String>,
        false_description: impl Into<String>,
        true_description: impl Into<String>,
    ) -> Self {
        Self::Noul {
            instructions: instructions.into(),
            criteria: Some(NoulCriteria {
                false_description: false_description.into(),
                true_description: true_description.into(),
            }),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct NoulCriteria {
    #[serde(rename = "false")]
    pub false_description: String,
    #[serde(rename = "true")]
    pub true_description: String,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct SystemOneResponse {
    #[serde(default)]
    pub model: String,
    #[serde(default)]
    pub answers: BTreeMap<String, Answer>,
    #[serde(default)]
    pub usage: Usage,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct Usage {
    #[serde(default)]
    pub input_tokens: u64,
    #[serde(default)]
    pub output_tokens: u64,
}

/// A typed answer. The tag matches the question type.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "lowercase")]
pub enum Answer {
    Choice {
        choice: String,
        /// Option key -> probability, normalized across the candidates.
        #[serde(default)]
        probabilities: BTreeMap<String, f64>,
        /// Distribution concentration (`1 - H(p)/ln(N)`), not calibrated
        /// correctness. The engine uses the chosen option's probability.
        #[serde(default)]
        confidence: f64,
    },
    Noul {
        /// Probability of `true` among the false/true candidates.
        #[serde(default)]
        noul: f64,
    },
    Score {
        /// Probability-weighted average of the zero-based criteria indices.
        #[serde(default)]
        score: f64,
        #[serde(default)]
        legend: BTreeMap<String, String>,
        #[serde(default)]
        probabilities: BTreeMap<String, f64>,
        #[serde(default)]
        confidence: f64,
    },
}

impl Answer {
    pub fn as_choice(&self) -> Option<(&str, &BTreeMap<String, f64>, f64)> {
        match self {
            Self::Choice {
                choice,
                probabilities,
                confidence,
            } => Some((choice.as_str(), probabilities, *confidence)),
            _ => None,
        }
    }

    pub fn as_noul(&self) -> Option<f64> {
        match self {
            Self::Noul { noul } => Some(*noul),
            _ => None,
        }
    }

    pub fn as_score(&self) -> Option<f64> {
        match self {
            Self::Score { score, .. } => Some(*score),
            _ => None,
        }
    }
}

/// Backend abstraction so retry and guardrail behavior can be tested without a
/// running Ollama instance.
#[async_trait]
pub trait DecisionBackend: Send + Sync {
    /// Model identifier used for logs and [`crate::DecisionOutcome::model`].
    fn model(&self) -> &str;

    /// Answer the request with the configured decision model.
    async fn answer(&self, request: &SystemOneRequest) -> Result<SystemOneResponse, Error>;
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn serializes_a_choice_question() {
        let question = Question::choice(
            "Which action?",
            [("buy", "Open a long"), ("hold", "Do nothing")],
        );
        let value = serde_json::to_value(&question).unwrap();
        assert_eq!(value["type"], "choice");
        assert_eq!(value["instructions"], "Which action?");
        assert_eq!(value["criteria"]["buy"], "Open a long");
        assert_eq!(value["criteria"]["hold"], "Do nothing");
    }

    #[test]
    fn serializes_score_and_noul_questions() {
        let score = Question::score("How urgent?", ["low", "medium", "high"]);
        let value = serde_json::to_value(&score).unwrap();
        assert_eq!(value["type"], "score");
        assert_eq!(value["criteria"][2], "high");

        let noul = Question::Noul {
            instructions: "Is it profitable?".to_string(),
            criteria: Some(NoulCriteria {
                false_description: "No".to_string(),
                true_description: "Yes".to_string(),
            }),
        };
        let value = serde_json::to_value(&noul).unwrap();
        assert_eq!(value["type"], "noul");
        assert_eq!(value["criteria"]["true"], "Yes");
    }

    #[test]
    fn deserializes_a_choice_response() {
        let response: SystemOneResponse = serde_json::from_value(json!({
            "model": "tev1:4b",
            "answers": {
                "action": {
                    "type": "choice",
                    "choice": "buy",
                    "probabilities": {"buy": 0.71, "hold": 0.2, "sell": 0.06, "close": 0.03},
                    "confidence": 0.42
                }
            },
            "usage": {"input_tokens": 1200, "output_tokens": 1}
        }))
        .unwrap();

        assert_eq!(response.model, "tev1:4b");
        assert_eq!(response.usage.input_tokens, 1200);
        let (choice, probabilities, confidence) = response.answers["action"].as_choice().unwrap();
        assert_eq!(choice, "buy");
        assert!((probabilities["buy"] - 0.71).abs() < 1e-9);
        assert!((confidence - 0.42).abs() < 1e-9);
    }

    #[test]
    fn deserializes_score_and_noul_answers() {
        let score: Answer = serde_json::from_value(json!({
            "type": "score",
            "score": 1.25,
            "legend": {"0": "low", "1": "medium", "2": "high"},
            "probabilities": {"0": 0.1, "1": 0.55, "2": 0.35},
            "confidence": 0.2
        }))
        .unwrap();
        assert!((score.as_score().unwrap() - 1.25).abs() < 1e-9);

        let noul: Answer = serde_json::from_value(json!({
            "type": "noul",
            "noul": 0.93
        }))
        .unwrap();
        assert!((noul.as_noul().unwrap() - 0.93).abs() < 1e-9);
    }

    #[test]
    fn request_serializes_state_and_questions() {
        let request = SystemOneRequest::new(
            json!({"symbol": "BTCUSDT"}),
            BTreeMap::from([(
                "action".to_string(),
                Question::choice("Pick", [("buy", "Long"), ("hold", "Wait")]),
            )]),
        );
        let value = serde_json::to_value(&request).unwrap();
        assert_eq!(value["state"]["symbol"], "BTCUSDT");
        assert_eq!(value["questions"]["action"]["type"], "choice");
        assert!(value.get("keep_alive").is_none());
    }
}
