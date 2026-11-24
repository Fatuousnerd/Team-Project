//! Build a System One request from a trading snapshot.
//!
//! `tev1:4b` is a decision model, not a chat model. It answers typed questions
//! about a shared `state`; it cannot generate a JSON order object. The engine
//! therefore asks a small, fixed set of questions and maps the answers into a
//! [`crate::types::TradeDecision`] in [`crate::decision`].
//!
//! The state mirrors the information a discretionary trader would see: quote,
//! deterministic indicators, recent bars, book depth, account/position, risk
//! limits, all-in costs, and the deterministic blockers that will be enforced
//! after the model answers.

use std::collections::BTreeMap;

use serde_json::{Value, json};

use crate::features::MarketFeatures;
use crate::systemone::{NoulCriteria, Question, SystemOneRequest};
use crate::types::{Candle, RiskPolicy, TradingContext};

/// Fraction-of-equity risk levels offered to the sizing question, lowest first.
pub const RISK_FRACTIONS: [f64; 10] = [
    0.0025, 0.005, 0.0075, 0.01, 0.015, 0.02, 0.03, 0.04, 0.05, 0.075,
];

/// ATR multiples offered to the stop-placement question, lowest first.
pub const STOP_ATR_MULTIPLES: [f64; 10] = [0.5, 0.75, 1.0, 1.25, 1.5, 2.0, 2.5, 3.0, 4.0, 5.0];

/// Reward-to-risk multiples offered to the target question, lowest first.
pub const TARGET_RR: [f64; 10] = [1.0, 1.25, 1.5, 1.75, 2.0, 2.5, 3.0, 3.5, 4.0, 5.0];

pub const ACTION_QUESTION: &str = "action";
pub const CONFIDENCE_QUESTION: &str = "confidence";
pub const RISK_QUESTION: &str = "risk";
pub const STOP_QUESTION: &str = "stop_atr";
pub const TARGET_QUESTION: &str = "target_rr";

#[derive(Debug, Clone)]
pub struct RequestOptions {
    /// Most recent candles included as raw OHLCV rows.
    pub max_candles: usize,
    /// Levels per side of the order book included in the state.
    pub max_book_levels: usize,
    /// Most recent fills included in the state.
    pub max_recent_trades: usize,
}

impl Default for RequestOptions {
    fn default() -> Self {
        Self {
            max_candles: 40,
            max_book_levels: 8,
            max_recent_trades: 5,
        }
    }
}

/// Build the complete `/v1/systemone` request for one snapshot.
pub fn build_request(
    ctx: &TradingContext,
    features: &MarketFeatures,
    risk: &RiskPolicy,
    options: &RequestOptions,
) -> SystemOneRequest {
    let mut questions = BTreeMap::new();
    questions.insert(ACTION_QUESTION.to_string(), action_question());
    questions.insert(CONFIDENCE_QUESTION.to_string(), confidence_question());
    questions.insert(RISK_QUESTION.to_string(), risk_question());
    questions.insert(STOP_QUESTION.to_string(), stop_question());
    questions.insert(TARGET_QUESTION.to_string(), target_question());

    SystemOneRequest::new(state(ctx, features, risk, options), questions)
}

pub fn action_question() -> Question {
    Question::Choice {
        instructions: "Choose the single best action for this symbol now. \
            Prefer hold unless the expected edge clearly exceeds all costs and the \
            deterministic blockers are empty."
            .to_string(),
        criteria: BTreeMap::from([
            (
                "buy".to_string(),
                Some(
                    "Open or add a long: expected upside over the next few bars clearly \
                     exceeds spread, fees, and the required edge."
                        .to_string(),
                ),
            ),
            (
                "sell".to_string(),
                Some(
                    "Open or add a short: expected downside clearly exceeds costs. Only \
                     valid when allow_short is true, or when reducing an existing long."
                        .to_string(),
                ),
            ),
            (
                "hold".to_string(),
                Some(
                    "Do nothing: the edge is unclear, data quality is poor, volatility is \
                     unsuitable, or risk limits make a trade unattractive."
                        .to_string(),
                ),
            ),
            (
                "close".to_string(),
                Some(
                    "Reduce or flatten the existing position to protect capital. Never opens \
                     new risk."
                        .to_string(),
                ),
            ),
        ]),
    }
}

