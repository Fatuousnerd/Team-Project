# trading-bot-logic

The engine behind Meridian. It simulates a market, matches orders, keeps the
books, aggregates candles, and runs a set of paper-trading bots. The desktop
terminal (and any other client) talks to it over REST and WebSocket.

## Run

```sh
cargo run -p bot
# REST + WebSocket on http://0.0.0.0:3001
```

Useful development checks:

```sh
cargo test -p bot
cargo clippy -p bot --all-targets -- -D warnings
```

`MOCK_SEED` selects the deterministic market seed (default `42`). The same seed
produces the same starting market and candle history.

## Market simulation

`market.rs` keeps 44 instruments:

- 20 stocks (AAPL, MSFT, NVDA, TSLA, AMZN, GOOGL, META, AMD, NFLX, JPM, V, MA,
  DIS, BA, KO, PEP, XOM, CVX, WMT, COST)
- 12 FX pairs (EURUSD, GBPUSD, USDJPY, AUDUSD, USDCAD, USDCHF, NZDUSD, EURGBP,
  EURJPY, GBPJPY, AUDJPY, USDMXN)
- 12 crypto pairs (BTCUSDT, ETHUSDT, SOLUSDT, ADAUSDT, DOGEUSDT, XRPUSDT,
  BNBUSDT, AVAXUSDT, DOTUSDT, LINKUSDT, LTCUSDT, MATICUSDT)

Prices move on a shared market factor plus per-instrument noise. Volatility
switches between quiet, trending, and volatile regimes, and occasional gaps
keep the tape from looking too smooth. Each instrument carries a name, market
class, decimal precision, previous close, session high/low, volume, and a
short sparkline.

`candles.rs` folds every tick into `1m`, `5m`, `15m`, `1h`, and `1d` buckets.
Each interval is seeded with a plausible history at startup, so charts are
populated before the first tick arrives.

## Liquidity and matching

`TradingEngine` owns a `BTreeMap` order book per symbol. A synthetic market
maker posts eight levels per side around the current mid and refreshes them on
every tick. Market orders walk the book; any unfilled remainder is cancelled.
Limit orders that do not cross rest in the book. Stop and stop-limit orders are
rejected until a trigger scheduler exists.

Accounts track balance, equity, buying power, realized P&L, and signed
positions (longs and shorts). Equity is marked to the latest mid after every
tick.

## Bots

`bots.rs` creates one funded account per bot and runs a simple policy on a
cadence:

| Bot | Style |
| --- | --- |
| Momentum Rider | 9/21 EMA crossover on one-minute closes |
| Mean Reversion | Buys stretched pullbacks, trims extended rallies |
| Breakout Hunter | Enters when price clears the recent range (starts paused) |
| Crypto Scalper | Random small trades that keep the tape busy |
| FX Carry | Momentum across major FX pairs |
| Book Quoter | Posts and refreshes two-sided limit quotes |

Bots are intentionally simple and are not meant to be profitable. They exist
so the terminal has live activity to show. `POST /bots` creates a paused bot;
`POST /bots/:id/toggle` starts or pauses it.

## API

### Read

| Method | Path | Description |
| --- | --- | --- |
| GET | `/health` | Service status, market and bot counts |
| GET | `/snapshot` | Markets, accounts, orders, trades, bots in one payload |
| GET | `/markets` | Full market snapshot |
| GET | `/markets/:symbol` | One instrument |
| GET | `/candles/:symbol?interval=1m&limit=200` | OHLC history |
| GET | `/orderbook/:symbol` | Aggregated bid/ask depth |
| GET | `/trades?limit=80&symbol=...` | Recent fills with account/bot labels |
| GET | `/accounts` | All accounts (manual + bot sleeves) |
| GET | `/accounts/:id` | Single account |
| GET | `/accounts/:id/positions` | Positions for an account |
| GET | `/orders?symbol=...` | Order history |
| GET | `/orders/:id` | Single order |
| GET | `/bots` | Bot cards with P&L, win rate, drawdown, sparkline |

### Write

| Method | Path | Description |
| --- | --- | --- |
| POST | `/orders` | Place a paper order |
| DELETE | `/orders/:id` | Cancel a working order |
| POST | `/bots` | Create a paused bot |
| POST | `/bots/:id/toggle` | Start or pause a bot |

### Streams

| Path | Description |
| --- | --- |
| `/ws/stream` | One `snapshot` frame per second (markets, accounts, orders, trades, bots) |
| `/ws/prices` | One price-only frame per second |

### Place order body

```json
{
  "account_id": "<uuid>",
  "symbol": "BTCUSDT",
  "side": "Buy",
  "type": "Limit",
  "price": 96540.2,
  "quantity": 0.1
}
```

`type` is `Market` or `Limit`. `price` is required for `Limit`. Omitting it for
`Market` is normal — the order fills against resting depth.

## Layout

```text
src/
├─ market.rs    # instruments, regimes, price ticks, sparklines
├─ candles.rs   # tick -> OHLC aggregation and seeded history
├─ model.rs     # order books, matching, accounts, equity
├─ bots.rs      # bot policies, accounts, runner
├─ state.rs     # shared AppState
├─ handlers.rs  # Axum routes and WebSocket feeds
├─ server.rs    # router + CORS
├─ types.rs     # shared domain/API types
└─ main.rs      # tick loop and startup
```

## Not implemented

- Real market data or broker connectivity.
- Stop / stop-limit triggers.
- Persistence: state lives in memory and resets when the process restarts.
- Auth: the API is open on localhost for the demo.
