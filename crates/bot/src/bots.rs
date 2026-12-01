//! Automated paper traders.
//!
//! Bots are deliberately simple and deterministic-ish. They exist so the
//! terminal has live activity to show: some trade on one-minute signals, one
//! trades on noise, and one continuously quotes both sides of the book.
//! The strategies are intentionally simple and transparent.

use crate::candles::{CandleStore, Interval};
use crate::db::DbBot;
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

    fn parse(value: &str) -> Self {
        match value.to_ascii_lowercase().as_str() {
            "paused" => Self::Paused,
            _ => Self::Running,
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

    /// Flatten the sleeve into the row shape stored in `bot_sleeves`.
    pub fn record(&self) -> DbBot {
        DbBot {
            id: self.id,
            account_id: self.account_id,
            name: self.name.clone(),
            strategy: self.strategy.as_str().to_string(),
            symbols: self
                .symbols
                .iter()
                .map(|symbol| symbol.0.as_str())
                .collect::<Vec<_>>()
                .join(","),
            cadence_ms: self.cadence.as_millis() as i64,
            risk: self.risk,
            status: self.status.as_str().to_string(),
            cursor: self.cursor as i32,
            trades: self.trades as i64,
            wins: self.wins as i64,
            closed: self.closed as i64,
            last_action: self.last_action.clone(),
            spark: self
                .spark
                .iter()
                .map(|value| value.to_string())
                .collect::<Vec<_>>()
                .join(","),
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
    /// Rebuild sleeves from persisted rows. Records whose account no longer
    /// exists (or whose strategy/symbols cannot be parsed) are skipped rather
    /// than aborting hydration.
    pub fn restore(records: Vec<DbBot>, engine: &TradingEngine) -> Self {
        let mut bots = Vec::new();
        for record in records {
            let Some(strategy) = BotStrategy::parse(&record.strategy) else {
                tracing::warn!(bot = %record.id, "skipping bot with unknown strategy");
                continue;
            };
            let Some(account) = engine.account(record.account_id) else {
                tracing::warn!(bot = %record.id, "skipping bot with missing account");
                continue;
            };
            let symbols: Vec<Symbol> = record
                .symbols
                .split(',')
                .map(str::trim)
                .filter(|symbol| !symbol.is_empty())
                .map(Symbol::new)
                .collect();
            if symbols.is_empty() {
                tracing::warn!(bot = %record.id, "skipping bot with no symbols");
                continue;
            }
            let mut spark: VecDeque<f64> = record
                .spark
                .split(',')
                .filter_map(|value| value.trim().parse::<f64>().ok())
                .collect();
            if spark.is_empty() {
                spark.push_back(account.equity.to_f64().unwrap_or(BOT_BALANCE as f64));
            }
            while spark.len() > 32 {
                spark.pop_front();
            }
            bots.push(Bot {
                id: record.id,
                name: record.name,
                strategy,
                account_id: record.account_id,
                symbols,
                status: BotStatus::parse(&record.status),
                cadence: Duration::from_millis(record.cadence_ms.max(250) as u64),
                risk: record.risk,
                last_run: Instant::now(),
                cursor: record.cursor.max(0) as usize,
                trades: record.trades.max(0) as u64,
                wins: record.wins.max(0) as u64,
                closed: record.closed.max(0) as u64,
                last_action: record.last_action,
                spark,
            });
        }
        Self {
            bots,
            rng: StdRng::seed_from_u64(7),
        }
    }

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

    #[test]
    fn sleeves_round_trip_through_records() {
        let engine = TradingEngine::new();
        let mut runner = BotRunner::new(&engine);
        runner.bots[0].trades = 12;
        runner.bots[0].wins = 7;
        runner.bots[0].closed = 9;
        runner.bots[0].cursor = 3;
        runner.bots[0].last_action = "Bought 10 AAPL".to_string();
        runner.bots[0].spark.push_back(25_100.0);
        runner.bots[1].status = BotStatus::Paused;

        let records: Vec<DbBot> = runner.bots.iter().map(Bot::record).collect();
        let restored = BotRunner::restore(records, &engine);

        assert_eq!(restored.bots.len(), runner.bots.len());
        for (before, after) in runner.bots.iter().zip(restored.bots.iter()) {
            assert_eq!(before.id, after.id);
            assert_eq!(before.account_id, after.account_id);
            assert_eq!(before.strategy, after.strategy);
            assert_eq!(before.status, after.status);
            assert_eq!(before.symbols, after.symbols);
            assert_eq!(before.cursor, after.cursor);
            assert_eq!(before.trades, after.trades);
            assert_eq!(before.wins, after.wins);
            assert_eq!(before.closed, after.closed);
            assert_eq!(before.last_action, after.last_action);
            assert_eq!(before.spark, after.spark);
        }
    }
}
