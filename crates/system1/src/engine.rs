//! Decision orchestration: snapshot → System One questions → answers → guardrails.
//!
//! Transport failures are returned as errors so the caller can decide whether
//! to retry, skip the tick, or flatten risk. A response with missing or
//! malformed answers becomes a defensive hold because the model did answer but
//! cannot be trusted to produce an order.

use std::time::{Duration, Instant};

use crate::decision::proposal_from_response;
use crate::error::Error;
use crate::features::MarketFeatures;
use crate::ollama::OllamaClient;
use crate::request::{RequestOptions, build_request};
use crate::systemone::{DecisionBackend, SystemOneRequest, SystemOneResponse};
use crate::types::{
    DecisionOutcome, DecisionSource, TradeDecision, TradingContext, ValidationReport,
};
use crate::validate::validate;

#[derive(Debug, Clone)]
pub struct System1Config {
    /// Extra attempts for transient transport/server errors.
    pub retries: u32,
    /// Base backoff between transport retries.
    pub retry_backoff: Duration,
    /// Upper bound on exponential backoff.
    pub max_backoff: Duration,
    /// How much of the snapshot is serialized into the model state.
    pub request: RequestOptions,
}

impl Default for System1Config {
    fn default() -> Self {
        Self {
            retries: 2,
            retry_backoff: Duration::from_millis(250),
            max_backoff: Duration::from_secs(2),
            request: RequestOptions::default(),
        }
    }
}

/// A model proposal together with the raw answers it came from.
struct ModelReply {
    proposal: TradeDecision,
    answers: SystemOneResponse,
}

/// The reusable decision service. `B` is normally [`OllamaClient`]; tests inject
/// a fake backend to exercise retries and guardrails without a server.
pub struct System1<B: DecisionBackend = OllamaClient> {
    backend: B,
    config: System1Config,
}

impl<B: DecisionBackend> System1<B> {
    pub fn new(backend: B, config: System1Config) -> Self {
        Self { backend, config }
    }

    pub fn backend(&self) -> &B {
        &self.backend
    }

    pub fn model(&self) -> &str {
        self.backend.model()
    }

    /// Ask the decision model for an action and apply deterministic guardrails.
    ///
    /// Returns `Err` only when the backend could not produce a response (after
    /// transport retries). Missing or malformed answers become a
    /// [`DecisionSource::FallbackHold`] outcome so an automated loop can keep
    /// running safely.
    pub async fn decide(&self, ctx: &TradingContext) -> Result<DecisionOutcome, Error> {
        let started = Instant::now();
        let risk = ctx.risk.normalized();
        let features = MarketFeatures::compute(&ctx.market);
        let request = build_request(ctx, &features, &risk, &self.config.request);
        let mut attempts = 0u32;

        let response = self.answer_with_retries(&request, &mut attempts).await?;

        match proposal_from_response(ctx, &features, &risk, &response) {
            Ok(proposal) => Ok(self.finalize(
                ctx,
                features,
                &risk,
                ModelReply {
                    proposal,
                    answers: response,
                },
                started,
                attempts,
            )),
            Err(error) => Ok(self.fallback(
                features,
                started,
                attempts,
                format!("decision model returned unusable answers: {error}"),
            )),
        }
    }

    /// Convenience for trading loops: never fails, returns a defensive hold if
    /// Ollama is unavailable or the model cannot answer.
    pub async fn decide_or_hold(&self, ctx: &TradingContext) -> DecisionOutcome {
        match self.decide(ctx).await {
            Ok(outcome) => outcome,
            Err(error) => {
                let features = MarketFeatures::compute(&ctx.market);
                let reason = format!("model unavailable: {error}");
                DecisionOutcome {
                    decision: TradeDecision::hold(format!("No trade: {reason}")),
                    proposal: None,
                    features,
                    report: ValidationReport::blocked(reason.clone()),
                    source: DecisionSource::FallbackHold,
                    model: self.backend.model().to_string(),
                    latency_ms: 0,
                    attempts: 0,
                    answers: None,
                    error: Some(reason),
                }
            }
        }
    }

    fn finalize(
        &self,
        ctx: &TradingContext,
        features: MarketFeatures,
        risk: &crate::types::RiskPolicy,
        reply: ModelReply,
        started: Instant,
        attempts: u32,
    ) -> DecisionOutcome {
        let ModelReply { proposal, answers } = reply;
        let validated = validate(proposal.clone(), ctx, &features, risk);
        let source = if validated.report.blocked_reason.is_some() {
            DecisionSource::GuardrailHold
        } else if validated.report.adjustments.is_empty() {
            DecisionSource::Model
        } else {
            DecisionSource::ModelAdjusted
        };

        DecisionOutcome {
            decision: validated.decision,
            proposal: Some(proposal),
            features,
            report: validated.report,
            source,
            model: self.backend.model().to_string(),
            latency_ms: elapsed_ms(started),
            attempts,
            answers: Some(answers),
            error: None,
        }
    }