pub fn confidence_question() -> Question {
    Question::Noul {
        instructions: "After accounting for spread, fees, slippage, and the required \
            minimum edge, does this snapshot offer a clear positive-expectancy trade over \
            the next few bars? If blockers is non-empty, answer false for new entries."
            .to_string(),
        criteria: Some(NoulCriteria {
            false_description: "No: the edge is marginal, the setup conflicts, or conditions \
                are unfavorable."
                .to_string(),
            true_description: "Yes: the setup is clear and expected profit exceeds all costs."
                .to_string(),
        }),
    }
}

pub fn risk_question() -> Question {
    Question::Score {
        instructions: "What fraction of account equity should be committed to a new entry \
            before deterministic risk guardrails? Prefer smaller size when volatility is \
            high, the trend is weak, or confidence is lower."
            .to_string(),
        criteria: RISK_FRACTIONS
            .iter()
            .map(|fraction| format!("{} of equity", percent_label(*fraction)))
            .collect(),
    }
}

pub fn stop_question() -> Question {
    Question::Score {
        instructions: "Where should the protective stop sit, in ATR multiples from entry? \
            Use a wider stop in volatile conditions and a tighter stop near clear support \
            or resistance."
            .to_string(),
        criteria: STOP_ATR_MULTIPLES
            .iter()
            .map(|multiple| format!("{multiple}x ATR"))
            .collect(),
    }
}

pub fn target_question() -> Question {
    Question::Score {
        instructions: "What reward-to-risk ratio should the take-profit target use? Require \
            more reward when the trend is weak, volatility is high, or the setup needs room \
            to develop."
            .to_string(),
        criteria: TARGET_RR
            .iter()
            .map(|multiple| format!("{multiple}R"))
            .collect(),
    }
}

fn percent_label(fraction: f64) -> String {
    let mut text = format!("{:.2}", fraction * 100.0);
    while text.ends_with('0') {
        text.pop();
    }
    if text.ends_with('.') {
        text.pop();
    }
    format!("{text}%")
}

fn state(
    ctx: &TradingContext,
    features: &MarketFeatures,
    risk: &RiskPolicy,
    options: &RequestOptions,
) -> Value {
    let candle_rows = candle_rows(&ctx.market.candles, options.max_candles);
    let recent_trades: Vec<_> = ctx
        .recent_trades
        .iter()
        .rev()
        .take(options.max_recent_trades)
        .collect();
    let blockers = entry_blockers(ctx, features, risk);

    json!({
        "task": "Choose one action for this symbol now.",
        "as_of": ctx.as_of,
        "symbol": ctx.symbol,
        "strategy": ctx.strategy,
        "timeframe": ctx.timeframe,
        "tradeable": blockers.is_empty(),
        "blockers": blockers,
        "market": {
            "type": ctx.market.market_type.as_str(),
            "session_open": ctx.market.session_open,
            "stale": ctx.market.stale,
            "quote_valid": features.quote_valid,
            "bid": round(ctx.market.bid, 6),
            "ask": round(ctx.market.ask, 6),
            "last": round(ctx.market.last, 6),
            "mid": round(features.mid, 6),
            "spread_bps": round(features.spread_bps, 2),
            "high_24h": round_opt(ctx.market.high_24h),
            "low_24h": round_opt(ctx.market.low_24h),
            "volume_24h": round_opt(ctx.market.volume_24h),
            "change_pct_24h": round_opt(ctx.market.change_pct_24h),
        },
        "features": features,
        "recent_candles": {
            "note": "oldest to newest; each row is [open, high, low, close, volume]; prices in quote currency",
            "count": candle_rows.len(),
            "rows": candle_rows,
        },
        "order_book": book_payload(ctx, options.max_book_levels),
        "account": {
            "equity": round(ctx.account.equity, 2),
            "cash": round(ctx.account.cash, 2),
            "margin_used": round(ctx.account.margin_used, 2),
            "day_pnl": round(ctx.account.day_pnl, 2),
            "day_pnl_pct": round_opt(ctx.account.day_pnl_pct),
            "open_positions": ctx.account.open_positions,
            "gross_exposure": round_opt(ctx.account.gross_exposure),
        },
        "position": ctx.position.map(|position| json!({
            "side": if position.quantity > 0.0 { "long" } else if position.quantity < 0.0 { "short" } else { "flat" },
            "quantity": round(position.quantity, 8),
            "average_price": round(position.average_price, 6),
            "unrealized_pnl": round(position.unrealized_pnl, 2),
        })),
        "open_orders": ctx.open_orders.iter().map(|order| json!({
            "side": order.side.as_str(),
            "type": order.order_type,
            "quantity": round(order.quantity, 8),
            "limit_price": round_opt(order.limit_price),
            "stop_price": round_opt(order.stop_price),
        })).collect::<Vec<_>>(),
        "recent_trades": recent_trades,
        "seconds_since_last_trade": ctx.seconds_since_last_trade,
        "risk_limits": risk,
        "costs": {
            "spread_bps": round(features.spread_bps, 2),
            "fee_bps": round(risk.fee_bps, 2),
            "min_edge_bps": round(risk.min_edge_bps, 2),
            "target_round_trip_cost_bps": round(features.spread_bps + risk.fee_bps + risk.min_edge_bps, 2),
        },
        "notes": ctx.notes,
    })
}

