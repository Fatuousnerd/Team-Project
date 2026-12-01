//! Local Supabase Postgres persistence.
//!
//! The engine keeps hot state in memory and mirrors durable parts (users,
//! sessions, accounts, positions, orders, fills, cash movements) into Postgres.
//! The schema is idempotent and applied on every start.

use chrono::{DateTime, Utc};
use rust_decimal::Decimal;
use sqlx::postgres::{PgPool, PgPoolOptions};
use sqlx::Row;
use std::collections::HashMap;
use uuid::Uuid;

use crate::auth::hash_password;
use crate::error::{AppError, AppResult};
use crate::model::TradingEngine;
use crate::types::*;

const SCHEMA: &str = include_str!("../../../supabase/migrations/0001_init.sql");

#[derive(Debug, Clone)]
pub struct DbUser {
    pub id: Uuid,
    pub email: String,
    pub display_name: String,
    pub password_hash: String,
    pub created_at: DateTime<Utc>,
}

/// One persisted bot sleeve. Kept separate from `bots::Bot` so the database
/// layer does not need to know how the strategy loop is implemented.
#[derive(Debug, Clone)]
pub struct DbBot {
    pub id: Uuid,
    pub account_id: Uuid,
    pub name: String,
    pub strategy: String,
    pub symbols: String,
    pub cadence_ms: i64,
    pub risk: f64,
    pub status: String,
    pub cursor: i32,
    pub trades: i64,
    pub wins: i64,
    pub closed: i64,
    pub last_action: String,
    pub spark: String,
}

#[derive(Clone)]
pub struct Db {
    pool: PgPool,
}

impl Db {
    pub async fn connect(url: &str) -> AppResult<Self> {
        let pool = PgPoolOptions::new().max_connections(8).connect(url).await?;
        Ok(Self { pool })
    }

    pub async fn migrate(&self) -> AppResult<()> {
        sqlx::raw_sql(SCHEMA).execute(&self.pool).await?;
        Ok(())
    }

    pub async fn ping(&self) -> bool {
        sqlx::query("select 1")
            .fetch_optional(&self.pool)
            .await
            .is_ok()
    }

    // ----- users & sessions -----

    pub async fn count_users(&self) -> AppResult<i64> {
        let row = sqlx::query("select count(*) as count from app_users")
            .fetch_one(&self.pool)
            .await?;
        Ok(row.try_get("count")?)
    }

    pub async fn create_user(
        &self,
        email: &str,
        display_name: &str,
        password_hash: &str,
    ) -> AppResult<DbUser> {
        let id = Uuid::new_v4();
        let created_at = Utc::now();
        let result = sqlx::query(
            "insert into app_users (id, email, display_name, password_hash, created_at)
             values ($1, $2, $3, $4, $5)",
        )
        .bind(id)
        .bind(email)
        .bind(display_name)
        .bind(password_hash)
        .bind(created_at)
        .execute(&self.pool)
        .await;

        match result {
            Ok(_) => Ok(DbUser {
                id,
                email: email.to_string(),
                display_name: display_name.to_string(),
                password_hash: password_hash.to_string(),
                created_at,
            }),
            Err(sqlx::Error::Database(error)) if error.is_unique_violation() => Err(
                AppError::Conflict("An account with that email already exists.".to_string()),
            ),
            Err(error) => Err(error.into()),
        }
    }

    pub async fn find_user_by_email(&self, email: &str) -> AppResult<Option<DbUser>> {
        let row = sqlx::query(
            "select id, email, display_name, password_hash, created_at
             from app_users where lower(email) = lower($1)",
        )
        .bind(email)
        .fetch_optional(&self.pool)
        .await?;
        row.map(|row| -> AppResult<DbUser> {
            Ok(DbUser {
                id: row.try_get("id")?,
                email: row.try_get("email")?,
                display_name: row.try_get("display_name")?,
                password_hash: row.try_get("password_hash")?,
                created_at: row.try_get("created_at")?,
            })
        })
        .transpose()
    }

    pub async fn create_session(
        &self,
        user_id: Uuid,
        token_hash: &str,
        expires_at: DateTime<Utc>,
    ) -> AppResult<()> {
        sqlx::query(
            "insert into app_sessions (token_hash, user_id, expires_at) values ($1, $2, $3)",
        )
        .bind(token_hash)
        .bind(user_id)
        .bind(expires_at)
        .execute(&self.pool)
        .await?;
        Ok(())
    }

