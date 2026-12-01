//! System 1 — an Ollama-backed trading decision layer.
//!
//! The crate is intentionally separate from the market engine in `crates/bot`.
//! Callers build a [`TradingContext`] from their live market/account state, ask
//! a local **decision** model for an action, and receive an executable
//! [`TradeDecision`] after deterministic guardrails have been applied.
//!
//! `tev1:4b` is not a chat model: it advertises only the `decision`
//! capability. Requests therefore use Ollama's System One endpoint
//! (`POST /v1/systemone`) with typed questions rather than `/api/chat`.
//!
//! # Quick start
//!
//! ```text
//! let system = System1::from_env()?;           // SYSTEM1_MODEL defaults to tev1:4b
//! system.ensure_model().await?;                // checks presence + decision capability
//! let outcome = system.decide(&context).await?;
//! match outcome.decision.action {
//!     Action::Buy | Action::Sell | Action::Close => submit(outcome.decision),
//!     Action::Hold => log(outcome.decision.rationale),
//! }
//! ```
//!
//! # Safety model
//!
//! 1. The state contains only the supplied snapshot and computed indicators.
//! 2. The model answers five typed questions: action, cost-adjusted edge,
//!    sizing, stop distance, and reward/risk.
//! 3. [`decision`] maps those answers into a proposal deterministically.
//! 4. [`validate`] enforces spread, freshness, confidence, cooldown, shorting,
//!    notional, position, gross-exposure, stop-distance, and risk-budget limits.
//! 5. Any unusable answer or transport failure becomes a defensive hold when
//!    using [`System1::decide_or_hold`].
//!
//! Percentages in [`RiskPolicy`] are fractions of equity (`0.05` = 5 %).

#![forbid(unsafe_code)]

pub mod decision;
pub mod engine;
pub mod error;
pub mod features;
pub mod ollama;
pub mod request;
pub mod systemone;
pub mod types;
pub mod validate;

pub use decision::proposal_from_response;
pub use engine::{System1, System1Config};
pub use error::Error;
pub use features::{MarketFeatures, Trend};
pub use ollama::{DEFAULT_BASE_URL, DEFAULT_MODEL, Health, OllamaClient, OllamaConfig};
pub use request::{
    ACTION_QUESTION, CONFIDENCE_QUESTION, RISK_FRACTIONS, RISK_QUESTION, RequestOptions,
    STOP_ATR_MULTIPLES, STOP_QUESTION, TARGET_QUESTION, TARGET_RR, build_request,
};
pub use systemone::{
    Answer, DecisionBackend, Question, SystemOneRequest, SystemOneResponse, Usage,
};
pub use types::{
    AccountState, Action, BookLevel, Candle, DecisionOutcome, DecisionSource, MarketKind,
    MarketState, OpenOrderState, OrderBookState, OrderType, PositionState, RiskPolicy, Side,
    TradeDecision, TradeState, TradingContext, ValidationReport,
};
pub use validate::{ValidatedDecision, validate};
