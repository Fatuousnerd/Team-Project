//! Tick-to-candle aggregation.
//!
//! Candles are derived from the simulated market rather than regenerated on
//! demand, so the chart, the bots, and any future model all see the same
//! history. Each interval keeps a capped ring buffer and is seeded with a
//! plausible past so a chart is never empty.

use crate::market::MockMarket;
use crate::types::{MarketType, Symbol};
use rand::{rngs::StdRng, Rng, SeedableRng};
use serde::{Deserialize, Serialize};
use std::collections::{HashMap, VecDeque};

const MAX_CANDLES: usize = 600;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum Interval {
    #[serde(rename = "1m")]
    M1,
    #[serde(rename = "5m")]
    M5,
    #[serde(rename = "15m")]
    M15,
    #[serde(rename = "1h")]
    H1,
    #[serde(rename = "1d")]
    D1,
}

impl Interval {
    pub const ALL: [Interval; 5] = [
        Interval::M1,
        Interval::M5,
        Interval::M15,
        Interval::H1,
        Interval::D1,
    ];

    pub fn parse(value: &str) -> Option<Self> {
        match value.to_ascii_lowercase().as_str() {
            "1m" => Some(Self::M1),
            "5m" => Some(Self::M5),
            "15m" => Some(Self::M15),
            "1h" => Some(Self::H1),
            "1d" => Some(Self::D1),
            _ => None,
        }
    }

    pub fn as_str(self) -> &'static str {
        match self {
            Self::M1 => "1m",
            Self::M5 => "5m",
            Self::M15 => "15m",
            Self::H1 => "1h",
            Self::D1 => "1d",
        }
    }

    pub fn millis(self) -> i64 {
        match self {
            Self::M1 => 60_000,
            Self::M5 => 300_000,
            Self::M15 => 900_000,
            Self::H1 => 3_600_000,
            Self::D1 => 86_400_000,
        }
    }

    fn seed_points(self) -> usize {
        match self {
            Self::M1 => 240,
            Self::M5 => 240,
            Self::M15 => 220,
            Self::H1 => 200,
            Self::D1 => 180,
        }
    }

    /// Cap historical volatility so daily candles do not look like penny stocks.
    fn historical_vol(self, market: MarketType) -> f64 {
        let scale = match market {
            MarketType::Stocks => 1.0,
            MarketType::Forex => 0.25,
            MarketType::Crypto => 2.2,
        };
        let base = match self {
            Self::M1 => 0.003,
            Self::M5 => 0.006,
            Self::M15 => 0.009,
            Self::H1 => 0.015,
            Self::D1 => 0.03,
        };
        base * scale
    }

    /// Average traded units per 250 ms simulation tick.
    fn tick_volume(self, market: MarketType) -> f64 {
        match market {
            MarketType::Stocks => 870.0,
            MarketType::Forex => 290_000.0,
            MarketType::Crypto => 42.0,
        }
    }
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize)]
pub struct Candle {
    /// Bucket start, epoch milliseconds.
    pub time: i64,
    pub open: f64,
    pub high: f64,
    pub low: f64,
    pub close: f64,
    pub volume: f64,
}

impl Candle {
    fn flat(time: i64, price: f64) -> Self {
        Self {
            time,
            open: price,
            high: price,
            low: price,
            close: price,
            volume: 0.0,
        }
    }
}

#[derive(Default)]
pub struct CandleStore {
    series: HashMap<(String, Interval), VecDeque<Candle>>,
}

impl CandleStore {
    /// Build a store with a seeded past for every instrument and interval.
    pub fn seed(market: &MockMarket) -> Self {
        let now = chrono::Utc::now().timestamp_millis();
        let mut series = HashMap::new();

        for instrument in market.instruments() {
            let Some(mid) = market.mid(&instrument.symbol) else {
                continue;
            };
            for interval in Interval::ALL {
                let step = interval.millis();
                let points = interval.seed_points();
                let bucket = now - now.rem_euclid(step);
                let mut rng = StdRng::seed_from_u64(
                    market.seed() ^ hash_str(&instrument.symbol.0) ^ (step as u64).rotate_left(17),
                );

                // Volatility per bucket grows with the square root of time,
                // then is capped per market/interval so history stays plausible.
                let ticks = (step as f64 / 250.0).max(1.0);
                let vol = (instrument.volatility * ticks.sqrt() * 1.5)
                    .min(interval.historical_vol(instrument.market));
                // Mean-reverting backward walk anchored to the current mid, so
                // seeded history stays in a believable range around the price
                // the rest of the terminal shows.
                let mut closes = vec![mid; points];
                let retention = 0.965;
                let mut value = mid;
                for index in (0..points - 1).rev() {
                    let shock = normal(&mut rng) * vol * mid;
                    value = mid + (value - mid) * retention + shock;
                    // Keep decorative history in a sane band around the quote
                    // the rest of the terminal is showing.
                    value = value.clamp(mid * 0.52, mid * 1.75);
                    closes[index] = value.max(f64::EPSILON);
                }

                let mut candles = VecDeque::with_capacity(points);
                for (index, close) in closes.iter().copied().enumerate() {
                    let open = if index == 0 {
                        close * (1.0 + normal(&mut rng) * vol * 0.4)
                    } else {
                        closes[index - 1]
                    };
                    let wick = (normal(&mut rng).abs() * vol * 0.9).min(0.05);
                    let high = open.max(close) * (1.0 + wick);
                    let low = open.min(close) * (1.0 - wick);
                    let volume =
                        interval.tick_volume(instrument.market) * ticks * rng.gen_range(0.55..1.45);
                    candles.push_back(Candle {
                        time: bucket - (points - 1 - index) as i64 * step,
                        open,
                        high,
                        low,
                        close,
                        volume,
                    });
                }
                if let Some(last) = candles.back_mut() {
                    last.close = mid;
                    last.high = last.high.max(mid);
                    last.low = last.low.min(mid);
                }
                series.insert((instrument.symbol.0.clone(), interval), candles);
            }
        }

        Self { series }
    }

