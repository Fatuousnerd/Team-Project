use crate::error::{AppError, AppResult};
use crate::market::{round, MockMarket};
use crate::types::*;
use chrono::Utc;
use rand::{rngs::StdRng, Rng, SeedableRng};
use rust_decimal::Decimal;
use std::collections::{BTreeMap, HashMap};
use std::sync::{Arc, Mutex, RwLock};
use uuid::Uuid;

/// Number of synthetic levels posted on each side of every book.
const DEPTH_LEVELS: usize = 8;

/// A single-symbol order book with FIFO price-level matching.
///
/// Supports Market and Limit orders. Stop/StopLimit are intentionally rejected
/// until a trigger scheduler is added later.
///
/// Matching avoids holding simultaneous mutable borrows of `self` by taking an
/// order out of a level, mutating it locally, then putting it back (or
/// discarding it) before touching `self` again.
pub struct OrderBook {
    pub symbol: Symbol,
    /// BTreeMap is ascending by price. Bids are read from the back (highest).
    pub bids: BTreeMap<Price, Vec<Order>>,
    pub asks: BTreeMap<Price, Vec<Order>>,
    /// Source of truth for order lifecycle (resting and executed).
    pub orders: HashMap<Uuid, Order>,
}

impl OrderBook {
    pub fn new(symbol: Symbol) -> Self {
        Self {
            symbol,
            bids: BTreeMap::new(),
            asks: BTreeMap::new(),
            orders: HashMap::new(),
        }
    }

    pub fn best_bid(&self) -> Option<Price> {
        self.bids.keys().next_back().copied()
    }

    pub fn best_ask(&self) -> Option<Price> {
        self.asks.keys().next().copied()
    }

    pub fn mid_price(&self) -> Option<Price> {
        match (self.best_bid(), self.best_ask()) {
            (Some(b), Some(a)) => Some((b + a) / Decimal::from(2)),
            _ => None,
        }
    }

    /// Remove the first order at the best price level.
    /// `top = true` → highest price (best bid); `top = false` → lowest price (best ask).
    fn pop_best(levels: &mut BTreeMap<Price, Vec<Order>>, top: bool) -> Option<(Price, Order)> {
        let key = if top {
            levels.keys().next_back().copied()?
        } else {
            levels.keys().next().copied()?
        };
        let order = levels.get_mut(&key).unwrap().remove(0);
        if levels.get(&key).is_some_and(|l| l.is_empty()) {
            levels.remove(&key);
        }
        Some((key, order))
    }

