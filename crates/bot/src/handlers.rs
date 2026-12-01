use axum::{
    extract::ws::{Message, WebSocketUpgrade},
    extract::{Path, Query, State},
    http::StatusCode,
    response::{IntoResponse, Json, Response},
    routing::{get, post},
    Router,
};
use chrono::{DateTime, Utc};
use futures_util::{sink::SinkExt, stream::StreamExt};
use serde::{Deserialize, Serialize};
use std::collections::{HashMap, HashSet};
use std::sync::Arc;
use uuid::Uuid;

use crate::auth::{
    hash_password, new_session_token, user_from_token, verify_password, AuthUser, SessionUser,
};
use crate::bots::{BotInfo, CreateBotRequest};
use crate::candles::{Candle, Interval};
use crate::error::{AppError, AppResult};
use crate::state::AppState;
use crate::types::*;

pub fn router(state: Arc<AppState>) -> Router {
    Router::new()
        .route("/health", get(health))
        .route("/auth/register", post(register))
        .route("/auth/login", post(login))
        .route("/auth/logout", post(logout))
        .route("/auth/me", get(me))
        .route("/markets", get(list_markets))
        .route("/markets/:symbol", get(get_market))
        .route("/candles/:symbol", get(get_candles))
        .route("/orderbook/:symbol", get(get_orderbook))
        .route("/trades", get(list_trades))
        .route("/snapshot", get(get_snapshot))
        .route("/bots", get(list_bots).post(create_bot))
        .route("/bots/:id/toggle", post(toggle_bot))
        .route("/accounts", get(list_accounts).post(create_account))
        .route("/accounts/:id", get(get_account))
        .route("/accounts/:id/positions", get(get_positions))
        .route("/accounts/:id/deposit", post(deposit))
        .route("/accounts/:id/withdraw", post(withdraw))
        .route("/accounts/:id/cash", get(list_cash))
        .route("/orders", post(place_order).get(list_orders))
        .route("/orders/:id", get(get_order).delete(cancel_order))
        .route("/ws/prices", get(ws_prices))
        .route("/ws/stream", get(ws_stream))
        .with_state(state)
}

async fn health(State(state): State<Arc<AppState>>) -> Json<serde_json::Value> {
    Json(serde_json::json!({
        "status": "ok",
        "service": "meridian-engine",
        "database": if state.db.ping().await { "ok" } else { "unavailable" },
        "markets": state.market.read().unwrap().list().len(),
        "bots": state.bots.read().unwrap().bots.len(),
    }))
}

// ----- authentication -----

#[derive(Debug, Deserialize)]
pub struct RegisterRequest {
    pub email: String,
    pub password: String,
    pub display_name: String,
}

#[derive(Debug, Deserialize)]
pub struct LoginRequest {
    pub email: String,
    pub password: String,
}

#[derive(Debug, Serialize)]
pub struct AuthResponse {
    pub token: String,
    pub user: SessionUser,
    pub accounts: Vec<Account>,
}

#[derive(Debug, Serialize)]
pub struct MeResponse {
    pub user: SessionUser,
    pub accounts: Vec<Account>,
}

async fn register(
    State(state): State<Arc<AppState>>,
    Json(request): Json<RegisterRequest>,
) -> AppResult<Json<AuthResponse>> {
    let email = normalize_email(&request.email)?;
    let display_name = request.display_name.trim().to_string();
    if display_name.is_empty() || display_name.len() > 40 {
        return Err(AppError::BadRequest(
            "Display name must be between 1 and 40 characters.".to_string(),
        ));
    }
    if request.password.len() < 8 || request.password.len() > 128 {
        return Err(AppError::BadRequest(
            "Password must be at least 8 characters.".to_string(),
        ));
    }

    let password_hash = hash_password(&request.password)?;
    let user = state
        .db
        .create_user(&email, &display_name, &password_hash)
        .await?;
    let token = issue_session(&state, user.id).await?;
    Ok(Json(AuthResponse {
        token,
        user: user.into(),
        accounts: Vec::new(),
    }))
}

