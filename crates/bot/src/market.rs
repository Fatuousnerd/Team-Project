//! Simulated market data.
//!
//! The mock is deliberately more than a random walk: a shared market factor,
//! per-instrument volatility, slowly switching regimes, and occasional gaps
//! make the tape move in ways a trading bot can actually react to. Prices are
//! generated in `f64` and rounded to `Decimal` at the API boundary.

use crate::types::*;
use chrono::{Timelike, Utc};
use rand::{rngs::StdRng, Rng, SeedableRng};
use rust_decimal::Decimal;
use std::collections::{HashMap, VecDeque};
use std::f64::consts::PI;

const SPARK_POINTS: usize = 40;

/// Volatility per 250 ms tick. Chosen to resemble the asset class while still
/// giving a demo chart visible movement over a minute.
const STOCK_VOL: f64 = 0.00016;
const FOREX_VOL: f64 = 0.000035;
const CRYPTO_VOL: f64 = 0.00045;

/// Pull toward each instrument's base price per tick. This is deliberately
/// weak (about a six-hour half-life) so intraday trends can run, while very
/// long demo sessions stay in a believable range.
const REVERSION: f64 = 0.00003;

#[derive(Debug, Clone)]
pub struct Instrument {
    pub symbol: Symbol,
    pub name: String,
    pub market: MarketType,
    pub base_price: f64,
    pub volatility: f64,
    /// Sensitivity to the shared market factor.
    pub beta: f64,
    pub decimals: u32,
    pub tick_size: f64,
}

impl Instrument {
    fn new(
        symbol: &str,
        name: &str,
        market: MarketType,
        base_price: f64,
        decimals: u32,
        tick_size: f64,
    ) -> Self {
        let (volatility, beta) = match market {
            MarketType::Stocks => (STOCK_VOL, 1.0),
            MarketType::Forex => (FOREX_VOL, 0.28),
            MarketType::Crypto => (CRYPTO_VOL, 0.85),
        };
        Self {
            symbol: Symbol::new(symbol),
            name: name.to_string(),
            market,
            base_price,
            volatility,
            beta,
            decimals,
            tick_size,
        }
    }
}