    /// Match an incoming order against the book, resting any remainder (limit
    /// orders) back into the book. Returns the trades produced.
    pub fn place_order(&mut self, mut order: Order) -> AppResult<Vec<Trade>> {
        let mut trades = Vec::new();
        let mut remaining = order.quantity - order.filled_quantity;
        if remaining <= Decimal::ZERO {
            return Ok(trades);
        }

        match order.order_type {
            OrderType::Market => match order.side {
                OrderSide::Buy => {
                    while remaining > Decimal::ZERO {
                        let Some((ask_price, mut book_order)) =
                            Self::pop_best(&mut self.asks, false)
                        else {
                            break;
                        };
                        let available = book_order.quantity - book_order.filled_quantity;
                        if available <= Decimal::ZERO {
                            continue;
                        }
                        let trade_qty = remaining.min(available);
                        let trade = Trade {
                            id: Uuid::new_v4(),
                            order_id: order.id,
                            symbol: self.symbol.clone(),
                            side: order.side,
                            price: ask_price,
                            quantity: trade_qty,
                            executed_at: Utc::now(),
                        };
                        trades.push(trade.clone());
                        book_order.filled_quantity += trade_qty;
                        remaining -= trade_qty;
                        order.filled_quantity += trade_qty;
                        book_order.status = if book_order.filled_quantity >= book_order.quantity {
                            OrderStatus::Filled
                        } else {
                            OrderStatus::PartiallyFilled
                        };
                        book_order.updated_at = Utc::now();
                        if book_order.filled_quantity < book_order.quantity {
                            self.asks
                                .entry(ask_price)
                                .or_default()
                                .insert(0, book_order.clone());
                        }
                        if let Some(o) = self.orders.get_mut(&book_order.id) {
                            *o = book_order.clone();
                        }
                    }
                }
                OrderSide::Sell => {
                    while remaining > Decimal::ZERO {
                        let Some((bid_price, mut book_order)) =
                            Self::pop_best(&mut self.bids, true)
                        else {
                            break;
                        };
                        let available = book_order.quantity - book_order.filled_quantity;
                        if available <= Decimal::ZERO {
                            continue;
                        }
                        let trade_qty = remaining.min(available);
                        let trade = Trade {
                            id: Uuid::new_v4(),
                            order_id: order.id,
                            symbol: self.symbol.clone(),
                            side: order.side,
                            price: bid_price,
                            quantity: trade_qty,
                            executed_at: Utc::now(),
                        };
                        trades.push(trade.clone());
                        book_order.filled_quantity += trade_qty;
                        remaining -= trade_qty;
                        order.filled_quantity += trade_qty;
                        book_order.status = if book_order.filled_quantity >= book_order.quantity {
                            OrderStatus::Filled
                        } else {
                            OrderStatus::PartiallyFilled
                        };
                        book_order.updated_at = Utc::now();
                        if book_order.filled_quantity < book_order.quantity {
                            self.bids
                                .entry(bid_price)
                                .or_default()
                                .insert(0, book_order.clone());
                        }
                        if let Some(o) = self.orders.get_mut(&book_order.id) {
                            *o = book_order.clone();
                        }
                    }
                }
            },
            OrderType::Limit => {
                let limit_price = order.price.ok_or_else(|| {
                    crate::error::AppError::BadRequest("Limit order requires a price".to_string())
                })?;
                match order.side {
                    OrderSide::Buy => {
                        while remaining > Decimal::ZERO {
                            let Some(&ask) = self.asks.keys().next() else {
                                break;
                            };
                            if ask > limit_price {
                                break;
                            }
                            let Some((ask_price, mut book_order)) =
                                Self::pop_best(&mut self.asks, false)
                            else {
                                break;
                            };
                            let available = book_order.quantity - book_order.filled_quantity;
                            if available <= Decimal::ZERO {
                                continue;
                            }
                            let trade_qty = remaining.min(available);
                            let trade = Trade {
                                id: Uuid::new_v4(),
                                order_id: order.id,
                                symbol: self.symbol.clone(),
                                side: order.side,
                                price: ask_price,
                                quantity: trade_qty,
                                executed_at: Utc::now(),
                            };
                            trades.push(trade.clone());
                            book_order.filled_quantity += trade_qty;
                            remaining -= trade_qty;
                            order.filled_quantity += trade_qty;
                            book_order.status = if book_order.filled_quantity >= book_order.quantity
                            {
                                OrderStatus::Filled
                            } else {
                                OrderStatus::PartiallyFilled
                            };
                            book_order.updated_at = Utc::now();
                            if book_order.filled_quantity < book_order.quantity {
                                self.asks
                                    .entry(ask_price)
                                    .or_default()
                                    .insert(0, book_order.clone());
                            }
                            if let Some(o) = self.orders.get_mut(&book_order.id) {
                                *o = book_order.clone();
                            }
                        }
                        if remaining > Decimal::ZERO {
                            order.filled_quantity = order.quantity - remaining;
                            self.bids
                                .entry(limit_price)
                                .or_default()
                                .push(order.clone());
                        }
                    }
                    OrderSide::Sell => {
                        while remaining > Decimal::ZERO {
                            let Some(&bid) = self.bids.keys().next_back() else {
                                break;
                            };
                            if bid < limit_price {
                                break;
                            }
                            let Some((bid_price, mut book_order)) =
                                Self::pop_best(&mut self.bids, true)
                            else {
                                break;
                            };
                            let available = book_order.quantity - book_order.filled_quantity;
                            if available <= Decimal::ZERO {
                                continue;
                            }
                            let trade_qty = remaining.min(available);
                            let trade = Trade {
                                id: Uuid::new_v4(),
                                order_id: order.id,
                                symbol: self.symbol.clone(),
                                side: order.side,
                                price: bid_price,
                                quantity: trade_qty,
                                executed_at: Utc::now(),
                            };
                            trades.push(trade.clone());
                            book_order.filled_quantity += trade_qty;
                            remaining -= trade_qty;
                            order.filled_quantity += trade_qty;
                            book_order.status = if book_order.filled_quantity >= book_order.quantity
                            {
                                OrderStatus::Filled
                            } else {
                                OrderStatus::PartiallyFilled
                            };
                            book_order.updated_at = Utc::now();
                            if book_order.filled_quantity < book_order.quantity {
                                self.bids
                                    .entry(bid_price)
                                    .or_default()
                                    .insert(0, book_order.clone());
                            }
                            if let Some(o) = self.orders.get_mut(&book_order.id) {
                                *o = book_order.clone();
                            }
                        }
                        if remaining > Decimal::ZERO {
                            order.filled_quantity = order.quantity - remaining;
                            self.asks
                                .entry(limit_price)
                                .or_default()
                                .push(order.clone());
                        }
                    }
                }
            }
            OrderType::Stop | OrderType::StopLimit => {
                return Err(crate::error::AppError::BadRequest(
                    "Stop orders are not implemented yet".to_string(),
                ));
            }
        }

        order.status = if order.filled_quantity >= order.quantity {
            OrderStatus::Filled
        } else if order.order_type == OrderType::Market {
            // Market orders never rest; an unfilled remainder is cancelled.
            OrderStatus::Cancelled
        } else if order.filled_quantity > Decimal::ZERO {
            OrderStatus::PartiallyFilled
        } else {
            OrderStatus::Open
        };
        order.updated_at = Utc::now();
        self.orders.insert(order.id, order.clone());

        Ok(trades)
    }

