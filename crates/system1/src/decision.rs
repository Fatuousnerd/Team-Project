//! Turn typed System One answers into a [`TradeDecision`] proposal.
//!
//! The decision model does not write JSON orders. It selects an action and
//! expresses sizing/stop/target preferences as ordered criteria. This module
//! applies a deterministic mapping: criterion index -> level, level -> price or
//! notional. Deterministic guardrails still run afterwards in
//! [`crate::validate`].

use crate::error::Error;
use crate::features::{MarketFeatures, Trend};
use crate::request::{
    ACTION_QUESTION, CONFIDENCE_QUESTION, RISK_FRACTIONS, RISK_QUESTION, STOP_ATR_MULTIPLES,
    STOP_QUESTION, TARGET_QUESTION, TARGET_RR,
};
use crate::systemone::{Answer, SystemOneResponse};
use crate::types::{Action, OrderType, RiskPolicy, TradeDecision, TradingContext};

/// Build the raw model proposal. A missing or malformed answer is an error so
/// the engine can return a defensive hold rather than invent a trade.
pub fn proposal_from_response(
    ctx: &TradingContext,
    features: &MarketFeatures,
    risk: &RiskPolicy,
    response: &SystemOneResponse,
) -> Result<TradeDecision, Error> {
    let (choice, probabilities, concentration) = response
        .answers
        .get(ACTION_QUESTION)
        .and_then(Answer::as_choice)
        .ok_or_else(|| Error::InvalidResponse("missing action choice answer".to_string()))?;
    let action = parse_action(choice)?;
    let action_probability = probabilities
        .get(action.as_str())
        .copied()
        .filter(|value| value.is_finite())
        .map(|value| value.clamp(0.0, 1.0))
        .unwrap_or(concentration.clamp(0.0, 1.0));
    let edge = response
        .answers
        .get(CONFIDENCE_QUESTION)
        .and_then(Answer::as_noul)
        .filter(|value| value.is_finite())
        .map(|value| value.clamp(0.0, 1.0));
    let confidence = edge
        .map(|edge| (edge * action_probability).clamp(0.0, 1.0))
        .unwrap_or(action_probability);

    match action {
        Action::Hold => Ok(TradeDecision {
            action,
            confidence,
            rationale: hold_rationale(features, confidence, edge, action_probability),
            ..TradeDecision::hold("")
        }),
        Action::Close => {
            let Some(position) = ctx
                .position
                .filter(|position| position.abs_quantity() > 0.0)
            else {
                return Ok(TradeDecision {
                    action: Action::Hold,
                    confidence,
                    rationale: format!(
                        "Hold: the model selected close, but there is no open position. {}",
                        context_summary(features)
                    ),
                    ..TradeDecision::hold("")
                });
            };
            Ok(TradeDecision {
                action,
                confidence,
                quantity: Some(position.abs_quantity()),
                order_type: Some(OrderType::Market),
                rationale: format!(
                    "Close {:.8} to reduce risk: the model selected close. {}",
                    position.abs_quantity(),
                    context_summary(features)
                ),
                invalidation: None,
                ..TradeDecision::hold("")
            })
        }
        Action::Buy | Action::Sell => {
            let side = action;
            let entry = match side {
                Action::Buy => ctx.market.ask,
                Action::Sell => ctx.market.bid,
                _ => unreachable!("entry branch only handles buy/sell"),
            };
            if !entry.is_finite() || entry <= 0.0 {
                return Err(Error::InvalidResponse(
                    "no executable quote for the selected entry".to_string(),
                ));
            }
            if !ctx.account.equity.is_finite() || ctx.account.equity <= 0.0 {
                return Err(Error::InvalidResponse(
                    "account equity is not positive".to_string(),
                ));
            }

            let risk_level = required_level(response, RISK_QUESTION, RISK_FRACTIONS.len())?;
            let stop_level = required_level(response, STOP_QUESTION, STOP_ATR_MULTIPLES.len())?;
            let target_level = required_level(response, TARGET_QUESTION, TARGET_RR.len())?;

            let risk_fraction = RISK_FRACTIONS[risk_level];
            let quantity = ctx.account.equity * risk_fraction / entry;
            if !quantity.is_finite() || quantity <= 0.0 {
                return Err(Error::InvalidResponse(
                    "model sizing produced a non-positive quantity".to_string(),
                ));
            }

            let stop_distance =
                stop_distance(side, entry, features, STOP_ATR_MULTIPLES[stop_level], risk)?;
            let stop_loss = match side {
                Action::Buy => entry - stop_distance,
                Action::Sell => entry + stop_distance,
                _ => unreachable!("entry branch only handles buy/sell"),
            };
            if !stop_loss.is_finite() || stop_loss <= 0.0 {
                return Err(Error::InvalidResponse(
                    "model stop distance produced a non-positive stop".to_string(),
                ));
            }

            let reward_risk = TARGET_RR[target_level];
            let take_profit = match side {
                Action::Buy => entry + stop_distance * reward_risk,
                Action::Sell => entry - stop_distance * reward_risk,
                _ => unreachable!("entry branch only handles buy/sell"),
            };
            if !take_profit.is_finite() || take_profit <= 0.0 {
                return Err(Error::InvalidResponse(
                    "model target produced a non-positive price".to_string(),
                ));
            }

            Ok(TradeDecision {
                action,
                confidence,
                quantity: Some(quantity),
                order_type: Some(OrderType::Market),
                stop_loss: Some(stop_loss),
                take_profit: Some(take_profit),
                rationale: format!(
                    "{} at {entry:.6}: edge probability {confidence:.2}, {:.2}% of equity committed, \
                     stop {stop_loss:.6}, target {take_profit:.6} ({reward_risk:.2}R). {}",
                    action.as_str().to_ascii_uppercase(),
                    risk_fraction * 100.0,
                    context_summary(features)
                ),
                invalidation: Some(format!(
                    "Exit if price crosses the protective stop at {stop_loss:.6}."
                )),
                ..TradeDecision::hold("")
            })
        }
    }
}