    pub async fn user_for_token(&self, token_hash: &str) -> AppResult<Option<DbUser>> {
        let row = sqlx::query(
            "select u.id, u.email, u.display_name, u.password_hash, u.created_at
             from app_sessions s
             join app_users u on u.id = s.user_id
             where s.token_hash = $1 and s.expires_at > now()",
        )
        .bind(token_hash)
        .fetch_optional(&self.pool)
        .await?;
        row.map(|row| -> AppResult<DbUser> {
            Ok(DbUser {
                id: row.try_get("id")?,
                email: row.try_get("email")?,
                display_name: row.try_get("display_name")?,
                password_hash: row.try_get("password_hash")?,
                created_at: row.try_get("created_at")?,
            })
        })
        .transpose()
    }

    pub async fn delete_session(&self, token_hash: &str) -> AppResult<()> {
        sqlx::query("delete from app_sessions where token_hash = $1")
            .bind(token_hash)
            .execute(&self.pool)
            .await?;
        Ok(())
    }

    // ----- trading accounts -----

    pub async fn load_accounts(&self) -> AppResult<Vec<Account>> {
        let rows = sqlx::query(
            "select id, user_id, name, kind, balance, initial_balance, realized_pnl
             from trading_accounts order by created_at",
        )
        .fetch_all(&self.pool)
        .await?;

        let accounts: Vec<Account> = rows
            .into_iter()
            .map(|row| -> AppResult<Account> {
                let balance: Decimal = row.try_get("balance")?;
                let owner_id: Option<Uuid> = row.try_get("user_id")?;
                Ok(Account {
                    id: row.try_get("id")?,
                    owner_id,
                    name: row.try_get("name")?,
                    kind: row.try_get("kind")?,
                    balance,
                    equity: balance,
                    margin_used: Decimal::ZERO,
                    buying_power: balance * Decimal::from(2),
                    day_pnl: Decimal::ZERO,
                    realized_pnl: row.try_get("realized_pnl")?,
                    initial_balance: row.try_get("initial_balance")?,
                    positions: Vec::new(),
                })
            })
            .collect::<AppResult<Vec<_>>>()?;

        let mut accounts: Vec<Account> = accounts;
        let mut positions: HashMap<Uuid, Vec<Position>> = HashMap::new();
        let position_rows =
            sqlx::query("select account_id, symbol, quantity, average_price from positions")
                .fetch_all(&self.pool)
                .await?;
        for row in position_rows {
            let account_id: Uuid = row.try_get("account_id")?;
            positions.entry(account_id).or_default().push(Position {
                symbol: Symbol::new(row.try_get::<String, _>("symbol")?),
                quantity: row.try_get("quantity")?,
                average_price: row.try_get("average_price")?,
                unrealized_pnl: Decimal::ZERO,
            });
        }
        for account in &mut accounts {
            if let Some(loaded) = positions.remove(&account.id) {
                account.positions = loaded;
            }
        }

        Ok(accounts)
    }

    /// Insert or update an account together with its current positions.
    /// `owner_id` is null for bot sleeves, which share the account table with
    /// user accounts but never appear in a user's account list.
    pub async fn persist_account(&self, account: &Account) -> AppResult<()> {
        let mut tx = self.pool.begin().await?;
        sqlx::query(
            "insert into trading_accounts
                (id, user_id, name, kind, balance, initial_balance, realized_pnl)
             values ($1, $2, $3, $4, $5, $6, $7)
             on conflict (id) do update set
                name = excluded.name,
                kind = excluded.kind,
                balance = excluded.balance,
                initial_balance = excluded.initial_balance,
                realized_pnl = excluded.realized_pnl",
        )
        .bind(account.id)
        .bind(account.owner_id)
        .bind(&account.name)
        .bind(&account.kind)
        .bind(account.balance)
        .bind(account.initial_balance)
        .bind(account.realized_pnl)
        .execute(&mut *tx)
        .await?;

        sqlx::query("delete from positions where account_id = $1")
            .bind(account.id)
            .execute(&mut *tx)
            .await?;
        for position in &account.positions {
            if position.quantity == Decimal::ZERO {
                continue;
            }
            sqlx::query(
                "insert into positions (account_id, symbol, quantity, average_price)
                 values ($1, $2, $3, $4)",
            )
            .bind(account.id)
            .bind(position.symbol.as_str())
            .bind(position.quantity)
            .bind(position.average_price)
            .execute(&mut *tx)
            .await?;
        }

        tx.commit().await?;
        Ok(())
    }

    // ----- orders & fills -----