    /// Remove every order owned by `account_id` from the book and its history.
    pub fn clear_account(&mut self, account_id: Uuid) {
        clear_levels(&mut self.bids, account_id);
        clear_levels(&mut self.asks, account_id);
        self.orders
            .retain(|_, order| order.account_id != account_id);
    }

    /// Cancel working orders for an account, keeping the history.
    pub fn clear_open_orders_for_account(&mut self, account_id: Uuid) {
        let working: Vec<Uuid> = self
            .orders
            .values()
            .filter(|order| {
                order.account_id == account_id
                    && matches!(
                        order.status,
                        OrderStatus::Open | OrderStatus::PartiallyFilled | OrderStatus::Pending
                    )
            })
            .map(|order| order.id)
            .collect();
        for id in working {
            let _ = self.cancel_order(&id);
        }
    }

    /// Aggregate resting quantity by price, best price first.
    pub fn depth(&self, side: OrderSide, limit: usize) -> Vec<DepthLevel> {
        let mut levels: Vec<DepthLevel> = match side {
            OrderSide::Buy => self
                .bids
                .iter()
                .rev()
                .map(|(price, orders)| DepthLevel {
                    price: *price,
                    quantity: orders
                        .iter()
                        .map(|order| order.quantity - order.filled_quantity)
                        .sum(),
                })
                .collect(),
            OrderSide::Sell => self
                .asks
                .iter()
                .map(|(price, orders)| DepthLevel {
                    price: *price,
                    quantity: orders
                        .iter()
                        .map(|order| order.quantity - order.filled_quantity)
                        .sum(),
                })
                .collect(),
        };
        levels.retain(|level| level.quantity > Decimal::ZERO);
        levels.truncate(limit);
        levels
    }

    pub fn cancel_order(&mut self, id: &Uuid) -> AppResult<()> {
        let order = self
            .orders
            .get(id)
            .cloned()
            .ok_or_else(|| crate::error::AppError::NotFound(format!("Order {id} not found")))?;
        if matches!(order.status, OrderStatus::Filled | OrderStatus::Cancelled) {
            return Err(crate::error::AppError::BadRequest(
                "Cannot cancel filled or cancelled order".to_string(),
            ));
        }
        if let Some(price) = order.price {
            match order.side {
                OrderSide::Buy => {
                    if let Some(level) = self.bids.get_mut(&price) {
                        level.retain(|o| o.id != *id);
                        if level.is_empty() {
                            self.bids.remove(&price);
                        }
                    }
                }
                OrderSide::Sell => {
                    if let Some(level) = self.asks.get_mut(&price) {
                        level.retain(|o| o.id != *id);
                        if level.is_empty() {
                            self.asks.remove(&price);
                        }
                    }
                }
            }
        }
        let mut order = order;
        order.status = OrderStatus::Cancelled;
        order.updated_at = Utc::now();
        self.orders.insert(*id, order);
        Ok(())
    }