async fn login(
    State(state): State<Arc<AppState>>,
    Json(request): Json<LoginRequest>,
) -> AppResult<Json<AuthResponse>> {
    let email = normalize_email(&request.email)?;
    let user = state
        .db
        .find_user_by_email(&email)
        .await?
        .filter(|user| verify_password(&user.password_hash, &request.password))
        .ok_or_else(|| AppError::Unauthorized("Invalid email or password.".to_string()))?;

    let token = issue_session(&state, user.id).await?;
    let accounts = accounts_for(&state, user.id);
    Ok(Json(AuthResponse {
        token,
        user: user.into(),
        accounts,
    }))
}

async fn logout(
    auth: AuthUser,
    State(state): State<Arc<AppState>>,
) -> AppResult<Json<serde_json::Value>> {
    state.db.delete_session(&auth.token_hash).await?;
    Ok(Json(serde_json::json!({ "ok": true })))
}

async fn me(auth: AuthUser, State(state): State<Arc<AppState>>) -> Json<MeResponse> {
    Json(MeResponse {
        user: auth.user.clone(),
        accounts: accounts_for(&state, auth.user.id),
    })
}

async fn issue_session(state: &AppState, user_id: Uuid) -> AppResult<String> {
    let (token, token_hash) = new_session_token();
    let expires_at = Utc::now() + chrono::Duration::days(30);
    state
        .db
        .create_session(user_id, &token_hash, expires_at)
        .await?;
    Ok(token)
}

fn normalize_email(raw: &str) -> AppResult<String> {
    let email = raw.trim().to_lowercase();
    if email.len() < 5
        || email.len() > 160
        || !email.contains('@')
        || !email
            .split('@')
            .next_back()
            .is_some_and(|part| part.contains('.'))
    {
        return Err(AppError::BadRequest(
            "Enter a valid email address.".to_string(),
        ));
    }
    Ok(email)
}

// ----- markets -----

async fn list_markets(State(state): State<Arc<AppState>>) -> AppResult<Json<Vec<MarketData>>> {
    let market = state.market.read().unwrap();
    Ok(Json(market.list()))
}

async fn get_market(
    Path(symbol): Path<String>,
    State(state): State<Arc<AppState>>,
) -> AppResult<Json<MarketData>> {
    let market = state.market.read().unwrap();
    let symbol = Symbol::new(symbol.to_uppercase());
    let data = market
        .get(&symbol)
        .ok_or_else(|| AppError::NotFound(format!("Market {} not found", symbol.as_str())))?;
    Ok(Json(data))
}

#[derive(Debug, Deserialize)]
pub struct CandleQuery {
    pub interval: Option<String>,
    pub limit: Option<usize>,
}

async fn get_candles(
    Path(symbol): Path<String>,
    Query(query): Query<CandleQuery>,
    State(state): State<Arc<AppState>>,
) -> AppResult<Json<Vec<Candle>>> {
    let symbol = Symbol::new(symbol.to_uppercase());
    let interval = query
        .interval
        .as_deref()
        .and_then(Interval::parse)
        .unwrap_or(Interval::M1);
    let limit = query.limit.unwrap_or(200).clamp(10, 600);
    let candles = state.candles.read().unwrap().get(&symbol, interval, limit);
    Ok(Json(candles))
}

async fn get_orderbook(
    Path(symbol): Path<String>,
    State(state): State<Arc<AppState>>,
) -> Json<OrderBookSnapshot> {
    let symbol = Symbol::new(symbol.to_uppercase());
    Json(state.engine.depth_snapshot(&symbol, 12))
}

// ----- trades & snapshot -----

#[derive(Debug, Deserialize)]
pub struct TradeQuery {
    pub limit: Option<usize>,
    pub symbol: Option<String>,
}

#[derive(Debug, Serialize)]
pub struct TradeView {
    pub id: Uuid,
    pub order_id: Uuid,
    pub symbol: String,
    pub market: String,
    pub side: String,
    pub price: rust_decimal::Decimal,
    pub quantity: rust_decimal::Decimal,
    pub decimals: u32,
    pub executed_at: DateTime<Utc>,
    pub account_id: Option<Uuid>,
    pub account: Option<String>,
    pub bot: Option<String>,
}