    fn fallback(
        &self,
        features: MarketFeatures,
        started: Instant,
        attempts: u32,
        reason: String,
    ) -> DecisionOutcome {
        DecisionOutcome {
            decision: TradeDecision::hold(format!("No trade: {reason}")),
            proposal: None,
            features,
            report: ValidationReport::blocked(reason.clone()),
            source: DecisionSource::FallbackHold,
            model: self.backend.model().to_string(),
            latency_ms: elapsed_ms(started),
            attempts,
            answers: None,
            error: Some(reason),
        }
    }

    async fn answer_with_retries(
        &self,
        request: &SystemOneRequest,
        attempts: &mut u32,
    ) -> Result<SystemOneResponse, Error> {
        let mut last_error = None;

        for attempt in 0..=self.config.retries {
            *attempts += 1;
            match self.backend.answer(request).await {
                Ok(response) => return Ok(response),
                Err(error) => {
                    let can_retry = error.is_retryable() && attempt < self.config.retries;
                    if !can_retry {
                        return Err(error);
                    }
                    let backoff = self
                        .config
                        .retry_backoff
                        .saturating_mul(1u32 << attempt.min(6))
                        .min(self.config.max_backoff);
                    tracing::warn!(
                        model = %self.backend.model(),
                        attempt = attempt + 1,
                        backoff_ms = backoff.as_millis(),
                        error = %error,
                        "transient Ollama error; retrying"
                    );
                    tokio::time::sleep(backoff).await;
                    last_error = Some(error);
                }
            }
        }

        Err(last_error.unwrap_or_else(|| {
            Error::InvalidResponse("retry loop exhausted without a response".to_string())
        }))
    }
}

impl System1<OllamaClient> {
    pub fn from_env() -> Result<Self, Error> {
        let client = OllamaClient::from_env()?;
        Ok(Self::new(client, System1Config::default()))
    }

    pub fn ollama(config: crate::ollama::OllamaConfig) -> Result<Self, Error> {
        let client = OllamaClient::new(config)?;
        Ok(Self::new(client, System1Config::default()))
    }

    pub async fn health(&self) -> Result<crate::ollama::Health, Error> {
        self.backend.health().await
    }

    pub async fn ensure_model(&self) -> Result<crate::ollama::Health, Error> {
        self.backend.ensure_model().await
    }
}

fn elapsed_ms(started: Instant) -> u64 {
    started.elapsed().as_millis().min(u128::from(u64::MAX)) as u64
}

#[cfg(test)]
mod tests {
    use std::collections::{BTreeMap, VecDeque};
    use std::sync::Mutex;

    use async_trait::async_trait;

    use super::*;
    use crate::request::{
        ACTION_QUESTION, CONFIDENCE_QUESTION, RISK_QUESTION, STOP_QUESTION, TARGET_QUESTION,
    };
    use crate::systemone::Answer;
    use crate::types::{
        AccountState, Action, Candle, DecisionSource, MarketKind, MarketState, RiskPolicy,
        TradingContext,
    };

    enum FakeReply {
        Response(SystemOneResponse),
        Error(Error),
    }

    struct FakeBackend {
        model: String,
        replies: Mutex<VecDeque<FakeReply>>,
        calls: Mutex<usize>,
    }

    impl FakeBackend {
        fn new(replies: Vec<FakeReply>) -> Self {
            Self {
                model: "fake:test".to_string(),
                replies: Mutex::new(replies.into()),
                calls: Mutex::new(0),
            }
        }

        fn calls(&self) -> usize {
            *self.calls.lock().unwrap()
        }
    }

    #[async_trait]
    impl DecisionBackend for FakeBackend {
        fn model(&self) -> &str {
            &self.model
        }

        async fn answer(&self, _request: &SystemOneRequest) -> Result<SystemOneResponse, Error> {
            *self.calls.lock().unwrap() += 1;
            match self.replies.lock().unwrap().pop_front() {
                Some(FakeReply::Response(response)) => Ok(response),
                Some(FakeReply::Error(error)) => Err(error),
                None => Err(Error::InvalidResponse("no fake reply left".to_string())),
            }
        }
    }

    fn context() -> TradingContext {
        let candles = (0..60)
            .map(|i| {
                let close = 100.0 + i as f64 * 0.5;
                Candle {
                    open: close - 0.2,
                    high: close + 0.8,
                    low: close - 0.8,
                    close,
                    volume: 1_000.0,
                }
            })
            .collect();
        TradingContext {
            as_of: "2026-11-18T12:00:00Z".to_string(),
            symbol: "TEST".to_string(),
            strategy: None,
            timeframe: Some("5m".to_string()),
            market: MarketState {
                market_type: MarketKind::Crypto,
                session_open: true,
                stale: false,
                bid: 129.4,
                ask: 129.6,
                last: 129.5,
                high_24h: None,
                low_24h: None,
                volume_24h: None,
                change_pct_24h: None,
                candles,
                order_book: None,
            },
            account: AccountState {
                equity: 100_000.0,
                cash: 100_000.0,
                margin_used: 0.0,
                day_pnl: 0.0,
                day_pnl_pct: None,
                open_positions: 0,
                gross_exposure: Some(0.0),
            },
            position: None,
            open_orders: Vec::new(),
            recent_trades: Vec::new(),
            seconds_since_last_trade: None,
            risk: RiskPolicy::default(),
            notes: Vec::new(),
        }
    }

