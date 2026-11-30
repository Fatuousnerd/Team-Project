//! Automated paper traders.
//!
//! Bots are deliberately simple and deterministic-ish. They exist so the
//! terminal has live activity to show: some trade on one-minute signals, one
//! trades on noise, and one continuously quotes both sides of the book.
//! Nothing here is meant to be profitable.

use crate::candles::{CandleStore, Interval};
use crate::market::MockMarket;
use crate::model::TradingEngine;
use crate::types::*;
use rand::{rngs::StdRng, Rng, SeedableRng};
use rust_decimal::prelude::*;
use rust_decimal::Decimal;
use serde::{Deserialize, Serialize};
use std::collections::VecDeque;
use std::time::{Duration, Instant};
use uuid::Uuid;

const BOT_BALANCE: i64 = 25_000;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum BotStatus {
    Running,
    Paused,
}

impl BotStatus {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Running => "running",
            Self::Paused => "paused",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum BotStrategy {
    Momentum,
    MeanReversion,
    Breakout,
    Noise,
    Quoter,
}

impl BotStrategy {
    pub fn parse(value: &str) -> Option<Self> {
        match value.to_ascii_lowercase().replace('-', "_").as_str() {
            "momentum" => Some(Self::Momentum),
            "mean_reversion" | "meanreversion" => Some(Self::MeanReversion),
            "breakout" => Some(Self::Breakout),
            "noise" | "scalper" => Some(Self::Noise),
            "quoter" | "market_maker" | "marketmaker" => Some(Self::Quoter),
            _ => None,
        }
    }

    pub fn as_str(self) -> &'static str {
        match self {
            Self::Momentum => "momentum",
            Self::MeanReversion => "mean_reversion",
            Self::Breakout => "breakout",
            Self::Noise => "noise",
            Self::Quoter => "quoter",
        }
    }

    fn description(self) -> &'static str {
        match self {
            Self::Momentum => "Follows fast/slow EMA crossovers on one-minute candles.",
            Self::MeanReversion => "Buys stretched pullbacks and trims extended rallies.",
            Self::Breakout => "Enters when price clears the recent range.",
            Self::Noise => "Random small trades that keep the tape busy.",
            Self::Quoter => "Continuously posts two-sided limit quotes.",
        }
    }
}

pub struct Bot {
    pub id: Uuid,
    pub name: String,
    pub strategy: BotStrategy,
    pub account_id: Uuid,
    pub symbols: Vec<Symbol>,
    pub status: BotStatus,
    pub cadence: Duration,
    pub risk: f64,
    pub last_run: Instant,
    pub cursor: usize,
    pub trades: u64,
    pub wins: u64,
    pub closed: u64,
    pub last_action: String,
    pub spark: VecDeque<f64>,
}

impl Bot {
    fn new(
        name: &str,
        strategy: BotStrategy,
        symbols: &[&str],
        cadence_ms: u64,
        risk: f64,
        status: BotStatus,
        engine: &TradingEngine,
    ) -> Self {
        let account_id = engine.create_account(
            format!("{name} · sleeve"),
            Decimal::from(BOT_BALANCE),
            "Bot sleeve",
        );
        let mut spark = VecDeque::with_capacity(32);
        spark.push_back(BOT_BALANCE as f64);
        Self {
            id: Uuid::new_v4(),
            name: name.to_string(),
            strategy,
            account_id,
            symbols: symbols.iter().map(|s| Symbol::new(*s)).collect(),
            status,
            cadence: Duration::from_millis(cadence_ms),
            risk,
            last_run: Instant::now(),
            cursor: 0,
            trades: 0,
            wins: 0,
            closed: 0,
            last_action: "Waiting for a signal".to_string(),
            spark,
        }
    }
}