async fn list_trades(
    auth: AuthUser,
    Query(query): Query<TradeQuery>,
    State(state): State<Arc<AppState>>,
) -> Json<Vec<TradeView>> {
    let limit = query.limit.unwrap_or(80).clamp(1, 500);
    let symbol = query.symbol.map(|value| value.to_uppercase());
    let allowed = allowed_trade_accounts(&state, auth.user.id);
    let mut trades = trade_views(&state, limit, symbol.as_deref(), &allowed);
    trades.truncate(limit);
    Json(trades)
}

async fn get_snapshot(
    auth: AuthUser,
    State(state): State<Arc<AppState>>,
) -> Json<serde_json::Value> {
    Json(snapshot(&state, auth.user.id))
}

async fn list_bots(_auth: AuthUser, State(state): State<Arc<AppState>>) -> Json<Vec<BotInfo>> {
    Json(state.bots.read().unwrap().list(&state.engine))
}

async fn create_bot(
    _auth: AuthUser,
    State(state): State<Arc<AppState>>,
    Json(request): Json<CreateBotRequest>,
) -> AppResult<Json<BotInfo>> {
    let id = state
        .bots
        .write()
        .unwrap()
        .create(request, &state.engine)
        .ok_or_else(|| AppError::Internal("could not create bot".to_string()))?;
    state.persist_bot(id).await?;
    let bots = state.bots.read().unwrap().list(&state.engine);
    let bot = bots
        .into_iter()
        .find(|bot| bot.id == id)
        .ok_or_else(|| AppError::Internal("bot vanished".to_string()))?;
    Ok(Json(bot))
}

async fn toggle_bot(
    Path(id): Path<String>,
    _auth: AuthUser,
    State(state): State<Arc<AppState>>,
) -> AppResult<Json<BotInfo>> {
    let id =
        Uuid::parse_str(&id).map_err(|_| AppError::BadRequest(format!("Invalid bot id: {id}")))?;
    let found = state.bots.write().unwrap().toggle(id);
    if !found {
        return Err(AppError::NotFound(format!("Bot {id} not found")));
    }
    state.persist_bot(id).await?;
    let bots = state.bots.read().unwrap().list(&state.engine);
    let bot = bots
        .into_iter()
        .find(|bot| bot.id == id)
        .ok_or_else(|| AppError::Internal("bot vanished".to_string()))?;
    Ok(Json(bot))
}

// ----- accounts -----

#[derive(Debug, Deserialize)]
pub struct CreateAccountRequest {
    pub name: String,
    pub starting_balance: rust_decimal::Decimal,
    pub kind: Option<String>,
}

#[derive(Debug, Deserialize)]
pub struct CashRequest {
    pub amount: rust_decimal::Decimal,
}

#[derive(Debug, Serialize)]
pub struct CashResponse {
    pub account: Account,
    pub transaction: CashTransaction,
}

async fn list_accounts(auth: AuthUser, State(state): State<Arc<AppState>>) -> Json<Vec<Account>> {
    Json(accounts_for(&state, auth.user.id))
}

async fn create_account(
    auth: AuthUser,
    State(state): State<Arc<AppState>>,
    Json(request): Json<CreateAccountRequest>,
) -> AppResult<Json<Account>> {
    let name = request.name.trim().to_string();
    if name.len() < 2 || name.len() > 40 {
        return Err(AppError::BadRequest(
            "Account name must be between 2 and 40 characters.".to_string(),
        ));
    }
    let starting_balance = request.starting_balance.round_dp(2);
    if starting_balance < rust_decimal::Decimal::from(1_000)
        || starting_balance > rust_decimal::Decimal::from(1_000_000)
    {
        return Err(AppError::BadRequest(
            "Starting balance must be between 1,000 and 1,000,000.".to_string(),
        ));
    }
    let kind = match request.kind.as_deref() {
        Some("Margin account") => "Margin account",
        _ => "Paper trading",
    };

    let id = state
        .engine
        .create_owned_account(name, starting_balance, kind, Some(auth.user.id));
    let account = state.engine.get_account(id)?;
    state.db.persist_account(&account).await?;
    Ok(Json(account))
}

async fn get_account(
    auth: AuthUser,
    Path(id): Path<String>,
    State(state): State<Arc<AppState>>,
) -> AppResult<Json<Account>> {
    let id = parse_account_id(&id)?;
    let account = owned_account(&state, auth.user.id, id)?;
    Ok(Json(account))
}