fn required_level(
    response: &SystemOneResponse,
    question: &str,
    levels: usize,
) -> Result<usize, Error> {
    let answer = response
        .answers
        .get(question)
        .ok_or_else(|| Error::InvalidResponse(format!("missing `{question}` score answer")))?;
    let score = answer
        .as_score()
        .ok_or_else(|| Error::InvalidResponse(format!("`{question}` answer is not a score")))?;
    if !score.is_finite() {
        return Err(Error::InvalidResponse(format!(
            "`{question}` score is not finite"
        )));
    }
    let max = levels.saturating_sub(1) as f64;
    Ok(score.clamp(0.0, max).round() as usize)
}

fn parse_action(raw: &str) -> Result<Action, Error> {
    match raw.trim().to_ascii_lowercase().as_str() {
        "buy" | "long" => Ok(Action::Buy),
        "sell" | "short" => Ok(Action::Sell),
        "hold" | "wait" | "none" => Ok(Action::Hold),
        "close" | "exit" | "flatten" => Ok(Action::Close),
        other => Err(Error::InvalidResponse(format!(
            "unknown action `{other}`; expected buy, sell, hold, or close"
        ))),
    }
}

fn stop_distance(
    side: Action,
    entry: f64,
    features: &MarketFeatures,
    atr_multiple: f64,
    risk: &RiskPolicy,
) -> Result<f64, Error> {
    let raw_distance = features
        .atr_14
        .filter(|atr| atr.is_finite() && *atr > 0.0)
        .map(|atr| atr * atr_multiple)
        .unwrap_or(entry * risk.default_stop_pct);

    let min_distance = entry * risk.min_stop_distance_bps / 10_000.0;
    let max_distance = entry * risk.max_stop_distance_bps / 10_000.0;
    // Keep a long stop above zero even if the caller allows an extreme limit.
    let max_distance = if side == Action::Buy {
        max_distance.min(entry * 0.99)
    } else {
        max_distance
    };
    if !raw_distance.is_finite() || max_distance <= 0.0 {
        return Err(Error::InvalidResponse(
            "could not derive a usable stop distance".to_string(),
        ));
    }
    // Keep a hair inside the policy boundaries so the validator's independent
    // recomputation cannot reject an exact-boundary float.
    let lower = (min_distance * 1.000_001).min(max_distance);
    let upper = (max_distance * 0.999_999).max(lower);
    Ok(raw_distance.clamp(lower, upper))
}