    fn config() -> System1Config {
        System1Config {
            retries: 0,
            retry_backoff: Duration::from_millis(1),
            max_backoff: Duration::from_millis(2),
            ..System1Config::default()
        }
    }

    fn response(choice: &str, edge: f64) -> SystemOneResponse {
        let mut answers = BTreeMap::new();
        answers.insert(
            ACTION_QUESTION.to_string(),
            Answer::Choice {
                choice: choice.to_string(),
                probabilities: BTreeMap::from([
                    ("buy".to_string(), 0.7),
                    ("sell".to_string(), 0.02),
                    ("hold".to_string(), 0.2),
                    ("close".to_string(), 0.08),
                ]),
                confidence: 0.62,
            },
        );
        answers.insert(CONFIDENCE_QUESTION.to_string(), Answer::Noul { noul: edge });
        answers.insert(
            RISK_QUESTION.to_string(),
            Answer::Score {
                score: 3.0,
                legend: BTreeMap::new(),
                probabilities: BTreeMap::new(),
                confidence: 0.5,
            },
        );
        answers.insert(
            STOP_QUESTION.to_string(),
            Answer::Score {
                score: 4.0,
                legend: BTreeMap::new(),
                probabilities: BTreeMap::new(),
                confidence: 0.5,
            },
        );
        answers.insert(
            TARGET_QUESTION.to_string(),
            Answer::Score {
                score: 5.0,
                legend: BTreeMap::new(),
                probabilities: BTreeMap::new(),
                confidence: 0.5,
            },
        );
        SystemOneResponse {
            model: "fake:test".to_string(),
            answers,
            usage: Default::default(),
        }
    }

    #[tokio::test]
    async fn returns_model_decision() {
        let system = System1::new(
            FakeBackend::new(vec![FakeReply::Response(response("buy", 0.9))]),
            config(),
        );
        let outcome = system.decide(&context()).await.unwrap();
        assert_eq!(outcome.decision.action, Action::Buy);
        assert_eq!(outcome.source, DecisionSource::Model);
        assert_eq!(outcome.attempts, 1);
        assert!(outcome.proposal.is_some());
        assert!(outcome.answers.is_some());
        assert!(outcome.decision.stop_loss.is_some());
        assert!(outcome.decision.take_profit.is_some());
    }

    #[tokio::test]
    async fn falls_back_when_answers_are_incomplete() {
        let mut incomplete = response("buy", 0.9);
        incomplete.answers.remove(RISK_QUESTION);
        let system = System1::new(
            FakeBackend::new(vec![FakeReply::Response(incomplete)]),
            config(),
        );
        let outcome = system.decide(&context()).await.unwrap();
        assert_eq!(outcome.decision.action, Action::Hold);
        assert_eq!(outcome.source, DecisionSource::FallbackHold);
        assert!(outcome.error.is_some());
    }

    #[tokio::test]
    async fn retries_transient_errors() {
        let system = System1::new(
            FakeBackend::new(vec![
                FakeReply::Error(Error::HttpStatus {
                    status: 503,
                    body: "busy".to_string(),
                }),
                FakeReply::Response(response("buy", 0.9)),
            ]),
            System1Config {
                retries: 1,
                ..config()
            },
        );
        let outcome = system.decide(&context()).await.unwrap();
        assert_eq!(outcome.attempts, 2);
        assert_eq!(outcome.decision.action, Action::Buy);
    }

    #[tokio::test]
    async fn guardrails_force_hold_on_low_confidence() {
        let system = System1::new(
            FakeBackend::new(vec![FakeReply::Response(response("buy", 0.2))]),
            config(),
        );
        let outcome = system.decide(&context()).await.unwrap();
        assert_eq!(outcome.decision.action, Action::Hold);
        assert_eq!(outcome.source, DecisionSource::GuardrailHold);
        assert!(
            outcome
                .report
                .blocked_reason
                .unwrap()
                .contains("confidence")
        );
    }

    #[tokio::test]
    async fn decide_or_hold_survives_transport_failure() {
        let system = System1::new(
            FakeBackend::new(vec![FakeReply::Error(Error::HttpStatus {
                status: 503,
                body: "offline".to_string(),
            })]),
            config(),
        );
        let outcome = system.decide_or_hold(&context()).await;
        assert_eq!(outcome.decision.action, Action::Hold);
        assert_eq!(outcome.source, DecisionSource::FallbackHold);
        assert!(outcome.answers.is_none());
    }

    #[tokio::test]
    async fn fake_backend_tracks_calls() {
        let backend = FakeBackend::new(vec![FakeReply::Response(response("hold", 0.5))]);
        assert_eq!(backend.model(), "fake:test");
        let request = SystemOneRequest::new(serde_json::json!({}), BTreeMap::new());
        let _ = backend.answer(&request).await;
        assert_eq!(backend.calls(), 1);
    }
}