async fn get_positions(
    auth: AuthUser,
    Path(id): Path<String>,
    State(state): State<Arc<AppState>>,
) -> AppResult<Json<Vec<Position>>> {
    let id = parse_account_id(&id)?;
    let account = owned_account(&state, auth.user.id, id)?;
    Ok(Json(account.positions))
}

async fn deposit(
    auth: AuthUser,
    Path(id): Path<String>,
    State(state): State<Arc<AppState>>,
    Json(request): Json<CashRequest>,
) -> AppResult<Json<CashResponse>> {
    cash_move(auth, &state, &id, request.amount, true).await
}

async fn withdraw(
    auth: AuthUser,
    Path(id): Path<String>,
    State(state): State<Arc<AppState>>,
    Json(request): Json<CashRequest>,
) -> AppResult<Json<CashResponse>> {
    cash_move(auth, &state, &id, request.amount, false).await
}

async fn cash_move(
    auth: AuthUser,
    state: &AppState,
    raw_id: &str,
    amount: rust_decimal::Decimal,
    deposit: bool,
) -> AppResult<Json<CashResponse>> {
    let id = parse_account_id(raw_id)?;
    owned_account(state, auth.user.id, id)?;
    let amount = amount.round_dp(2);
    if amount > rust_decimal::Decimal::from(1_000_000) {
        return Err(AppError::BadRequest(
            "Cash movements are limited to 1,000,000 at a time.".to_string(),
        ));
    }
    let account = state.engine.adjust_cash(id, amount, deposit)?;
    state.db.persist_account(&account).await?;

    let transaction = CashTransaction {
        id: Uuid::new_v4(),
        account_id: id,
        kind: if deposit { "deposit" } else { "withdrawal" }.to_string(),
        amount,
        created_at: Utc::now(),
    };
    state.db.insert_cash(&transaction).await?;
    state.cash.write().unwrap().insert(0, transaction.clone());

    Ok(Json(CashResponse {
        account,
        transaction,
    }))
}

async fn list_cash(
    auth: AuthUser,
    Path(id): Path<String>,
    State(state): State<Arc<AppState>>,
) -> AppResult<Json<Vec<CashTransaction>>> {
    let id = parse_account_id(&id)?;
    owned_account(&state, auth.user.id, id)?;
    let rows = state
        .cash
        .read()
        .unwrap()
        .iter()
        .filter(|entry| entry.account_id == id)
        .cloned()
        .collect();
    Ok(Json(rows))
}

fn accounts_for(state: &AppState, user_id: Uuid) -> Vec<Account> {
    let mut accounts: Vec<Account> = state
        .engine
        .list_accounts()
        .into_iter()
        .filter(|account| account.owner_id == Some(user_id))
        .collect();
    accounts.sort_by(|a, b| a.name.cmp(&b.name));
    accounts
}

fn account_ids_for(state: &AppState, user_id: Uuid) -> HashSet<Uuid> {
    accounts_for(state, user_id)
        .into_iter()
        .map(|account| account.id)
        .collect()
}

fn owned_account(state: &AppState, user_id: Uuid, account_id: Uuid) -> AppResult<Account> {
    let account = state.engine.get_account(account_id)?;
    if account.owner_id != Some(user_id) {
        return Err(AppError::NotFound(format!(
            "Account {account_id} not found"
        )));
    }
    Ok(account)
}

fn parse_account_id(raw: &str) -> AppResult<Uuid> {
    Uuid::parse_str(raw).map_err(|_| AppError::BadRequest(format!("Invalid account id: {raw}")))
}

// ----- orders -----

async fn place_order(
    auth: AuthUser,
    State(state): State<Arc<AppState>>,
    Json(req): Json<PlaceOrderRequest>,
) -> AppResult<Json<Order>> {
    owned_account(&state, auth.user.id, req.account_id)?;
    let (order, trades) = state.engine.place_order_detailed(req)?;
    state.db.persist_order(&order).await?;
    if let Ok(account) = state.engine.get_account(order.account_id) {
        state.db.persist_account(&account).await?;
    }
    for trade in &trades {
        state.db.insert_trade(trade, order.account_id).await?;
    }
    Ok(Json(order))
}