    pub fn get_order(&self, id: &Uuid) -> Option<&Order> {
        self.orders.get(id)
    }

    pub fn list_orders(&self) -> Vec<&Order> {
        self.orders.values().collect()
    }
}

fn clear_levels(levels: &mut BTreeMap<Price, Vec<Order>>, account_id: Uuid) {
    levels.retain(|_, orders| {
        orders.retain(|order| order.account_id != account_id);
        !orders.is_empty()
    });
}

fn insert_liquidity(
    book: &mut OrderBook,
    account_id: Uuid,
    side: OrderSide,
    price: Price,
    quantity: Quantity,
) {
    let now = Utc::now();
    let order = Order {
        id: Uuid::new_v4(),
        account_id,
        symbol: book.symbol.clone(),
        side,
        order_type: OrderType::Limit,
        price: Some(price),
        quantity,
        filled_quantity: Decimal::ZERO,
        status: OrderStatus::Open,
        created_at: now,
        updated_at: now,
    };
    match side {
        OrderSide::Buy => book.bids.entry(price).or_default().push(order.clone()),
        OrderSide::Sell => book.asks.entry(price).or_default().push(order.clone()),
    }
    book.orders.insert(order.id, order);
}

/// Top-level trading engine: market data, order books, accounts, and trade log.
pub struct TradingEngine {
    pub market: Arc<RwLock<MockMarket>>,
    pub order_books: Arc<RwLock<HashMap<Symbol, OrderBook>>>,
    pub accounts: Arc<RwLock<HashMap<Uuid, Account>>>,
    pub trades: Arc<Mutex<Vec<Trade>>>,
    /// Account that owns the synthetic liquidity in every book.
    pub market_maker_id: Uuid,
    rng: Mutex<StdRng>,
}

impl TradingEngine {
    pub fn new() -> Self {
        Self {
            market: Arc::new(RwLock::new(MockMarket::new())),
            order_books: Arc::new(RwLock::new(HashMap::new())),
            accounts: Arc::new(RwLock::new(HashMap::new())),
            trades: Arc::new(Mutex::new(Vec::new())),
            market_maker_id: Uuid::new_v4(),
            rng: Mutex::new(StdRng::seed_from_u64(7)),
        }
    }

    pub fn seed_accounts(&self) {
        let mut accounts = self.accounts.write().unwrap();
        if !accounts.is_empty() {
            return;
        }
        let seeds = [
            ("Paper · Main", 118_450_i64, "Paper trading"),
            ("Paper · Momentum", 38_210, "Strategy sleeve"),
            ("Margin · Pro", 212_680, "Margin account"),
        ];
        for (name, balance, kind) in seeds {
            let balance = Decimal::from(balance);
            let id = Uuid::new_v4();
            accounts.insert(
                id,
                Account {
                    id,
                    owner_id: None,
                    name: name.to_string(),
                    kind: kind.to_string(),
                    balance,
                    equity: balance,
                    margin_used: Decimal::ZERO,
                    buying_power: balance * Decimal::from(2),
                    day_pnl: Decimal::ZERO,
                    realized_pnl: Decimal::ZERO,
                    initial_balance: balance,
                    positions: Vec::new(),
                },
            );
        }
    }

    /// Create a funded account. Used for bot sleeves.
    pub fn create_account(&self, name: String, balance: Decimal, kind: &str) -> Uuid {
        self.create_owned_account(name, balance, kind, None)
    }

    /// Create a funded account owned by a user, or a bot sleeve when `owner_id`
    /// is `None`.
    pub fn create_owned_account(
        &self,
        name: String,
        balance: Decimal,
        kind: &str,
        owner_id: Option<Uuid>,
    ) -> Uuid {
        let id = Uuid::new_v4();
        self.accounts.write().unwrap().insert(
            id,
            Account {
                id,
                owner_id,
                name,
                kind: kind.to_string(),
                balance,
                equity: balance,
                margin_used: Decimal::ZERO,
                buying_power: balance * Decimal::from(2),
                day_pnl: Decimal::ZERO,
                realized_pnl: Decimal::ZERO,
                initial_balance: balance,
                positions: Vec::new(),
            },
        );
        id
    }