#[derive(Debug, Clone, Serialize)]
pub struct BotInfo {
    pub id: Uuid,
    pub name: String,
    pub strategy: String,
    pub status: String,
    pub symbols: Vec<String>,
    pub account_id: Uuid,
    pub pnl: f64,
    pub pnl_pct: f64,
    pub trades: u64,
    pub win_rate: f64,
    pub max_drawdown: f64,
    pub equity: f64,
    pub spark: Vec<f64>,
    pub last_action: String,
    pub description: String,
    pub cadence_ms: u64,
    pub risk: String,
}

#[derive(Debug, Deserialize)]
pub struct CreateBotRequest {
    pub name: String,
    pub strategy: Option<String>,
    pub market: Option<String>,
    pub risk: Option<String>,
}

pub struct BotRunner {
    pub bots: Vec<Bot>,
    rng: StdRng,
}

impl Default for BotRunner {
    fn default() -> Self {
        Self {
            bots: Vec::new(),
            rng: StdRng::seed_from_u64(7),
        }
    }
}

impl BotRunner {
    pub fn new(engine: &TradingEngine) -> Self {
        use BotStatus::{Paused, Running};
        use BotStrategy::{Breakout, MeanReversion, Momentum, Noise, Quoter};

        let bots = vec![
            Bot::new(
                "Momentum Rider",
                Momentum,
                &["AAPL", "NVDA", "TSLA", "MSFT"],
                4_000,
                0.045,
                Running,
                engine,
            ),
            Bot::new(
                "Mean Reversion",
                MeanReversion,
                &["AMZN", "GOOGL", "META", "JPM"],
                5_000,
                0.035,
                Running,
                engine,
            ),
            Bot::new(
                "Breakout Hunter",
                Breakout,
                &["AMD", "NFLX", "COST", "XOM"],
                6_000,
                0.03,
                Paused,
                engine,
            ),
            Bot::new(
                "Crypto Scalper",
                Noise,
                &["BTCUSDT", "ETHUSDT", "SOLUSDT"],
                1_200,
                0.02,
                Running,
                engine,
            ),
            Bot::new(
                "FX Carry",
                Momentum,
                &["EURUSD", "USDJPY", "GBPUSD"],
                7_000,
                0.05,
                Running,
                engine,
            ),
            Bot::new(
                "Book Quoter",
                Quoter,
                &["BTCUSDT", "ETHUSDT"],
                3_500,
                0.02,
                Running,
                engine,
            ),
        ];

        Self {
            bots,
            rng: StdRng::seed_from_u64(7),
        }
    }

    pub fn list(&self, engine: &TradingEngine) -> Vec<BotInfo> {
        self.bots
            .iter()
            .map(|bot| {
                let account = engine.account(bot.account_id);
                let equity = account
                    .as_ref()
                    .map(|a| a.equity.to_f64().unwrap_or(0.0))
                    .unwrap_or(0.0);
                let initial = account
                    .as_ref()
                    .map(|a| a.initial_balance.to_f64().unwrap_or(0.0))
                    .unwrap_or(BOT_BALANCE as f64);
                let pnl = equity - initial;
                let spark: Vec<f64> = bot.spark.iter().copied().collect();
                BotInfo {
                    id: bot.id,
                    name: bot.name.clone(),
                    strategy: bot.strategy.as_str().to_string(),
                    status: bot.status.as_str().to_string(),
                    symbols: bot.symbols.iter().map(|s| s.0.clone()).collect(),
                    account_id: bot.account_id,
                    pnl,
                    pnl_pct: if initial > 0.0 {
                        pnl / initial * 100.0
                    } else {
                        0.0
                    },
                    trades: bot.trades,
                    win_rate: if bot.closed > 0 {
                        bot.wins as f64 / bot.closed as f64 * 100.0
                    } else {
                        0.0
                    },
                    max_drawdown: max_drawdown(&spark),
                    equity,
                    spark,
                    last_action: bot.last_action.clone(),
                    description: bot.strategy.description().to_string(),
                    cadence_ms: bot.cadence.as_millis() as u64,
                    risk: risk_label(bot.risk).to_string(),
                }
            })
            .collect()
    }