#[derive(Deserialize)]
pub struct ListOrdersQuery {
    pub symbol: Option<String>,
}

async fn list_orders(
    auth: AuthUser,
    Query(q): Query<ListOrdersQuery>,
    State(state): State<Arc<AppState>>,
) -> Json<Vec<Order>> {
    let owned = account_ids_for(&state, auth.user.id);
    let mut orders: Vec<Order> = state
        .engine
        .list_orders()
        .into_iter()
        .filter(|order| owned.contains(&order.account_id))
        .collect();
    if let Some(symbol) = q.symbol {
        orders.retain(|order| order.symbol.as_str() == symbol);
    }
    orders.sort_by_key(|order| std::cmp::Reverse(order.created_at));
    Json(orders)
}

async fn get_order(
    auth: AuthUser,
    Path(id): Path<String>,
    State(state): State<Arc<AppState>>,
) -> AppResult<Json<Order>> {
    let id = Uuid::parse_str(&id)
        .map_err(|_| AppError::BadRequest(format!("Invalid order id: {id}")))?;
    let order = state.engine.get_order(&id)?;
    let owned = account_ids_for(&state, auth.user.id);
    if !owned.contains(&order.account_id) {
        return Err(AppError::NotFound(format!("Order {id} not found")));
    }
    Ok(Json(order))
}

async fn cancel_order(
    auth: AuthUser,
    Path(id): Path<String>,
    State(state): State<Arc<AppState>>,
) -> AppResult<Json<Order>> {
    let id = Uuid::parse_str(&id)
        .map_err(|_| AppError::BadRequest(format!("Invalid order id: {id}")))?;
    let existing = state.engine.get_order(&id)?;
    let owned = account_ids_for(&state, auth.user.id);
    if !owned.contains(&existing.account_id) {
        return Err(AppError::NotFound(format!("Order {id} not found")));
    }
    let order = state.engine.cancel_order(&id)?;
    state.db.persist_order(&order).await?;
    Ok(Json(order))
}

// ----- websockets -----

#[derive(Debug, Deserialize)]
struct StreamQuery {
    token: Option<String>,
}

/// WebSocket price feed. Broadcasts the full market snapshot once per second
/// until the socket closes.
async fn ws_prices(State(state): State<Arc<AppState>>, upgrade: WebSocketUpgrade) -> Response {
    upgrade.on_upgrade(move |socket| async move {
        let (mut sender, _receiver) = socket.split();
        let mut interval = tokio::time::interval(tokio::time::Duration::from_secs(1));
        loop {
            interval.tick().await;
            let payload = serde_json::json!({
                "type": "prices",
                "data": state.market.read().unwrap().list(),
                "ts": Utc::now()
            });
            match serde_json::to_string(&payload) {
                Ok(text) => {
                    if sender.send(Message::Text(text)).await.is_err() {
                        break;
                    }
                }
                Err(_) => break,
            }
        }
    })
}

/// One authenticated snapshot per second with everything the terminal needs to
/// render for the signed-in user.
async fn ws_stream(
    Query(query): Query<StreamQuery>,
    State(state): State<Arc<AppState>>,
    upgrade: WebSocketUpgrade,
) -> Response {
    let Some(token) = query.token else {
        return unauthorized("Missing stream token.");
    };
    let user = match user_from_token(&state, &token).await {
        Ok(user) => user,
        Err(_) => return unauthorized("Stream session expired."),
    };

    upgrade.on_upgrade(move |socket| async move {
        let (mut sender, mut receiver) = socket.split();
        let hello = serde_json::json!({ "type": "hello", "service": "meridian-engine" });
        if sender.send(Message::Text(hello.to_string())).await.is_err() {
            return;
        }

        let mut interval = tokio::time::interval(tokio::time::Duration::from_secs(1));
        loop {
            tokio::select! {
                _ = interval.tick() => {
                    let payload = snapshot(&state, user.id);
                    match serde_json::to_string(&payload) {
                        Ok(text) => {
                            if sender.send(Message::Text(text)).await.is_err() {
                                break;
                            }
                        }
                        Err(_) => break,
                    }
                }
                message = receiver.next() => {
                    match message {
                        Some(Ok(Message::Close(_))) | None => break,
                        Some(Err(_)) => break,
                        _ => {}
                    }
                }
            }
        }
    })
}

