use std::sync::{Arc, RwLock};

use chrono::Utc;

use crate::bots::BotRunner;
use crate::candles::CandleStore;
use crate::db::Db;
use crate::error::AppResult;
use crate::market::MockMarket;
use crate::model::TradingEngine;
use crate::types::{CashTransaction, OrderStatus};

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
    /// Local Supabase Postgres handle.
    pub db: Db,
    /// Deposit/withdrawal history for all user accounts.
    pub cash: Arc<RwLock<Vec<CashTransaction>>>,
}

impl AppState {
    pub fn new(db: Db) -> Self {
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
            db,
            cash: Arc::new(RwLock::new(Vec::new())),
        }
    }

    /// Restore users' accounts, positions, order history, fills, and cash
    /// movements from Postgres. Working orders are cancelled because the
    /// matching book itself is ephemeral.
    pub async fn hydrate(&self) -> AppResult<()> {
        for account in self.db.load_accounts().await? {
            self.engine.upsert_account(account);
        }

        let mut orders = self.db.load_orders().await?;
        for order in &mut orders {
            if matches!(
                order.status,
                OrderStatus::Pending | OrderStatus::Open | OrderStatus::PartiallyFilled
            ) {
                order.status = OrderStatus::Cancelled;
                order.updated_at = Utc::now();
                self.db.persist_order(order).await?;
            }
            self.engine.restore_order(order.clone());
        }

        let mut trades = self.db.load_trades(1_000).await?;
        trades.reverse();
        self.engine.restore_trades(trades);

        *self.cash.write().unwrap() = self.db.load_cash(500).await?;
        Ok(())
    }

    /// Seed the demo login when the database is empty.
    pub async fn seed_demo(&self) -> AppResult<()> {
        self.db.seed_demo(&self.engine).await
    }

    /// Create the default bot sleeves.
    pub fn seed_bots(&self) {
        let mut bots = self.bots.write().unwrap();
        if bots.bots.is_empty() {
            *bots = BotRunner::new(&self.engine);
        }
    }
}