    pub fn toggle(&mut self, id: Uuid) -> bool {
        if let Some(bot) = self.bots.iter_mut().find(|bot| bot.id == id) {
            bot.status = match bot.status {
                BotStatus::Running => BotStatus::Paused,
                BotStatus::Paused => BotStatus::Running,
            };
            bot.last_action = match bot.status {
                BotStatus::Running => "Resumed".to_string(),
                BotStatus::Paused => "Paused by operator".to_string(),
            };
            return true;
        }
        false
    }

    pub fn create(&mut self, request: CreateBotRequest, engine: &TradingEngine) -> Option<Uuid> {
        let strategy = request
            .strategy
            .as_deref()
            .and_then(BotStrategy::parse)
            .unwrap_or(BotStrategy::Momentum);
        let market = request.market.as_deref().unwrap_or("Crypto");
        let symbols: Vec<&str> = match market.to_ascii_lowercase().as_str() {
            "stocks" | "equities" => vec!["AAPL", "MSFT", "NVDA", "TSLA"],
            "forex" | "fx" => vec!["EURUSD", "USDJPY", "GBPUSD"],
            _ => vec!["BTCUSDT", "ETHUSDT", "SOLUSDT"],
        };
        let risk = match request.risk.as_deref().unwrap_or("Medium") {
            "Low" | "low" => 0.02,
            "High" | "high" => 0.06,
            _ => 0.035,
        };
        let cadence = match strategy {
            BotStrategy::Noise => 1_500,
            BotStrategy::Quoter => 4_000,
            _ => 5_000,
        };
        let bot = Bot::new(
            request.name.trim(),
            strategy,
            &symbols,
            cadence,
            risk,
            BotStatus::Paused,
            engine,
        );
        let id = bot.id;
        self.bots.push(bot);
        Some(id)
    }

