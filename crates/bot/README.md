# trading-bot-logic

The engine behind Meridian. It simulates a market, matches orders, keeps the
books, aggregates candles, runs a set of paper-trading bots, and persists user
accounts in the local Supabase Postgres database. The desktop terminal (and any
other client) talks to it over authenticated REST and WebSocket APIs.

## Run

Start the database first:

```sh
docker compose -f supabase/docker-compose.yml up -d
```

Then the engine:

```sh
cargo run -p bot
# REST + WebSocket on http://0.0.0.0:3001
```

The default database URL is:

```text
postgres://postgres:postgres@127.0.0.1:54322/postgres
```

Override it with `DATABASE_URL`. On startup the engine applies
[`supabase/migrations/0001_init.sql`](../../supabase/migrations/0001_init.sql),
restores accounts / positions / order history / fills / cash movements, and
seeds `demo@meridian.local / meridian` when the database has no users.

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
clusters (quiet stretches followed by bursts), regimes switch between quiet,
trending, and volatile, and occasional gaps keep the tape from looking too
smooth. A weak mean-reverting pull keeps very long demo sessions near each
instrument's base price. Stock volume follows a crude U-shaped intraday
profile; crypto and FX trade around the clock. Each instrument carries a name,
market class, decimal precision, previous close, session high/low, volume, and
a short sparkline.

`candles.rs` folds every tick into `1m`, `5m`, `15m`, `1h`, and `1d` buckets.
Each interval is seeded with a mean-reverting, volatility-scaled history at
startup, so charts are populated before the first tick arrives. Tests assert
that one-minute moves stay in a believable range for each asset class.

## Liquidity and matching

`TradingEngine` owns a `BTreeMap` order book per symbol. A synthetic market
maker posts eight levels per side around the current mid and refreshes them on
every tick. Market orders walk the book; any unfilled remainder is cancelled.
Limit orders can fill immediately against resting liquidity; any unfilled
remainder on a user limit order is cancelled (immediate-or-cancel). Bot quoters
keep their own two-sided limit orders in the book. Stop and stop-limit orders
are rejected until a trigger scheduler exists.

Accounts track balance, equity, buying power, realized P&L, and signed
positions (longs and shorts). Equity is marked to the latest mid after every
tick. On restart, previously working limit orders are marked cancelled because
the matching book is rebuilt from scratch.

## Authentication and persistence

- `auth.rs` hashes passwords with Argon2 and issues 30-day session tokens. Only
  a SHA-256 hash of each token is stored in Postgres.
- `db.rs` mirrors users, sessions, accounts, positions, orders, fills, cash
  movements, and bot-sleeve state to the local Supabase database. Sleeves are
  checkpointed every five seconds and after an operator action; their resting
  quotes are not persisted because the book is rebuilt from live prices.
- Every protected request uses `Authorization: Bearer <token>`. The WebSocket
  stream takes the token as `?token=...`.
- User snapshots are scoped: `/snapshot`, `/accounts`, `/orders`, and `/trades`
  only expose the signed-in user's accounts (plus public bot activity on the
  tape).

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

Protected routes require a bearer token.

### Auth

| Method | Path | Description |
| --- | --- | --- |
| POST | `/auth/register` | Create a user and session |
| POST | `/auth/login` | Sign in and return a token |
| POST | `/auth/logout` | Delete the current session |
| GET | `/auth/me` | Current user and accounts |

### Read

| Method | Path | Description |
| --- | --- | --- |
| GET | `/health` | Service, database, market, and bot status |
| GET | `/markets` | Full market snapshot |
| GET | `/markets/:symbol` | One instrument |
| GET | `/candles/:symbol?interval=1m&limit=200` | OHLC history |
| GET | `/orderbook/:symbol` | Aggregated bid/ask depth |
| GET | `/snapshot` | User accounts, orders, trades, bots, cash |
| GET | `/trades?limit=80&symbol=...` | Recent fills with account/bot labels |
| GET | `/accounts` | Signed-in user's accounts |
| GET | `/accounts/:id` | Single account |
| GET | `/accounts/:id/positions` | Positions for an account |
| GET | `/accounts/:id/cash` | Deposit/withdrawal history |
| GET | `/orders?symbol=...` | Order history |
| GET | `/orders/:id` | Single order |
| GET | `/bots` | Bot cards with P&L, win rate, drawdown, sparkline |

### Write

| Method | Path | Description |
| --- | --- | --- |
| POST | `/accounts` | Open a paper account |
| POST | `/accounts/:id/deposit` | Add paper cash |
| POST | `/accounts/:id/withdraw` | Remove settled paper cash |
| POST | `/orders` | Place a paper order |
| DELETE | `/orders/:id` | Cancel a working order |
| POST | `/bots` | Create a paused bot |
| POST | `/bots/:id/toggle` | Start or pause a bot |

### Streams

| Path | Description |
| --- | --- |
| `/ws/stream?token=...` | One user-scoped `snapshot` frame per second |
| `/ws/prices` | One public price-only frame per second |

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

### Deposit body

```json
{ "amount": 2500 }
```

Deposits and withdrawals shift the account's P&L baseline as well as its cash,
so trading performance is measured independently of cash movements.

## Layout

```text
src/
├─ auth.rs      # passwords, sessions, bearer extractor
├─ db.rs        # Supabase Postgres persistence
├─ market.rs    # instruments, regimes, price ticks, sparklines
├─ candles.rs   # tick -> OHLC aggregation and seeded history
├─ model.rs     # order books, matching, accounts, equity, cash
├─ bots.rs      # bot policies, accounts, runner
├─ state.rs     # shared AppState and hydration
├─ handlers.rs  # Axum routes and WebSocket feeds
├─ server.rs    # router + CORS
├─ types.rs     # shared domain/API types
└─ main.rs      # database boot, tick loop, startup
```

## Not implemented

- Real market data or broker connectivity.
- Stop / stop-limit triggers.
- Multiple engine instances against the same database (single-writer demo).
- Password reset / email verification.
