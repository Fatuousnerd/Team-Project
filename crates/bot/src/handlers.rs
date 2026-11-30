use axum::{
    extract::ws::{Message, WebSocketUpgrade},
    extract::{Path, Query, State},
    response::{Json, Response},
    routing::{get, post},
    Router,
};
use chrono::{DateTime, Utc};
use futures_util::{sink::SinkExt, stream::StreamExt};
use serde::{Deserialize, Serialize};
use std::collections::{HashMap, HashSet};
use std::sync::Arc;
use uuid::Uuid;

use crate::bots::{BotInfo, CreateBotRequest};
use crate::candles::{Candle, Interval};
use crate::error::AppResult;
use crate::state::AppState;
use crate::types::*;

pub fn router(state: Arc<AppState>) -> Router {
    Router::new()
        .route("/health", get(health))
        .route("/markets", get(list_markets))
        .route("/markets/:symbol", get(get_market))
        .route("/candles/:symbol", get(get_candles))
        .route("/orderbook/:symbol", get(get_orderbook))
        .route("/trades", get(list_trades))
        .route("/snapshot", get(get_snapshot))
        .route("/bots", get(list_bots).post(create_bot))
        .route("/bots/:id/toggle", post(toggle_bot))
        .route("/accounts", get(list_accounts))
        .route("/accounts/:id", get(get_account))
        .route("/accounts/:id/positions", get(get_positions))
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
        "markets": state.market.read().unwrap().list().len(),
        "bots": state.bots.read().unwrap().bots.len(),
    }))
}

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
    let data = market.get(&symbol).ok_or_else(|| {
        crate::error::AppError::NotFound(format!("Market {} not found", symbol.as_str()))
    })?;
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
    Query(query): Query<TradeQuery>,
    State(state): State<Arc<AppState>>,
) -> Json<Vec<TradeView>> {
    let limit = query.limit.unwrap_or(80).clamp(1, 500);
    let symbol = query.symbol.map(|value| value.to_uppercase());
    let mut trades = trade_views(&state, limit, symbol.as_deref());
    trades.truncate(limit);
    Json(trades)
}

async fn list_bots(State(state): State<Arc<AppState>>) -> Json<Vec<BotInfo>> {
    Json(state.bots.read().unwrap().list(&state.engine))
}

async fn get_snapshot(State(state): State<Arc<AppState>>) -> Json<serde_json::Value> {
    Json(snapshot(&state))
}

async fn create_bot(
    State(state): State<Arc<AppState>>,
    Json(request): Json<CreateBotRequest>,
) -> AppResult<Json<BotInfo>> {
    let id = state
        .bots
        .write()
        .unwrap()
        .create(request, &state.engine)
        .ok_or_else(|| crate::error::AppError::Internal("could not create bot".to_string()))?;
    let bots = state.bots.read().unwrap().list(&state.engine);
    let bot = bots
        .into_iter()
        .find(|bot| bot.id == id)
        .ok_or_else(|| crate::error::AppError::Internal("bot vanished".to_string()))?;
    Ok(Json(bot))
}

async fn toggle_bot(
    Path(id): Path<String>,
    State(state): State<Arc<AppState>>,
) -> AppResult<Json<BotInfo>> {
    let id = Uuid::parse_str(&id)
        .map_err(|_| crate::error::AppError::BadRequest(format!("Invalid bot id: {id}")))?;
    let found = state.bots.write().unwrap().toggle(id);
    if !found {
        return Err(crate::error::AppError::NotFound(format!(
            "Bot {id} not found"
        )));
    }
    let bots = state.bots.read().unwrap().list(&state.engine);
    let bot = bots
        .into_iter()
        .find(|bot| bot.id == id)
        .ok_or_else(|| crate::error::AppError::Internal("bot vanished".to_string()))?;
    Ok(Json(bot))
}

async fn list_accounts(State(state): State<Arc<AppState>>) -> Json<Vec<Account>> {
    Json(state.engine.list_accounts())
}

async fn get_account(
    Path(id): Path<String>,
    State(state): State<Arc<AppState>>,
) -> AppResult<Json<Account>> {
    let id = Uuid::parse_str(&id)
        .map_err(|_| crate::error::AppError::BadRequest(format!("Invalid account id: {id}")))?;
    let account = state.engine.get_account(id)?;
    Ok(Json(account))
}

async fn get_positions(
    Path(id): Path<String>,
    State(state): State<Arc<AppState>>,
) -> AppResult<Json<Vec<Position>>> {
    let id = Uuid::parse_str(&id)
        .map_err(|_| crate::error::AppError::BadRequest(format!("Invalid account id: {id}")))?;
    let account = state.engine.get_account(id)?;
    Ok(Json(account.positions))
}

#[derive(Deserialize)]
pub struct ListOrdersQuery {
    pub symbol: Option<String>,
}

async fn place_order(
    State(state): State<Arc<AppState>>,
    Json(req): Json<PlaceOrderRequest>,
) -> AppResult<Json<Order>> {
    let order = state.engine.place_order(req)?;
    Ok(Json(order))
}

async fn list_orders(
    Query(q): Query<ListOrdersQuery>,
    State(state): State<Arc<AppState>>,
) -> Json<Vec<Order>> {
    let bots = bot_account_ids(&state);
    let mut orders: Vec<Order> = state
        .engine
        .list_orders()
        .into_iter()
        .filter(|order| !bots.contains(&order.account_id))
        .collect();
    if let Some(s) = q.symbol {
        orders.retain(|o| o.symbol.as_str() == s);
    }
    orders.sort_by_key(|order| std::cmp::Reverse(order.created_at));
    Json(orders)
}

/// Accounts owned by automated bots. Their orders stay out of the terminal's
/// order book views (their fills still appear in `/trades` and `/snapshot`).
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

async fn get_order(
    Path(id): Path<String>,
    State(state): State<Arc<AppState>>,
) -> AppResult<Json<Order>> {
    let id = Uuid::parse_str(&id)
        .map_err(|_| crate::error::AppError::BadRequest(format!("Invalid order id: {id}")))?;
    let order = state.engine.get_order(&id)?;
    Ok(Json(order))
}

async fn cancel_order(
    Path(id): Path<String>,
    State(state): State<Arc<AppState>>,
) -> AppResult<Json<Order>> {
    let id = Uuid::parse_str(&id)
        .map_err(|_| crate::error::AppError::BadRequest(format!("Invalid order id: {id}")))?;
    let order = state.engine.cancel_order(&id)?;
    Ok(Json(order))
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

/// One message per second with everything the terminal needs to render.
async fn ws_stream(State(state): State<Arc<AppState>>, upgrade: WebSocketUpgrade) -> Response {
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
                    let payload = snapshot(&state);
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

fn snapshot(state: &AppState) -> serde_json::Value {
    let markets = state.market.read().unwrap().list();
    let accounts = state.engine.list_accounts();
    let bots = state.bots.read().unwrap().list(&state.engine);
    let bot_accounts = bot_account_ids(state);
    let orders: Vec<Order> = state
        .engine
        .list_orders()
        .into_iter()
        .filter(|order| !bot_accounts.contains(&order.account_id))
        .collect();
    let trades = trade_views(state, 80, None);

    serde_json::json!({
        "type": "snapshot",
        "markets": markets,
        "accounts": accounts,
        "orders": orders,
        "trades": trades,
        "bots": bots,
        "ts": Utc::now(),
    })
}

fn trade_views(state: &AppState, limit: usize, symbol: Option<&str>) -> Vec<TradeView> {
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
    rows.shrink_to_fit();
    rows
}