    /// Advance every running bot that is due for a decision.
    pub fn run_tick(&mut self, engine: &TradingEngine, market: &MockMarket, candles: &CandleStore) {
        let now = Instant::now();
        for index in 0..self.bots.len() {
            if self.bots[index].status != BotStatus::Running {
                continue;
            }
            if now.duration_since(self.bots[index].last_run) < self.bots[index].cadence {
                continue;
            }
            // Pull randomness before borrowing the bot mutably.
            let roll_a: f64 = self.rng.gen();
            let roll_b: f64 = self.rng.gen();
            let roll_c: f64 = self.rng.gen();
            let bot = &mut self.bots[index];
            bot.last_run = now;

            let symbol = bot.symbols[bot.cursor % bot.symbols.len()].clone();
            bot.cursor = bot.cursor.wrapping_add(1);

            let Some(instrument) = market.instrument(&symbol).cloned() else {
                continue;
            };
            let Some(quote) = market.get(&symbol) else {
                continue;
            };
            let price = quote.last_price;
            let equity = engine.account_equity(bot.account_id);
            if equity <= Decimal::ZERO {
                continue;
            }
            let position = engine.position(bot.account_id, &symbol);
            let held = position
                .as_ref()
                .map(|position| position.quantity)
                .unwrap_or_default();

            match bot.strategy {
                BotStrategy::Momentum => {
                    let closes = candles.closes(&symbol, Interval::M1, 60);
                    let fast = ema(&closes, 9);
                    let slow = ema(&closes, 21);
                    if fast > slow && held <= Decimal::ZERO {
                        buy(engine, bot, &instrument, &symbol, price, equity, 1.0);
                    } else if fast < slow && held > Decimal::ZERO {
                        sell(engine, bot, &symbol, price, held, &position);
                    }
                }
                BotStrategy::MeanReversion => {
                    let closes = candles.closes(&symbol, Interval::M1, 40);
                    if closes.len() >= 20 {
                        let window = &closes[closes.len() - 20..];
                        let mean = window.iter().sum::<f64>() / window.len() as f64;
                        let variance = window
                            .iter()
                            .map(|value| (value - mean).powi(2))
                            .sum::<f64>()
                            / window.len() as f64;
                        let sd = variance.sqrt().max(1e-9);
                        let z = (price.to_f64().unwrap_or(mean) - mean) / sd;
                        if z < -1.1 && held <= Decimal::ZERO {
                            buy(engine, bot, &instrument, &symbol, price, equity, 1.0);
                        } else if z > 1.1 && held > Decimal::ZERO {
                            sell(engine, bot, &symbol, price, held, &position);
                        }
                    }
                }
                BotStrategy::Breakout => {
                    let closes = candles.closes(&symbol, Interval::M1, 30);
                    if closes.len() >= 20 {
                        let window = &closes[closes.len() - 20..];
                        let high = window.iter().cloned().fold(f64::MIN, f64::max);
                        let low = window.iter().cloned().fold(f64::MAX, f64::min);
                        let current = price.to_f64().unwrap_or(high);
                        if current >= high * 0.9995 && held <= Decimal::ZERO {
                            buy(engine, bot, &instrument, &symbol, price, equity, 1.0);
                        } else if current <= low * 1.0005 && held > Decimal::ZERO {
                            sell(engine, bot, &symbol, price, held, &position);
                        }
                    }
                }
                BotStrategy::Noise => {
                    let scale = 0.35 + roll_b * 0.9;
                    if roll_a < 0.5 {
                        buy(engine, bot, &instrument, &symbol, price, equity, scale);
                    } else {
                        let qty = if held > Decimal::ZERO {
                            held
                        } else {
                            size_for(&instrument, price, notional(equity, bot.risk) * dec(scale))
                        };
                        sell(engine, bot, &symbol, price, qty, &position);
                    }
                }
                BotStrategy::Quoter => {
                    engine.cancel_open_orders_for_account(bot.account_id);
                    let tick = dec(instrument.tick_size.max(0.0001));
                    let quantity =
                        size_for(&instrument, price, notional(equity, bot.risk) / dec(2.0));
                    if quantity > Decimal::ZERO {
                        let _ = engine.place_order(PlaceOrderRequest {
                            account_id: bot.account_id,
                            symbol: symbol.0.clone(),
                            side: OrderSide::Buy,
                            r#type: OrderType::Limit,
                            price: Some(quote.bid - tick),
                            quantity,
                        });
                        let _ = engine.place_order(PlaceOrderRequest {
                            account_id: bot.account_id,
                            symbol: symbol.0.clone(),
                            side: OrderSide::Sell,
                            r#type: OrderType::Limit,
                            price: Some(quote.ask + tick),
                            quantity,
                        });
                        bot.last_action = format!(
                            "Quoting {} {:.prec$} / {:.prec$}",
                            symbol.0,
                            quote.bid,
                            quote.ask,
                            prec = instrument.decimals as usize
                        );
                    }
                }
            }

            // Sample equity for the bot's sparkline and stats.
            let equity = engine.account_equity(bot.account_id);
            bot.spark.push_back(equity.to_f64().unwrap_or(0.0));
            while bot.spark.len() > 32 {
                bot.spark.pop_front();
            }

            // Small chance of an operator-style status message for flavour.
            if roll_c < 0.02 {
                bot.last_action = format!("Scanning {} for the next setup", symbol.0);
            }
        }
    }
}

fn buy(
    engine: &TradingEngine,
    bot: &mut Bot,
    instrument: &crate::market::Instrument,
    symbol: &Symbol,
    price: Decimal,
    equity: Decimal,
    scale: f64,
) {
    let quantity = size_for(instrument, price, notional(equity, bot.risk) * dec(scale));
    if quantity <= Decimal::ZERO {
        return;
    }
    if engine
        .place_order(PlaceOrderRequest {
            account_id: bot.account_id,
            symbol: symbol.0.clone(),
            side: OrderSide::Buy,
            r#type: OrderType::Market,
            price: None,
            quantity,
        })
        .is_ok()
    {
        bot.trades += 1;
        bot.last_action = format!("Bought {} {}", quantity, symbol.0);
    }
}