/// Mirror of the deterministic entry gates, shown to the model so it can hold
/// for the same reasons the guardrails would block it.
fn entry_blockers(
    ctx: &TradingContext,
    features: &MarketFeatures,
    risk: &RiskPolicy,
) -> Vec<String> {
    let mut blockers = Vec::new();
    if !features.quote_valid {
        blockers.push("quote is invalid".to_string());
    }
    if !ctx.market.session_open {
        blockers.push("market session is closed".to_string());
    }
    if risk.require_fresh_quote && ctx.market.stale {
        blockers.push("quote is stale".to_string());
    }
    if features.candle_count < risk.min_candles {
        blockers.push(format!(
            "only {} valid candles; need {}",
            features.candle_count, risk.min_candles
        ));
    }
    if features.spread_bps > risk.max_spread_bps {
        blockers.push(format!(
            "spread {:.1} bps exceeds max {:.1} bps",
            features.spread_bps, risk.max_spread_bps
        ));
    }
    if !ctx.account.equity.is_finite() || ctx.account.equity <= 0.0 {
        blockers.push("account equity is not positive".to_string());
    }
    let equity = ctx.account.equity;
    let day_pnl = ctx.account.day_pnl;
    if equity.is_finite()
        && equity > 0.0
        && day_pnl.is_finite()
        && day_pnl < 0.0
        && (-day_pnl / equity) >= risk.max_daily_loss_pct
    {
        blockers.push(format!(
            "daily loss limit {:.1}% reached",
            risk.max_daily_loss_pct * 100.0
        ));
    }
    if let Some(seconds) = ctx.seconds_since_last_trade
        && seconds < risk.min_seconds_between_trades
    {
        blockers.push(format!(
            "cooldown active: {seconds}s since last trade, need {}s",
            risk.min_seconds_between_trades
        ));
    }
    blockers
}

fn book_payload(ctx: &TradingContext, max_levels: usize) -> Value {
    let Some(book) = ctx.market.order_book.as_ref() else {
        return Value::Null;
    };
    if max_levels == 0 {
        return Value::Null;
    }

    let mut bids: Vec<_> = book
        .bids
        .iter()
        .filter(|level| {
            level.price.is_finite()
                && level.size.is_finite()
                && level.price > 0.0
                && level.size > 0.0
        })
        .collect();
    bids.sort_by(|a, b| b.price.total_cmp(&a.price));

    let mut asks: Vec<_> = book
        .asks
        .iter()
        .filter(|level| {
            level.price.is_finite()
                && level.size.is_finite()
                && level.price > 0.0
                && level.size > 0.0
        })
        .collect();
    asks.sort_by(|a, b| a.price.total_cmp(&b.price));

    json!({
        "bids": bids.iter().take(max_levels).map(|level| json!([round(level.price, 6), round(level.size, 8)])).collect::<Vec<_>>(),
        "asks": asks.iter().take(max_levels).map(|level| json!([round(level.price, 6), round(level.size, 8)])).collect::<Vec<_>>(),
    })
}