    /// Fold one market tick into every interval.
    pub fn update(&mut self, market: &MockMarket) {
        let now = chrono::Utc::now().timestamp_millis();
        for instrument in market.instruments() {
            let Some(price) = market.mid(&instrument.symbol) else {
                continue;
            };
            let tick_volume = market.tick_volume(&instrument.symbol);
            for interval in Interval::ALL {
                let step = interval.millis();
                let bucket = now - now.rem_euclid(step);
                let series = self
                    .series
                    .entry((instrument.symbol.0.clone(), interval))
                    .or_default();
                match series.back_mut() {
                    Some(last) if last.time == bucket => {
                        last.high = last.high.max(price);
                        last.low = last.low.min(price);
                        last.close = price;
                        last.volume += tick_volume;
                    }
                    Some(last) => {
                        let mut candle = Candle::flat(bucket, price);
                        candle.open = last.close;
                        candle.high = last.close.max(price);
                        candle.low = last.close.min(price);
                        candle.volume = tick_volume;
                        series.push_back(candle);
                    }
                    None => series.push_back(Candle::flat(bucket, price)),
                }
                while series.len() > MAX_CANDLES {
                    series.pop_front();
                }
            }
        }
    }

    pub fn get(&self, symbol: &Symbol, interval: Interval, limit: usize) -> Vec<Candle> {
        let Some(series) = self.series.get(&(symbol.0.clone(), interval)) else {
            return Vec::new();
        };
        let take = limit.min(series.len());
        series.iter().skip(series.len() - take).copied().collect()
    }

    /// Closing prices for a symbol/interval, oldest first.
    pub fn closes(&self, symbol: &Symbol, interval: Interval, limit: usize) -> Vec<f64> {
        self.get(symbol, interval, limit)
            .into_iter()
            .map(|candle| candle.close)
            .collect()
    }
}

fn hash_str(value: &str) -> u64 {
    let mut hash = 0xcbf2_9ce4_8422_2325_u64;
    for byte in value.as_bytes() {
        hash ^= *byte as u64;
        hash = hash.wrapping_mul(0x0000_0100_0000_01b3);
    }
    hash
}

fn normal(rng: &mut StdRng) -> f64 {
    let u1: f64 = rng.gen::<f64>().max(1e-9);
    let u2: f64 = rng.gen();
    (-2.0 * u1.ln()).sqrt() * (2.0 * std::f64::consts::PI * u2).cos()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn seeds_every_interval() {
        let market = MockMarket::with_seed(11);
        let store = CandleStore::seed(&market);
        let symbol = Symbol::new("AAPL");
        for interval in Interval::ALL {
            let candles = store.get(&symbol, interval, 500);
            assert!(candles.len() >= 100, "{interval:?} was short");
            assert!(candles.windows(2).all(|pair| pair[0].time < pair[1].time));
        }
    }

    #[test]
    fn updates_the_current_bucket() {
        let market = MockMarket::with_seed(11);
        let mut store = CandleStore::seed(&market);
        let symbol = Symbol::new("BTCUSDT");
        let before = store.get(&symbol, Interval::M1, 5);
        store.update(&market);
        let after = store.get(&symbol, Interval::M1, 5);
        assert_eq!(before.last().unwrap().time, after.last().unwrap().time);
        assert!(after.last().unwrap().volume >= before.last().unwrap().volume);
    }

    #[test]
    fn parses_interval_labels() {
        assert_eq!(Interval::parse("1m"), Some(Interval::M1));
        assert_eq!(Interval::parse("1D"), Some(Interval::D1));
        assert_eq!(Interval::parse("2h"), None);
    }

    #[test]
    fn seeded_history_hugs_the_current_price() {
        let market = MockMarket::with_seed(11);
        let store = CandleStore::seed(&market);
        for symbol in ["AAPL", "EURUSD", "BTCUSDT"] {
            let symbol = Symbol::new(symbol);
            let mid = market.mid(&symbol).unwrap();
            for interval in Interval::ALL {
                for candle in store.get(&symbol, interval, 500) {
                    assert!(
                        candle.close > mid * 0.5 && candle.close < mid * 2.0,
                        "{symbol:?} {interval:?} seeded {:.2} against mid {mid:.2}",
                        candle.close
                    );
                }
            }
        }
    }
}