    /// Insert an account loaded from the database without resetting its state.
    pub fn upsert_account(&self, account: Account) {
        self.accounts.write().unwrap().insert(account.id, account);
    }

    /// Re-attach a persisted order to its book so order history survives a
    /// restart. Working orders are cancelled during hydration instead of being
    /// left in the book.
    pub fn restore_order(&self, order: Order) {
        let mut books = self.order_books.write().unwrap();
        let book = books
            .entry(order.symbol.clone())
            .or_insert_with(|| OrderBook::new(order.symbol.clone()));
        book.orders.insert(order.id, order);
    }

    pub fn restore_trades(&self, trades: Vec<Trade>) {
        let mut log = self.trades.lock().unwrap();
        log.extend(trades);
        const MAX_TRADES: usize = 5_000;
        if log.len() > MAX_TRADES {
            let excess = log.len() - MAX_TRADES;
            log.drain(0..excess);
        }
    }

    /// Apply a deposit (`deposit = true`) or withdrawal to an account's cash.
    /// Deposits and withdrawals shift the P&L baseline so trading performance
    /// is measured independently of cash movements.
    pub fn adjust_cash(
        &self,
        account_id: Uuid,
        amount: Decimal,
        deposit: bool,
    ) -> AppResult<Account> {
        if amount <= Decimal::ZERO {
            return Err(AppError::BadRequest(
                "Amount must be greater than zero.".to_string(),
            ));
        }
        let mut accounts = self.accounts.write().unwrap();
        let account = accounts
            .get_mut(&account_id)
            .ok_or_else(|| AppError::NotFound(format!("Account {account_id} not found")))?;
        if !deposit && amount > account.balance {
            return Err(AppError::BadRequest(
                "Withdrawal exceeds available cash.".to_string(),
            ));
        }
        if deposit {
            account.balance += amount;
            account.equity += amount;
            account.initial_balance += amount;
        } else {
            account.balance -= amount;
            account.equity -= amount;
            account.initial_balance -= amount;
        }
        account.day_pnl = account.equity - account.initial_balance;
        account.buying_power =
            (account.equity * Decimal::from(2) - account.margin_used).max(Decimal::ZERO);
        Ok(account.clone())
    }

    pub fn place_order(&self, req: PlaceOrderRequest) -> AppResult<Order> {
        self.place_order_detailed(req).map(|(order, _)| order)
    }

    /// Place an order and also return the fills it produced, so the HTTP layer
    /// can persist them.
    pub fn place_order_detailed(&self, req: PlaceOrderRequest) -> AppResult<(Order, Vec<Trade>)> {
        let account_id = req.account_id;
        let symbol = Symbol::new(req.symbol);

        let is_user = {
            let accounts = self.accounts.read().unwrap();
            let account = accounts.get(&account_id).ok_or_else(|| {
                crate::error::AppError::NotFound(format!("Account {account_id} not found"))
            })?;
            account.owner_id.is_some()
        };

        let order = Order {
            id: Uuid::new_v4(),
            account_id,
            symbol: symbol.clone(),
            side: req.side,
            order_type: req.r#type,
            price: req.price,
            quantity: req.quantity,
            filled_quantity: rust_decimal::Decimal::ZERO,
            status: OrderStatus::Pending,
            created_at: Utc::now(),
            updated_at: Utc::now(),
        };

        let trades = {
            let mut books = self.order_books.write().unwrap();
            let book = books
                .entry(symbol.clone())
                .or_insert_with(|| OrderBook::new(symbol.clone()));
            book.place_order(order.clone())?
        };

        // User limit orders are immediate-or-cancel. Letting them rest would
        // allow bot flow to fill them passively outside an authenticated
        // request, which would make the persisted balance and the in-memory
        // book disagree. Bot quoters still rest their own limit orders.
        if is_user && order.order_type == OrderType::Limit {
            let mut books = self.order_books.write().unwrap();
            if let Some(book) = books.get_mut(&symbol) {
                if let Some(current) = book.get_order(&order.id) {
                    if current.filled_quantity < current.quantity {
                        book.cancel_order(&order.id)?;
                    }
                }
            }
        }

        {
            let mut trades_log = self.trades.lock().unwrap();
            trades_log.extend(trades.clone());
            // Keep the tape bounded for long-running demos.
            const MAX_TRADES: usize = 5_000;
            if trades_log.len() > MAX_TRADES {
                let excess = trades_log.len() - MAX_TRADES;
                trades_log.drain(0..excess);
            }
        }

        self.update_account_after_fill(account_id, &symbol, &trades)?;

        let final_order = {
            let books = self.order_books.read().unwrap();
            let book = books.get(&symbol).ok_or_else(|| {
                crate::error::AppError::Internal("order book missing".to_string())
            })?;
            book.get_order(&order.id).cloned().ok_or_else(|| {
                crate::error::AppError::Internal("order missing after match".to_string())
            })?
        };

        Ok((final_order, trades))
    }

