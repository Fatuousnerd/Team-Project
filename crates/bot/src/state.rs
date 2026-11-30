use std::sync::{Arc, RwLock};

use crate::bots::BotRunner;
use crate::candles::CandleStore;
use crate::market::MockMarket;
use crate::model::TradingEngine;

#[derive(Clone)]
pub struct AppState {
    pub engine: Arc<TradingEngine>,
    /// Same `RwLock<MockMarket>` held by the engine, exposed separately so the
    /// price-ticker task and the WebSocket feed can read/write it directly.
    pub market: Arc<RwLock<MockMarket>>,
    /// Aggregated OHLC history for every symbol and interval.
    pub candles: Arc<RwLock<CandleStore>>,
    /// Automated paper traders and their accounts.
    pub bots: Arc<RwLock<BotRunner>>,
}

impl AppState {
    pub fn new() -> Self {
        let engine = Arc::new(TradingEngine::new());
        let market = engine.market.clone();
        let candles = {
            let market = market.read().unwrap();
            Arc::new(RwLock::new(CandleStore::seed(&market)))
        };
        Self {
            engine,
            market,
            candles,
            bots: Arc::new(RwLock::new(BotRunner::default())),
        }
    }

    /// Create the default bot sleeves. Call after `seed_accounts` so the demo
    /// accounts keep their names.
    pub fn seed_bots(&self) {
        let mut bots = self.bots.write().unwrap();
        if bots.bots.is_empty() {
            *bots = BotRunner::new(&self.engine);
        }
    }
}

impl Default for AppState {
    fn default() -> Self {
        Self::new()
    }
}