fn unauthorized(message: &str) -> Response {
    (
        StatusCode::UNAUTHORIZED,
        Json(serde_json::json!({ "error": message })),
    )
        .into_response()
}

// ----- shared views -----

fn snapshot(state: &AppState, user_id: Uuid) -> serde_json::Value {
    let markets = state.market.read().unwrap().list();
    let accounts = accounts_for(state, user_id);
    let owned: HashSet<Uuid> = accounts.iter().map(|account| account.id).collect();
    let bots = state.bots.read().unwrap().list(&state.engine);
    let orders: Vec<Order> = state
        .engine
        .list_orders()
        .into_iter()
        .filter(|order| owned.contains(&order.account_id))
        .collect();
    let allowed = allowed_trade_accounts(state, user_id);
    let trades = trade_views(state, 80, None, &allowed);
    let cash: Vec<CashTransaction> = state
        .cash
        .read()
        .unwrap()
        .iter()
        .filter(|entry| owned.contains(&entry.account_id))
        .cloned()
        .collect();

    serde_json::json!({
        "type": "snapshot",
        "markets": markets,
        "accounts": accounts,
        "orders": orders,
        "trades": trades,
        "bots": bots,
        "cash": cash,
        "ts": Utc::now(),
    })
}

fn allowed_trade_accounts(state: &AppState, user_id: Uuid) -> HashSet<Uuid> {
    let mut allowed = account_ids_for(state, user_id);
    allowed.extend(bot_account_ids(state));
    allowed
}

/// Accounts owned by automated bots.
fn bot_account_ids(state: &AppState) -> HashSet<Uuid> {
    state
        .bots
        .read()
        .unwrap()
        .bots
        .iter()
        .map(|bot| bot.account_id)
        .collect()
}

fn trade_views(
    state: &AppState,
    limit: usize,
    symbol: Option<&str>,
    allowed: &HashSet<Uuid>,
) -> Vec<TradeView> {
    let quotes: HashMap<String, MarketData> = state
        .market
        .read()
        .unwrap()
        .list()
        .into_iter()
        .map(|quote| (quote.symbol.0.clone(), quote))
        .collect();
    let accounts: HashMap<Uuid, String> = state
        .engine
        .list_accounts()
        .into_iter()
        .map(|account| (account.id, account.name))
        .collect();
    let orders: HashMap<Uuid, Uuid> = state
        .engine
        .list_orders()
        .into_iter()
        .map(|order| (order.id, order.account_id))
        .collect();
    let bots: HashMap<Uuid, String> = state
        .bots
        .read()
        .unwrap()
        .bots
        .iter()
        .map(|bot| (bot.account_id, bot.name.clone()))
        .collect();

    let trades = state.engine.trades.lock().unwrap();
    let mut rows: Vec<TradeView> = trades
        .iter()
        .rev()
        .filter(|trade| {
            symbol
                .map(|wanted| trade.symbol.0 == wanted)
                .unwrap_or(true)
        })
        .take(limit)
        .map(|trade| {
            let quote = quotes.get(&trade.symbol.0);
            let account_id = orders.get(&trade.order_id).copied();
            TradeView {
                id: trade.id,
                order_id: trade.order_id,
                symbol: trade.symbol.0.clone(),
                market: quote
                    .map(|quote| format!("{:?}", quote.market))
                    .unwrap_or_else(|| "Stocks".to_string()),
                side: format!("{:?}", trade.side),
                price: trade.price,
                quantity: trade.quantity,
                decimals: quote.map(|quote| quote.decimals).unwrap_or(2),
                executed_at: trade.executed_at,
                account_id,
                account: account_id.and_then(|id| accounts.get(&id).cloned()),
                bot: account_id.and_then(|id| bots.get(&id).cloned()),
            }
        })
        .collect();
    rows.retain(|row| {
        row.account_id
            .map(|account_id| allowed.contains(&account_id))
            .unwrap_or(true)
    });
    rows.shrink_to_fit();
    rows
}