    pub fn cancel_order(&self, id: &Uuid) -> AppResult<Order> {
        let symbol = {
            let books = self.order_books.read().unwrap();
            books
                .iter()
                .find_map(|(sym, book)| book.get_order(id).map(|_| sym.clone()))
                .ok_or_else(|| crate::error::AppError::NotFound(format!("Order {id} not found")))?
        };

        let mut books = self.order_books.write().unwrap();
        let book = books
            .get_mut(&symbol)
            .ok_or_else(|| crate::error::AppError::Internal("order book missing".to_string()))?;
        book.cancel_order(id)?;
        let cancelled = book
            .get_order(id)
            .cloned()
            .ok_or_else(|| crate::error::AppError::Internal("order vanished".to_string()))?;
        Ok(cancelled)
    }

    pub fn get_order(&self, id: &Uuid) -> AppResult<Order> {
        let books = self.order_books.read().unwrap();
        for book in books.values() {
            if let Some(order) = book.get_order(id) {
                if order.account_id == self.market_maker_id {
                    break;
                }
                return Ok(order.clone());
            }
        }
        Err(crate::error::AppError::NotFound(format!(
            "Order {id} not found"
        )))
    }

    pub fn list_orders(&self) -> Vec<Order> {
        let books = self.order_books.read().unwrap();
        books
            .values()
            .flat_map(|b| b.list_orders())
            .filter(|order| order.account_id != self.market_maker_id)
            .cloned()
            .collect()
    }

    pub fn cancel_open_orders_for_account(&self, account_id: Uuid) {
        let mut books = self.order_books.write().unwrap();
        for book in books.values_mut() {
            book.clear_open_orders_for_account(account_id);
        }
    }

    /// Aggregate the visible book for one symbol.
    pub fn depth_snapshot(&self, symbol: &Symbol, levels: usize) -> OrderBookSnapshot {
        let books = self.order_books.read().unwrap();
        let (bids, asks) = books
            .get(symbol)
            .map(|book| {
                (
                    book.depth(OrderSide::Buy, levels),
                    book.depth(OrderSide::Sell, levels),
                )
            })
            .unwrap_or_default();
        OrderBookSnapshot {
            symbol: symbol.clone(),
            bids,
            asks,
        }
    }

    pub fn account(&self, id: Uuid) -> Option<Account> {
        self.accounts.read().unwrap().get(&id).cloned()
    }

    pub fn position(&self, account_id: Uuid, symbol: &Symbol) -> Option<Position> {
        self.accounts
            .read()
            .unwrap()
            .get(&account_id)
            .and_then(|account| {
                account
                    .positions
                    .iter()
                    .find(|position| position.symbol == *symbol)
                    .cloned()
            })
    }

    pub fn account_equity(&self, account_id: Uuid) -> Decimal {
        self.accounts
            .read()
            .unwrap()
            .get(&account_id)
            .map(|account| account.equity)
            .unwrap_or_default()
    }