fn instruments() -> Vec<Instrument> {
    use MarketType::{Crypto, Forex, Stocks};
    let mut out = Vec::new();

    let stocks = [
        ("AAPL", "Apple Inc.", 228.42),
        ("MSFT", "Microsoft Corp.", 468.90),
        ("NVDA", "NVIDIA Corp.", 164.22),
        ("TSLA", "Tesla, Inc.", 342.18),
        ("AMZN", "Amazon.com, Inc.", 231.07),
        ("GOOGL", "Alphabet Inc.", 205.64),
        ("META", "Meta Platforms, Inc.", 612.76),
        ("AMD", "Advanced Micro Devices", 142.35),
        ("NFLX", "Netflix, Inc.", 905.40),
        ("JPM", "JPMorgan Chase & Co.", 248.12),
        ("V", "Visa Inc.", 312.55),
        ("MA", "Mastercard Inc.", 528.30),
        ("DIS", "Walt Disney Co.", 112.80),
        ("BA", "Boeing Co.", 178.40),
        ("KO", "Coca-Cola Co.", 62.35),
        ("PEP", "PepsiCo, Inc.", 168.20),
        ("XOM", "Exxon Mobil Corp.", 118.45),
        ("CVX", "Chevron Corp.", 156.90),
        ("WMT", "Walmart Inc.", 92.15),
        ("COST", "Costco Wholesale Corp.", 982.40),
    ];
    for (symbol, name, price) in stocks {
        out.push(Instrument::new(symbol, name, Stocks, price, 2, 0.01));
    }

    let forex = [
        ("EURUSD", "Euro / US Dollar", 1.0862, 4, 0.0001),
        ("GBPUSD", "British Pound / US Dollar", 1.2718, 4, 0.0001),
        ("USDJPY", "US Dollar / Japanese Yen", 156.42, 2, 0.01),
        ("AUDUSD", "Australian Dollar / US Dollar", 0.6641, 4, 0.0001),
        ("USDCAD", "US Dollar / Canadian Dollar", 1.3724, 4, 0.0001),
        ("USDCHF", "US Dollar / Swiss Franc", 0.8842, 4, 0.0001),
        (
            "NZDUSD",
            "New Zealand Dollar / US Dollar",
            0.6012,
            4,
            0.0001,
        ),
        ("EURGBP", "Euro / British Pound", 0.8540, 4, 0.0001),
        ("EURJPY", "Euro / Japanese Yen", 169.88, 2, 0.01),
        ("GBPJPY", "British Pound / Japanese Yen", 198.90, 2, 0.01),
        (
            "AUDJPY",
            "Australian Dollar / Japanese Yen",
            103.86,
            2,
            0.01,
        ),
        ("USDMXN", "US Dollar / Mexican Peso", 17.42, 4, 0.0001),
    ];
    for (symbol, name, price, decimals, tick) in forex {
        out.push(Instrument::new(symbol, name, Forex, price, decimals, tick));
    }

    let crypto = [
        ("BTCUSDT", "Bitcoin / Tether", 96_540.20, 2, 0.10),
        ("ETHUSDT", "Ethereum / Tether", 3_324.80, 2, 0.01),
        ("SOLUSDT", "Solana / Tether", 198.42, 2, 0.01),
        ("ADAUSDT", "Cardano / Tether", 0.9214, 4, 0.0001),
        ("DOGEUSDT", "Dogecoin / Tether", 0.3182, 4, 0.0001),
        ("XRPUSDT", "XRP / Tether", 2.2416, 4, 0.0001),
        ("BNBUSDT", "BNB / Tether", 682.10, 2, 0.01),
        ("AVAXUSDT", "Avalanche / Tether", 38.42, 2, 0.01),
        ("DOTUSDT", "Polkadot / Tether", 7.18, 2, 0.01),
        ("LINKUSDT", "Chainlink / Tether", 22.64, 2, 0.01),
        ("LTCUSDT", "Litecoin / Tether", 104.20, 2, 0.01),
        ("MATICUSDT", "Polygon / Tether", 0.4820, 4, 0.0001),
    ];
    for (symbol, name, price, decimals, tick) in crypto {
        out.push(Instrument::new(symbol, name, Crypto, price, decimals, tick));
    }

    out
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Regime {
    Quiet,
    Trending,
    Volatile,
}

impl Regime {
    fn scale(self) -> f64 {
        match self {
            Regime::Quiet => 0.55,
            Regime::Trending => 1.15,
            Regime::Volatile => 2.3,
        }
    }
}

#[derive(Debug, Clone)]
struct InstrumentState {
    price: f64,
    prev_close: f64,
    high: f64,
    low: f64,
    volume: f64,
    tick_volume: f64,
    spark: VecDeque<f64>,
    /// Normalized volatility state (GARCH-like clustering).
    variance: f64,
}

impl InstrumentState {
    fn new(price: f64, spark: VecDeque<f64>) -> Self {
        Self {
            price,
            prev_close: price,
            high: price,
            low: price,
            volume: 0.0,
            tick_volume: 0.0,
            spark,
            variance: 1.0,
        }
    }
}

pub struct MockMarket {
    instruments: Vec<Instrument>,
    by_symbol: HashMap<String, usize>,
    states: HashMap<String, InstrumentState>,
    rng: StdRng,
    regime: Regime,
    regime_left: u32,
    /// Signed drift applied while the market is trending.
    regime_drift: f64,
    market_factor: f64,
    seed: u64,
}

impl MockMarket {
    pub fn new() -> Self {
        Self::with_seed(seed_from_env())
    }

    pub fn with_seed(seed: u64) -> Self {
        let mut rng = StdRng::seed_from_u64(seed);
        let instruments = instruments();
        let mut by_symbol = HashMap::new();
        let mut states = HashMap::new();

        for (index, instrument) in instruments.iter().enumerate() {
            by_symbol.insert(instrument.symbol.0.clone(), index);
            // Seed a short backward walk so sparklines and charts are populated
            // the moment the UI connects.
            let mut spark = VecDeque::with_capacity(SPARK_POINTS);
            let mut value = instrument.base_price;
            for _ in 0..SPARK_POINTS {
                spark.push_front(value);
                value /= 1.0 + normal(&mut rng) * instrument.volatility * 1.6;
            }
            states.insert(
                instrument.symbol.0.clone(),
                InstrumentState::new(instrument.base_price, spark),
            );
        }

        Self {
            instruments,
            by_symbol,
            states,
            rng,
            regime: Regime::Quiet,
            regime_left: 800,
            regime_drift: 0.0,
            market_factor: 0.0,
            seed,
        }
    }

    pub fn seed(&self) -> u64 {
        self.seed
    }

    pub fn instruments(&self) -> &[Instrument] {
        &self.instruments
    }

    pub fn instrument(&self, symbol: &Symbol) -> Option<&Instrument> {
        self.by_symbol
            .get(&symbol.0)
            .and_then(|index| self.instruments.get(*index))
    }

    /// Advance every symbol by one simulated tick (250 ms by default).
    pub fn tick(&mut self) {
        if self.regime_left == 0 {
            let roll: f64 = self.rng.gen();
            self.regime = if roll < 0.45 {
                Regime::Quiet
            } else if roll < 0.78 {
                Regime::Trending
            } else {
                Regime::Volatile
            };
            // Trending regimes lean in a random direction rather than always
            // up; the pull toward the base price below keeps long sessions
            // from drifting into absurd territory.
            self.regime_drift = if self.regime == Regime::Trending {
                let magnitude = self.rng.gen_range(0.12..0.28);
                if self.rng.gen::<bool>() {
                    magnitude
                } else {
                    -magnitude
                }
            } else {
                0.0
            };
            self.regime_left = self.rng.gen_range(600..2_400);
        }
        self.regime_left -= 1;

        let scale = self.regime.scale();
        self.market_factor = normal(&mut self.rng) * scale;

        for instrument in &self.instruments {
            let Some(state) = self.states.get_mut(&instrument.symbol.0) else {
                continue;
            };

            // Volatility clusters: quiet stretches are followed by bursts,
            // which keeps the tape from looking like uniform white noise.
            let vol_mult = state.variance.sqrt().clamp(0.55, 2.4);

            let deviation = (state.price - instrument.base_price) / instrument.base_price;
            let reversion = -deviation * REVERSION;

            let idio = normal(&mut self.rng);
            let mut ret = instrument.beta * self.market_factor * instrument.volatility * vol_mult
                + idio * instrument.volatility * scale * vol_mult
                + self.regime_drift * instrument.beta * instrument.volatility * 0.03
                + reversion;

            // Rare gaps keep the tape from looking too smooth.
            if self.rng.gen::<f64>() < 0.00015 {
                let jump = self.rng.gen_range(0.001..0.008)
                    * match instrument.market {
                        MarketType::Stocks => 1.0,
                        MarketType::Forex => 0.25,
                        MarketType::Crypto => 1.6,
                    };
                ret += if self.rng.gen::<bool>() { jump } else { -jump };
            }

            state.price = (state.price * (1.0 + ret)).max(instrument.tick_size);
            state.high = state.high.max(state.price);
            state.low = state.low.min(state.price);

            let normalized = (ret / (instrument.volatility * vol_mult)).clamp(-8.0, 8.0);
            state.variance =
                (state.variance * 0.985 + normalized * normalized * 0.015).clamp(0.25, 5.0);

            let session = match instrument.market {
                MarketType::Stocks => session_volume_multiplier(),
                MarketType::Forex | MarketType::Crypto => 1.0,
            };
            state.tick_volume = match instrument.market {
                MarketType::Stocks => self.rng.gen_range(40.0..1_200.0),
                MarketType::Forex => self.rng.gen_range(20_000.0..400_000.0),
                MarketType::Crypto => self.rng.gen_range(0.2..60.0),
            } * (0.4 + (ret.abs() / instrument.volatility).min(4.0))
                * session;
            state.volume += state.tick_volume;
            state.spark.push_back(state.price);
            if state.spark.len() > SPARK_POINTS {
                state.spark.pop_front();
            }
        }
    }

    pub fn mid(&self, symbol: &Symbol) -> Option<f64> {
        self.states.get(&symbol.0).map(|state| state.price)
    }

    pub fn tick_volume(&self, symbol: &Symbol) -> f64 {
        self.states
            .get(&symbol.0)
            .map(|state| state.tick_volume)
            .unwrap_or(0.0)
    }

    pub fn get(&self, symbol: &Symbol) -> Option<MarketData> {
        let instrument = self.instrument(symbol)?;
        let state = self.states.get(&symbol.0)?;
        Some(to_market_data(instrument, state))
    }

    pub fn list(&self) -> Vec<MarketData> {
        let mut rows: Vec<MarketData> = self
            .instruments
            .iter()
            .filter_map(|instrument| {
                self.states
                    .get(&instrument.symbol.0)
                    .map(|state| to_market_data(instrument, state))
            })
            .collect();
        rows.sort_by(|a, b| a.symbol.0.cmp(&b.symbol.0));
        rows
    }

    pub fn symbols(&self) -> Vec<Symbol> {
        self.instruments
            .iter()
            .map(|instrument| instrument.symbol.clone())
            .collect()
    }
}

impl Default for MockMarket {
    fn default() -> Self {
        Self::new()
    }
}

fn to_market_data(instrument: &Instrument, state: &InstrumentState) -> MarketData {
    let half_spread = (instrument.tick_size * 0.5).max(state.price * 0.00002);
    MarketData {
        symbol: instrument.symbol.clone(),
        name: instrument.name.clone(),
        market: instrument.market,
        bid: round(state.price - half_spread, instrument.decimals),
        ask: round(state.price + half_spread, instrument.decimals),
        last_price: round(state.price, instrument.decimals),
        prev_close: round(state.prev_close, instrument.decimals),
        high: round(state.high, instrument.decimals),
        low: round(state.low, instrument.decimals),
        volume: round(state.volume, 2),
        decimals: instrument.decimals,
        spark: state.spark.iter().copied().collect(),
        timestamp: Utc::now(),
    }
}

pub fn round(value: f64, decimals: u32) -> Decimal {
    Decimal::from_f64_retain(value)
        .unwrap_or_default()
        .round_dp(decimals)
}

fn seed_from_env() -> u64 {
    std::env::var("MOCK_SEED")
        .ok()
        .and_then(|value| value.parse().ok())
        .unwrap_or(42)
}

/// Crude U-shaped intraday activity profile for stock volume.
fn session_volume_multiplier() -> f64 {
    match Utc::now().hour() {
        13..=20 => 1.35,
        7..=12 => 1.15,
        21..=23 => 0.85,
        _ => 0.65,
    }
}

fn normal(rng: &mut StdRng) -> f64 {
    // Box-Muller. Guard the log against zero.
    let u1: f64 = rng.gen::<f64>().max(1e-9);
    let u2: f64 = rng.gen();
    (-2.0 * u1.ln()).sqrt() * (2.0 * PI * u2).cos()
}

#[cfg(test)]
mod tests {
    use super::*;
    use rust_decimal::prelude::ToPrimitive;

    #[test]
    fn builds_a_broad_universe() {
        let market = MockMarket::with_seed(7);
        assert_eq!(market.list().len(), 44);
        assert!(market.get(&Symbol::new("BTCUSDT")).is_some());
        assert!(market.get(&Symbol::new("EURUSD")).is_some());
    }

    #[test]
    fn ticks_keep_prices_positive_and_move_them() {
        let mut market = MockMarket::with_seed(7);
        let before: Vec<Decimal> = market.list().iter().map(|m| m.last_price).collect();
        for _ in 0..50 {
            market.tick();
        }
        let after = market.list();
        assert!(after.iter().all(|m| m.last_price > Decimal::ZERO));
        assert!(after
            .iter()
            .zip(before)
            .any(|(new, old)| new.last_price != old));
    }

    #[test]
    fn same_seed_is_reproducible() {
        let mut a = MockMarket::with_seed(99);
        let mut b = MockMarket::with_seed(99);
        for _ in 0..25 {
            a.tick();
            b.tick();
        }
        let left = a.list();
        let right = b.list();
        assert_eq!(left.len(), right.len());
        for (l, r) in left.iter().zip(right.iter()) {
            assert_eq!(l.last_price, r.last_price);
        }
    }

    #[test]
    fn spark_is_capped() {
        let mut market = MockMarket::with_seed(3);
        for _ in 0..200 {
            market.tick();
        }
        let quote = market.get(&Symbol::new("AAPL")).unwrap();
        assert_eq!(quote.spark.len(), SPARK_POINTS);
    }

    #[test]
    fn prices_stay_anchored_over_long_sessions() {
        let mut market = MockMarket::with_seed(17);
        for _ in 0..20_000 {
            market.tick();
        }
        for instrument in market.instruments() {
            let quote = market.get(&instrument.symbol).unwrap();
            let ratio = quote.last_price.to_f64().unwrap() / instrument.base_price;
            assert!(
                (0.4..2.5).contains(&ratio),
                "{} drifted to {ratio:.2}x its base",
                instrument.symbol.0
            );
        }
    }

    #[test]
    fn one_minute_moves_look_like_their_asset_class() {
        use MarketType::{Crypto, Forex, Stocks};

        let mut market = MockMarket::with_seed(23);
        let mut moves: HashMap<MarketType, Vec<f64>> = HashMap::new();
        let mut previous: HashMap<String, f64> = market
            .list()
            .into_iter()
            .map(|quote| (quote.symbol.0, quote.last_price.to_f64().unwrap()))
            .collect();

        for _ in 0..30 {
            for _ in 0..240 {
                market.tick();
            }
            for quote in market.list() {
                let price = quote.last_price.to_f64().unwrap();
                if let Some(start) = previous.insert(quote.symbol.0.clone(), price) {
                    moves
                        .entry(quote.market)
                        .or_default()
                        .push((price / start).ln().abs());
                }
            }
        }

        let percentile = |market_type: MarketType, p: f64| {
            let mut values = moves.get(&market_type).cloned().unwrap_or_default();
            values.sort_by(|a, b| a.partial_cmp(b).unwrap());
            let index = ((values.len() as f64 - 1.0) * p).round() as usize;
            values[index]
        };

        assert!(percentile(Stocks, 0.9) < 0.012, "stocks move too much");
        assert!(percentile(Forex, 0.9) < 0.004, "FX moves too much");
        assert!(percentile(Crypto, 0.9) < 0.025, "crypto moves too much");
    }
}