    pub async fn load_orders(&self) -> AppResult<Vec<Order>> {
        let rows = sqlx::query(
            "select id, account_id, symbol, side, order_type, price, quantity,
                    filled_quantity, status, created_at, updated_at
             from orders order by created_at",
        )
        .fetch_all(&self.pool)
        .await?;

        let mut orders = Vec::with_capacity(rows.len());
        for row in rows {
            let side: String = row.try_get("side")?;
            let order_type: String = row.try_get("order_type")?;
            let status: String = row.try_get("status")?;
            orders.push(Order {
                id: row.try_get("id")?,
                account_id: row.try_get("account_id")?,
                symbol: Symbol::new(row.try_get::<String, _>("symbol")?),
                side: parse_side(&side)?,
                order_type: parse_order_type(&order_type)?,
                price: row.try_get("price")?,
                quantity: row.try_get("quantity")?,
                filled_quantity: row.try_get("filled_quantity")?,
                status: parse_status(&status)?,
                created_at: row.try_get("created_at")?,
                updated_at: row.try_get("updated_at")?,
            });
        }
        Ok(orders)
    }

    pub async fn persist_order(&self, order: &Order) -> AppResult<()> {
        sqlx::query(
            "insert into orders
                (id, account_id, symbol, side, order_type, price, quantity,
                 filled_quantity, status, created_at, updated_at)
             values ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10, $11)
             on conflict (id) do update set
                price = excluded.price,
                filled_quantity = excluded.filled_quantity,
                status = excluded.status,
                updated_at = excluded.updated_at",
        )
        .bind(order.id)
        .bind(order.account_id)
        .bind(order.symbol.as_str())
        .bind(format!("{:?}", order.side))
        .bind(format!("{:?}", order.order_type))
        .bind(order.price)
        .bind(order.quantity)
        .bind(order.filled_quantity)
        .bind(format!("{:?}", order.status))
        .bind(order.created_at)
        .bind(order.updated_at)
        .execute(&self.pool)
        .await?;
        Ok(())
    }

    pub async fn load_trades(&self, limit: i64) -> AppResult<Vec<Trade>> {
        let rows = sqlx::query(
            "select id, order_id, symbol, side, price, quantity, executed_at
             from trades order by executed_at desc limit $1",
        )
        .bind(limit)
        .fetch_all(&self.pool)
        .await?;

        let mut trades = Vec::with_capacity(rows.len());
        for row in rows {
            let side: String = row.try_get("side")?;
            trades.push(Trade {
                id: row.try_get("id")?,
                order_id: row.try_get("order_id")?,
                symbol: Symbol::new(row.try_get::<String, _>("symbol")?),
                side: parse_side(&side)?,
                price: row.try_get("price")?,
                quantity: row.try_get("quantity")?,
                executed_at: row.try_get("executed_at")?,
            });
        }
        Ok(trades)
    }

    pub async fn insert_trade(&self, trade: &Trade, account_id: Uuid) -> AppResult<()> {
        sqlx::query(
            "insert into trades
                (id, order_id, account_id, symbol, side, price, quantity, executed_at)
             values ($1, $2, $3, $4, $5, $6, $7, $8)
             on conflict (id) do nothing",
        )
        .bind(trade.id)
        .bind(trade.order_id)
        .bind(account_id)
        .bind(trade.symbol.as_str())
        .bind(format!("{:?}", trade.side))
        .bind(trade.price)
        .bind(trade.quantity)
        .bind(trade.executed_at)
        .execute(&self.pool)
        .await?;
        Ok(())
    }

    // ----- cash movements -----

    pub async fn load_cash(&self, limit: i64) -> AppResult<Vec<CashTransaction>> {
        let rows = sqlx::query(
            "select id, account_id, kind, amount, created_at
             from cash_transactions order by created_at desc limit $1",
        )
        .bind(limit)
        .fetch_all(&self.pool)
        .await?;

        rows.into_iter()
            .map(|row| -> AppResult<CashTransaction> {
                Ok(CashTransaction {
                    id: row.try_get("id")?,
                    account_id: row.try_get("account_id")?,
                    kind: row.try_get("kind")?,
                    amount: row.try_get("amount")?,
                    created_at: row.try_get("created_at")?,
                })
            })
            .collect()
    }

    pub async fn insert_cash(&self, transaction: &CashTransaction) -> AppResult<()> {
        sqlx::query(
            "insert into cash_transactions (id, account_id, kind, amount, created_at)
             values ($1, $2, $3, $4, $5)",
        )
        .bind(transaction.id)
        .bind(transaction.account_id)
        .bind(&transaction.kind)
        .bind(transaction.amount)
        .bind(transaction.created_at)
        .execute(&self.pool)
        .await?;
        Ok(())
    }

    // ----- bot sleeves -----

    pub async fn load_bots(&self) -> AppResult<Vec<DbBot>> {
        let rows = sqlx::query(
            "select id, account_id, name, strategy, symbols, cadence_ms, risk,
                    status, cursor, trades, wins, closed, last_action, spark
             from bot_sleeves order by created_at",
        )
        .fetch_all(&self.pool)
        .await?;

        let mut bots = Vec::with_capacity(rows.len());
        for row in rows {
            bots.push(DbBot {
                id: row.try_get("id")?,
                account_id: row.try_get("account_id")?,
                name: row.try_get("name")?,
                strategy: row.try_get("strategy")?,
                symbols: row.try_get("symbols")?,
                cadence_ms: row.try_get("cadence_ms")?,
                risk: row.try_get("risk")?,
                status: row.try_get("status")?,
                cursor: row.try_get("cursor")?,
                trades: row.try_get("trades")?,
                wins: row.try_get("wins")?,
                closed: row.try_get("closed")?,
                last_action: row.try_get("last_action")?,
                spark: row.try_get("spark")?,
            });
        }
        Ok(bots)
    }

    /// Insert or update a bot sleeve's operator-visible state. The sleeve's
    /// cash and positions live in `trading_accounts` / `positions` and are
    /// written by `persist_account`.
    pub async fn persist_bot(&self, bot: &DbBot) -> AppResult<()> {
        sqlx::query(
            "insert into bot_sleeves
                (id, account_id, name, strategy, symbols, cadence_ms, risk,
                 status, cursor, trades, wins, closed, last_action, spark)
             values ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10, $11, $12, $13, $14)
             on conflict (id) do update set
                account_id = excluded.account_id,
                name = excluded.name,
                strategy = excluded.strategy,
                symbols = excluded.symbols,
                cadence_ms = excluded.cadence_ms,
                risk = excluded.risk,
                status = excluded.status,
                cursor = excluded.cursor,
                trades = excluded.trades,
                wins = excluded.wins,
                closed = excluded.closed,
                last_action = excluded.last_action,
                spark = excluded.spark",
        )
        .bind(bot.id)
        .bind(bot.account_id)
        .bind(&bot.name)
        .bind(&bot.strategy)
        .bind(&bot.symbols)
        .bind(bot.cadence_ms)
        .bind(bot.risk)
        .bind(&bot.status)
        .bind(bot.cursor)
        .bind(bot.trades)
        .bind(bot.wins)
        .bind(bot.closed)
        .bind(&bot.last_action)
        .bind(&bot.spark)
        .execute(&self.pool)
        .await?;
        Ok(())
    }

    // ----- demo bootstrap -----

    /// Seed one ready-to-use login on an empty database so the demo works
    /// without registering first.
    pub async fn seed_demo(&self, engine: &TradingEngine) -> AppResult<()> {
        if self.count_users().await? > 0 {
            return Ok(());
        }
        let password_hash = hash_password("meridian")?;
        let user = self
            .create_user("demo@meridian.local", "Demo Trader", &password_hash)
            .await?;
        let account_id = engine.create_owned_account(
            "Paper · Main".to_string(),
            Decimal::from(100_000),
            "Paper trading",
            Some(user.id),
        );
        let account = engine.get_account(account_id)?;
        self.persist_account(&account).await?;
        tracing::info!("seeded starter login demo@meridian.local / meridian");
        Ok(())
    }
}

fn parse_side(value: &str) -> AppResult<OrderSide> {
    match value {
        "Buy" => Ok(OrderSide::Buy),
        "Sell" => Ok(OrderSide::Sell),
        other => Err(AppError::Internal(format!("unknown order side {other}"))),
    }
}

fn parse_order_type(value: &str) -> AppResult<OrderType> {
    match value {
        "Market" => Ok(OrderType::Market),
        "Limit" => Ok(OrderType::Limit),
        "Stop" => Ok(OrderType::Stop),
        "StopLimit" => Ok(OrderType::StopLimit),
        other => Err(AppError::Internal(format!("unknown order type {other}"))),
    }
}

fn parse_status(value: &str) -> AppResult<OrderStatus> {
    match value {
        "Pending" => Ok(OrderStatus::Pending),
        "Open" => Ok(OrderStatus::Open),
        "PartiallyFilled" => Ok(OrderStatus::PartiallyFilled),
        "Filled" => Ok(OrderStatus::Filled),
        "Cancelled" => Ok(OrderStatus::Cancelled),
        "Rejected" => Ok(OrderStatus::Rejected),
        other => Err(AppError::Internal(format!("unknown order status {other}"))),
    }
}