    /// Replace the synthetic liquidity in every book with fresh two-sided
    /// quotes around the current mid. Called on every market tick.
    pub fn refresh_liquidity(&self, market: &MockMarket) {
        let mut books = self.order_books.write().unwrap();
        let mut rng = self.rng.lock().unwrap();

        for instrument in market.instruments() {
            let Some(mid) = market.mid(&instrument.symbol) else {
                continue;
            };
            let book = books
                .entry(instrument.symbol.clone())
                .or_insert_with(|| OrderBook::new(instrument.symbol.clone()));
            book.clear_account(self.market_maker_id);

            let tick = instrument.tick_size.max(mid * 0.00001);
            let half = (tick * 0.5).max(mid * 0.00002);
            let base_size = match instrument.market {
                MarketType::Stocks => 90.0,
                MarketType::Forex => 60_000.0,
                MarketType::Crypto => {
                    if mid > 1_000.0 {
                        0.6
                    } else {
                        40.0
                    }
                }
            };

            for level in 0..DEPTH_LEVELS {
                let bid_price = round(mid - half - tick * level as f64, instrument.decimals);
                let ask_price = round(mid + half + tick * level as f64, instrument.decimals);
                let size = base_size * (0.4 + rng.gen::<f64>() * 1.8) * (1.0 - level as f64 * 0.07);
                let quantity = round(
                    size,
                    if instrument.market == MarketType::Crypto {
                        4
                    } else {
                        2
                    },
                )
                .max(Decimal::ONE / Decimal::from(10_000));
                insert_liquidity(
                    book,
                    self.market_maker_id,
                    OrderSide::Buy,
                    bid_price,
                    quantity,
                );
                insert_liquidity(
                    book,
                    self.market_maker_id,
                    OrderSide::Sell,
                    ask_price,
                    quantity,
                );
            }
        }
    }

    /// Recompute equity and unrealized P&L from the latest mids.
    pub fn mark_to_market(&self, market: &MockMarket) {
        let mids: HashMap<Symbol, Decimal> = market
            .list()
            .into_iter()
            .map(|quote| (quote.symbol, quote.last_price))
            .collect();

        let mut accounts = self.accounts.write().unwrap();
        for account in accounts.values_mut() {
            let mut position_value = Decimal::ZERO;
            for position in &mut account.positions {
                if let Some(mid) = mids.get(&position.symbol) {
                    position.unrealized_pnl = (*mid - position.average_price) * position.quantity;
                    position_value += *mid * position.quantity;
                }
            }
            account
                .positions
                .retain(|position| position.quantity != Decimal::ZERO);
            account.equity = account.balance + position_value;
            account.day_pnl = account.equity - account.initial_balance;
            account.buying_power =
                (account.equity * Decimal::from(2) - account.margin_used).max(Decimal::ZERO);
        }
    }

    pub fn get_account(&self, id: Uuid) -> AppResult<Account> {
        let accounts = self.accounts.read().unwrap();
        accounts
            .get(&id)
            .cloned()
            .ok_or_else(|| crate::error::AppError::NotFound(format!("Account {id} not found")))
    }

    pub fn list_accounts(&self) -> Vec<Account> {
        let accounts = self.accounts.read().unwrap();
        accounts.values().cloned().collect()
    }