fn sell(
    engine: &TradingEngine,
    bot: &mut Bot,
    symbol: &Symbol,
    price: Decimal,
    quantity: Decimal,
    position: &Option<Position>,
) {
    if quantity <= Decimal::ZERO {
        return;
    }
    if let Some(position) = position {
        if position.quantity > Decimal::ZERO {
            bot.closed += 1;
            if price > position.average_price {
                bot.wins += 1;
            }
        }
    }
    if engine
        .place_order(PlaceOrderRequest {
            account_id: bot.account_id,
            symbol: symbol.0.clone(),
            side: OrderSide::Sell,
            r#type: OrderType::Market,
            price: None,
            quantity,
        })
        .is_ok()
    {
        bot.trades += 1;
        bot.last_action = format!("Sold {} {}", quantity, symbol.0);
    }
}

fn notional(equity: Decimal, risk: f64) -> Decimal {
    equity * dec(risk)
}

fn size_for(instrument: &crate::market::Instrument, price: Decimal, notional: Decimal) -> Decimal {
    if price <= Decimal::ZERO || notional <= Decimal::ZERO {
        return Decimal::ZERO;
    }
    let raw = notional / price;
    let quantity = match instrument.market {
        MarketType::Stocks => raw.round_dp(0),
        MarketType::Forex => (raw / dec(1_000.0)).round_dp(0) * dec(1_000.0),
        MarketType::Crypto => raw.round_dp(4),
    };
    let minimum = match instrument.market {
        MarketType::Stocks => Decimal::ONE,
        MarketType::Forex => dec(1_000.0),
        MarketType::Crypto => dec(0.0001),
    };
    quantity.max(minimum)
}

fn dec(value: f64) -> Decimal {
    Decimal::from_f64_retain(value).unwrap_or_default()
}

fn ema(values: &[f64], period: usize) -> f64 {
    if values.is_empty() {
        return 0.0;
    }
    let k = 2.0 / (period as f64 + 1.0);
    let mut value = values[0];
    for next in &values[1..] {
        value = next * k + value * (1.0 - k);
    }
    value
}

fn max_drawdown(spark: &[f64]) -> f64 {
    let mut peak = f64::MIN;
    let mut worst: f64 = 0.0;
    for value in spark {
        peak = peak.max(*value);
        if peak > 0.0 {
            worst = worst.max((peak - value) / peak * 100.0);
        }
    }
    worst
}

fn risk_label(risk: f64) -> &'static str {
    if risk <= 0.025 {
        "Low"
    } else if risk >= 0.05 {
        "High"
    } else {
        "Medium"
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::market::MockMarket;

    #[test]
    fn creates_one_account_per_bot() {
        let engine = TradingEngine::new();
        let runner = BotRunner::new(&engine);
        assert_eq!(runner.bots.len(), 6);
        let accounts = engine.list_accounts();
        assert_eq!(accounts.len(), 6);
        for bot in &runner.bots {
            assert!(accounts.iter().any(|account| account.id == bot.account_id));
        }
    }

    #[test]
    fn noise_bot_trades_quickly() {
        let engine = TradingEngine::new();
        engine.seed_accounts();
        let mut runner = BotRunner::new(&engine);
        let market = MockMarket::with_seed(5);
        let candles = CandleStore::seed(&market);
        let noise = runner
            .bots
            .iter_mut()
            .find(|bot| bot.strategy == BotStrategy::Noise)
            .unwrap();
        noise.last_run = Instant::now() - Duration::from_secs(5);

        runner.run_tick(&engine, &market, &candles);
        let noise = runner
            .bots
            .iter()
            .find(|bot| bot.strategy == BotStrategy::Noise)
            .unwrap();
        assert!(
            noise.trades >= 1,
            "noise bot should trade on its first tick"
        );
    }

    #[test]
    fn toggling_changes_status() {
        let engine = TradingEngine::new();
        let mut runner = BotRunner::new(&engine);
        let id = runner.bots[0].id;
        assert!(runner.toggle(id));
        assert_eq!(runner.bots[0].status, BotStatus::Paused);
    }
}
