# Meridian — Team-Project

> Presenting this? Read [REPORT.md](REPORT.md) first — it is the long-form
> walkthrough of the flow, the code, and the design decisions.

A paper-trading terminal for a school demo. A Rust engine simulates a live
market and runs a handful of automated strategies; a Tauri + React desktop app
streams that engine, signs users in, and keeps their paper accounts in a local
Supabase database. No real money, no broker, no cloud services.

## What runs

- `crates/bot` — the trading engine and HTTP/WebSocket API. Owns the market
  simulation, order books, accounts, candles, bot runner, authentication, and
  persistence.
- `desktop` — the Tauri v2 desktop terminal. A pure client of `crates/bot`.
- `supabase` — Docker Compose service and schema for the local Supabase
  Postgres database.
- `crates/system1` — an optional local Ollama decision layer, not part of the
  live tick loop yet. See [crates/system1/README.md](crates/system1/README.md).
- `mobile` — mobile client workspace (placeholder).

## Quick start

1. Start the local database (Docker must be running):

```sh
docker compose -f supabase/docker-compose.yml up -d
```

2. Run the engine:

```sh
cargo run -p bot
# REST + WebSocket on http://localhost:3001
```

3. Run the terminal:

```sh
cd desktop
bun install
bun dev      # browser preview at http://localhost:1420
bun start    # Tauri window
```

The engine applies the schema on startup, seeds a demo login, and restores any
existing accounts. The terminal defaults to `http://localhost:3001`; override
with `VITE_API_URL` and `DATABASE_URL` when needed.

## Signing in

On an empty database the engine creates one demo account:

```text
demo@meridian.local / meridian
```

You can also create a new account from the login screen. New users choose a
paper or margin account and a starting cash balance. The session token is stored
locally and stays valid across restarts.

## What the demo shows

- 44 instruments across stocks, forex, and crypto, with correlated moves,
  volatility clustering, changing volatility regimes, live OHLC candles, and a
  two-sided order book.
- Per-user paper accounts with cash deposits and withdrawals that persist in
  Postgres.
- Six bot sleeves with different styles: momentum, mean reversion, breakout,
  noise/scalping, FX carry, and a two-sided market maker. Their cash, positions,
  status, and counters are checkpointed to Postgres and survive restarts.
- Live fills, positions, P&L, equity, order history, and an activity feed.

Everything is simulated and stored on this machine. Prices are not investment
data.