fn hold_rationale(
    features: &MarketFeatures,
    confidence: f64,
    edge: Option<f64>,
    action_probability: f64,
) -> String {
    let edge = edge
        .map(|value| format!("{value:.2}"))
        .unwrap_or_else(|| "unknown".to_string());
    format!(
        "Hold: the decision model judged the cost-adjusted edge insufficient \
         (edge {edge}, action probability {action_probability:.2}, combined confidence \
         {confidence:.2}). {}",
        context_summary(features)
    )
}

fn context_summary(features: &MarketFeatures) -> String {
    let trend = match features.trend {
        Trend::Up => "up",
        Trend::Down => "down",
        Trend::Flat => "flat",
    };
    let rsi = features
        .rsi_14
        .map(|value| format!("{value:.1}"))
        .unwrap_or_else(|| "n/a".to_string());
    let atr = features
        .atr_pct
        .map(|value| format!("{value:.2}%"))
        .unwrap_or_else(|| "n/a".to_string());
    format!(
        "Trend {trend}, RSI14 {rsi}, ATR {atr}, spread {:.1} bps.",
        features.spread_bps
    )
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;

    use super::*;
    use crate::systemone::Answer;
    use crate::types::{
        AccountState, Candle, MarketKind, MarketState, PositionState, RiskPolicy, TradingContext,
    };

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

    fn response(choice: &str) -> SystemOneResponse {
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
        answers.insert(CONFIDENCE_QUESTION.to_string(), Answer::Noul { noul: 0.9 });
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

    #[test]
    fn maps_buy_to_sized_order() {
        let ctx = context();
        let features = MarketFeatures::compute(&ctx.market);
        let risk = ctx.risk.normalized();
        let proposal = proposal_from_response(&ctx, &features, &risk, &response("buy")).unwrap();

        assert_eq!(proposal.action, Action::Buy);
        assert!((proposal.confidence - 0.63).abs() < 1e-9);
        let quantity = proposal.quantity.unwrap();
        assert!(quantity > 0.0);
        let stop = proposal.stop_loss.unwrap();
        let target = proposal.take_profit.unwrap();
        assert!(stop < ctx.market.ask);
        assert!(target > ctx.market.ask);
        assert_eq!(proposal.order_type, Some(OrderType::Market));
        assert!(!proposal.rationale.is_empty());
    }

    #[test]
    fn maps_hold_without_order_fields() {
        let ctx = context();
        let features = MarketFeatures::compute(&ctx.market);
        let risk = ctx.risk.normalized();
        let proposal = proposal_from_response(&ctx, &features, &risk, &response("hold")).unwrap();
        assert_eq!(proposal.action, Action::Hold);
        assert!(proposal.quantity.is_none());
        assert!(proposal.stop_loss.is_none());
    }

    #[test]
    fn close_without_position_becomes_hold() {
        let ctx = context();
        let features = MarketFeatures::compute(&ctx.market);
        let risk = ctx.risk.normalized();
        let proposal = proposal_from_response(&ctx, &features, &risk, &response("close")).unwrap();
        assert_eq!(proposal.action, Action::Hold);
        assert!(proposal.quantity.is_none());
    }

    #[test]
    fn close_with_position_uses_full_size() {
        let mut ctx = context();
        ctx.position = Some(PositionState {
            quantity: -2.5,
            average_price: 130.0,
            unrealized_pnl: 1.0,
        });
        let features = MarketFeatures::compute(&ctx.market);
        let risk = ctx.risk.normalized();
        let proposal = proposal_from_response(&ctx, &features, &risk, &response("close")).unwrap();
        assert_eq!(proposal.action, Action::Close);
        assert_eq!(proposal.quantity, Some(2.5));
        assert!(proposal.stop_loss.is_none());
    }

    #[test]
    fn missing_score_is_an_error() {
        let ctx = context();
        let features = MarketFeatures::compute(&ctx.market);
        let risk = ctx.risk.normalized();
        let mut response = response("buy");
        response.answers.remove(RISK_QUESTION);
        let error = proposal_from_response(&ctx, &features, &risk, &response).unwrap_err();
        assert!(error.to_string().contains(RISK_QUESTION));
    }

    #[test]
    fn rejects_unknown_action() {
        let ctx = context();
        let features = MarketFeatures::compute(&ctx.market);
        let risk = ctx.risk.normalized();
        let error = proposal_from_response(&ctx, &features, &risk, &response("moon")).unwrap_err();
        assert!(error.to_string().contains("unknown action"));
    }
}