    fn update_account_after_fill(
        &self,
        account_id: Uuid,
        symbol: &Symbol,
        trades: &[Trade],
    ) -> AppResult<()> {
        if trades.is_empty() {
            return Ok(());
        }

        let mut accounts = self.accounts.write().unwrap();
        let account = accounts.get_mut(&account_id).ok_or_else(|| {
            crate::error::AppError::NotFound(format!("Account {account_id} not found"))
        })?;

        for trade in trades {
            let notional = trade.price * trade.quantity;
            match trade.side {
                OrderSide::Buy => {
                    account.balance -= notional;
                    if let Some(pos) = account.positions.iter_mut().find(|p| p.symbol == *symbol) {
                        if pos.quantity >= Decimal::ZERO {
                            let total_qty = pos.quantity + trade.quantity;
                            pos.average_price =
                                ((pos.average_price * pos.quantity) + notional) / total_qty;
                            pos.quantity = total_qty;
                        } else {
                            // Covering a short: realize the closed portion.
                            let covered = trade.quantity.min(-pos.quantity);
                            account.realized_pnl += (pos.average_price - trade.price) * covered;
                            let total_qty = pos.quantity + trade.quantity;
                            if total_qty > Decimal::ZERO {
                                pos.average_price = trade.price;
                            } else if total_qty == Decimal::ZERO {
                                pos.average_price = Decimal::ZERO;
                            }
                            pos.quantity = total_qty;
                        }
                    } else {
                        account.positions.push(Position {
                            symbol: symbol.clone(),
                            quantity: trade.quantity,
                            average_price: trade.price,
                            unrealized_pnl: Decimal::ZERO,
                        });
                    }
                }
                OrderSide::Sell => {
                    account.balance += notional;
                    if let Some(pos) = account.positions.iter_mut().find(|p| p.symbol == *symbol) {
                        if pos.quantity > Decimal::ZERO {
                            // Closing (or flipping) a long: realize the closed part.
                            let closed = trade.quantity.min(pos.quantity);
                            account.realized_pnl += (trade.price - pos.average_price) * closed;
                            let total_qty = pos.quantity - trade.quantity;
                            if total_qty < Decimal::ZERO {
                                pos.average_price = trade.price;
                            } else if total_qty == Decimal::ZERO {
                                pos.average_price = Decimal::ZERO;
                            }
                            pos.quantity = total_qty;
                        } else {
                            // Adding to a short: blend the entry price.
                            let total_qty = pos.quantity - trade.quantity;
                            pos.average_price =
                                ((pos.average_price * -pos.quantity) + notional) / -total_qty;
                            pos.quantity = total_qty;
                        }
                    } else {
                        account.positions.push(Position {
                            symbol: symbol.clone(),
                            quantity: -trade.quantity,
                            average_price: trade.price,
                            unrealized_pnl: Decimal::ZERO,
                        });
                    }
                }
            }
        }

        account
            .positions
            .retain(|pos| pos.quantity != Decimal::ZERO);
        let position_value: Decimal = account
            .positions
            .iter()
            .map(|pos| pos.average_price * pos.quantity)
            .sum();
        account.equity = account.balance + position_value;
        account.day_pnl = account.equity - account.initial_balance;
        account.buying_power =
            (account.equity * Decimal::from(2) - account.margin_used).max(Decimal::ZERO);

        Ok(())
    }
}

impl Default for TradingEngine {
    fn default() -> Self {
        Self::new()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn user_limit_orders_are_immediate_or_cancel() {
        let engine = TradingEngine::new();
        let account = engine.create_owned_account(
            "Test".to_string(),
            Decimal::from(100_000),
            "Paper trading",
            Some(Uuid::new_v4()),
        );
        let (order, trades) = engine
            .place_order_detailed(PlaceOrderRequest {
                account_id: account,
                symbol: "AAPL".to_string(),
                side: OrderSide::Buy,
                r#type: OrderType::Limit,
                price: Some(Decimal::from(1)),
                quantity: Decimal::from(2),
            })
            .unwrap();
        assert!(trades.is_empty());
        assert_eq!(order.status, OrderStatus::Cancelled);
        assert_eq!(order.filled_quantity, Decimal::ZERO);
    }

    #[test]
    fn cash_movements_shift_the_pnl_baseline() {
        let engine = TradingEngine::new();
        let account = engine.create_owned_account(
            "Test".to_string(),
            Decimal::from(100_000),
            "Paper trading",
            Some(Uuid::new_v4()),
        );

        let after_deposit = engine
            .adjust_cash(account, Decimal::from(5_000), true)
            .unwrap();
        assert_eq!(after_deposit.balance, Decimal::from(105_000));
        assert_eq!(after_deposit.initial_balance, Decimal::from(105_000));
        assert_eq!(after_deposit.day_pnl, Decimal::ZERO);

        let after_withdrawal = engine
            .adjust_cash(account, Decimal::from(2_000), false)
            .unwrap();
        assert_eq!(after_withdrawal.balance, Decimal::from(103_000));
        assert_eq!(after_withdrawal.initial_balance, Decimal::from(103_000));

        assert!(engine
            .adjust_cash(account, Decimal::from(200_000), false)
            .is_err());
    }
}