fn candle_rows(candles: &[Candle], max_candles: usize) -> Vec<Vec<f64>> {
    if candles.is_empty() || max_candles == 0 {
        return Vec::new();
    }
    let valid: Vec<Candle> = candles.iter().copied().filter(Candle::is_valid).collect();
    let start = valid.len().saturating_sub(max_candles);
    valid[start..]
        .iter()
        .map(|candle| {
            vec![
                round(candle.open, 6),
                round(candle.high, 6),
                round(candle.low, 6),
                round(candle.close, 6),
                round(candle.volume, 4),
            ]
        })
        .collect()
}

fn round(value: f64, decimals: i32) -> f64 {
    if !value.is_finite() {
        return 0.0;
    }
    let factor = 10f64.powi(decimals);
    (value * factor).round() / factor
}

fn round_opt(value: Option<f64>) -> Option<f64> {
    value.filter(|v| v.is_finite()).map(|v| round(v, 6))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::types::{AccountState, MarketKind, MarketState};

    fn sample() -> TradingContext {
        let candles = (0..60)
            .map(|i| Candle {
                open: 100.0 + i as f64,
                high: 101.0 + i as f64,
                low: 99.0 + i as f64,
                close: 100.5 + i as f64,
                volume: 1_000.0 + i as f64,
            })
            .collect();
        TradingContext {
            as_of: "2026-11-18T12:00:00Z".to_string(),
            symbol: "BTCUSDT".to_string(),
            strategy: Some("momentum".to_string()),
            timeframe: Some("5m".to_string()),
            market: MarketState {
                market_type: MarketKind::Crypto,
                session_open: true,
                stale: false,
                bid: 159.4,
                ask: 159.6,
                last: 159.5,
                high_24h: Some(165.0),
                low_24h: Some(140.0),
                volume_24h: Some(1_000_000.0),
                change_pct_24h: Some(3.2),
                candles,
                order_book: None,
            },
            account: AccountState {
                equity: 100_000.0,
                cash: 80_000.0,
                margin_used: 0.0,
                day_pnl: 250.0,
                day_pnl_pct: Some(0.25),
                open_positions: 1,
                gross_exposure: Some(20_000.0),
            },
            position: None,
            open_orders: Vec::new(),
            recent_trades: Vec::new(),
            seconds_since_last_trade: None,
            risk: RiskPolicy::default(),
            notes: vec!["sample note".to_string()],
        }
    }

    #[test]
    fn request_has_all_questions() {
        let ctx = sample();
        let features = MarketFeatures::compute(&ctx.market);
        let risk = ctx.risk.normalized();
        let request = build_request(&ctx, &features, &risk, &RequestOptions::default());

        assert_eq!(request.questions.len(), 5);
        assert!(request.questions.contains_key(ACTION_QUESTION));
        assert!(request.questions.contains_key(CONFIDENCE_QUESTION));

        let value = serde_json::to_value(&request).unwrap();
        assert_eq!(value["state"]["symbol"], "BTCUSDT");
        assert_eq!(value["state"]["recent_candles"]["count"], 40);
        assert_eq!(value["state"]["tradeable"], true);
        assert_eq!(value["questions"]["action"]["type"], "choice");
        assert_eq!(value["questions"]["confidence"]["type"], "noul");
        assert_eq!(value["questions"]["risk"]["type"], "score");
        assert_eq!(
            value["questions"]["risk"]["criteria"]
                .as_array()
                .unwrap()
                .len(),
            10
        );
    }

    #[test]
    fn state_lists_blockers() {
        let mut ctx = sample();
        ctx.market.stale = true;
        ctx.market.session_open = false;
        ctx.market.bid = 160.0;
        ctx.market.ask = 159.0;
        let features = MarketFeatures::compute(&ctx.market);
        let risk = ctx.risk.normalized();
        let request = build_request(&ctx, &features, &risk, &RequestOptions::default());
        let value = serde_json::to_value(&request).unwrap();

        assert_eq!(value["state"]["tradeable"], false);
        let blockers = value["state"]["blockers"].as_array().unwrap();
        assert!(blockers.iter().any(|item| item == "quote is invalid"));
        assert!(
            blockers
                .iter()
                .any(|item| item == "market session is closed")
        );
        assert!(blockers.iter().any(|item| item == "quote is stale"));
    }

    #[test]
    fn risk_labels_are_compact() {
        assert_eq!(percent_label(0.0025), "0.25%");
        assert_eq!(percent_label(0.005), "0.5%");
        assert_eq!(percent_label(0.01), "1%");
        assert_eq!(percent_label(0.075), "7.5%");
    }
}
