use std::sync::{Arc, RwLock};

use chrono::Utc;

use crate::bots::BotRunner;
use crate::candles::CandleStore;
use crate::db::Db;
use crate::error::AppResult;
use crate::market::MockMarket;
use crate::model::TradingEngine;
use crate::types::{Account, CashTransaction, OrderStatus};
use uuid::Uuid;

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

    /// Seed the starter login when the database is empty.
    pub async fn seed_demo(&self) -> AppResult<()> {
        self.db.seed_demo(&self.engine).await
    }

    /// Load persisted bot sleeves. On a fresh database, create the default
    /// sleeves and write them back so the next start restores the same ones.
    pub async fn restore_or_seed_bots(&self) -> AppResult<()> {
        let records = self.db.load_bots().await?;
        if !records.is_empty() {
            let runner = BotRunner::restore(records, &self.engine);
            if !runner.bots.is_empty() {
                let count = runner.bots.len();
                *self.bots.write().unwrap() = runner;
                tracing::info!(bots = count, "restored bot sleeves from Postgres");
                return Ok(());
            }
            tracing::warn!("bot rows existed but none could be restored; seeding defaults");
        }

        {
            let mut bots = self.bots.write().unwrap();
            *bots = BotRunner::new(&self.engine);
        }
        self.persist_bots().await?;
        tracing::info!("seeded default bot sleeves");
        Ok(())
    }

    /// Persist one sleeve and its account/positions immediately (used after an
    /// operator pauses, resumes, or creates a bot).
    pub async fn persist_bot(&self, id: Uuid) -> AppResult<()> {
        let pair = {
            let bots = self.bots.read().unwrap();
            bots.bots.iter().find(|bot| bot.id == id).and_then(|bot| {
                self.engine
                    .account(bot.account_id)
                    .map(|account| (account, bot.record()))
            })
        };
        if let Some((account, record)) = pair {
            self.db.persist_account(&account).await?;
            self.db.persist_bot(&record).await?;
        }
        Ok(())
    }

    /// Periodic checkpoint for every sleeve: cash, positions, counters, status,
    /// and the sparkline sample. The matching book is still rebuilt in memory,
    /// so open bot orders do not survive (they are cancelled on restore).
    pub async fn persist_bots(&self) -> AppResult<()> {
        let pairs: Vec<(Account, crate::db::DbBot)> = {
            let bots = self.bots.read().unwrap();
            bots.bots
                .iter()
                .filter_map(|bot| {
                    self.engine
                        .account(bot.account_id)
                        .map(|account| (account, bot.record()))
                })
                .collect()
        };
        for (account, record) in pairs {
            self.db.persist_account(&account).await?;
            self.db.persist_bot(&record).await?;
        }
        Ok(())
    }
}
