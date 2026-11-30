# Meridian — Team-Project

A paper-trading terminal for a school demo. A Rust engine simulates a live
market and runs a handful of automated strategies; a Tauri + React desktop app
streams that engine and lets you trade against it. No real money, no broker,
no API keys.

## What runs

- `crates/bot` — the trading engine and HTTP/WebSocket API. Owns the market
  simulation, order books, accounts, candles, and bot runner.
- `desktop` — the Tauri v2 desktop terminal. A pure client of `crates/bot`.
- `crates/system1` — an optional local Ollama decision layer, not part of the
  live tick loop yet. See [crates/system1/README.md](crates/system1/README.md).
- `mobile` — mobile client workspace (placeholder).

## Quick start

Run the engine first:

```sh
cargo run -p bot
# REST + WebSocket on http://localhost:3001
```

Then the terminal:

```sh
cd desktop
bun install
bun dev      # browser preview at http://localhost:1420
bun start    # Tauri window
```

The terminal connects to `http://localhost:3001` by default. Override it with
`VITE_API_URL` when the engine runs elsewhere.

If the engine is not running the UI shows an offline connection pill and keeps
retrying, so the shell is still explorable.

## What the demo shows

- 44 instruments across stocks, forex, and crypto, with correlated moves,
  changing volatility regimes, live candles, and a two-sided order book.
- Three funded paper accounts for manual trading.
- Six bot sleeves with different styles: momentum, mean reversion, breakout,
  noise/scalping, FX carry, and a two-sided market maker.
- Live fills, positions, P&L, equity, order history, and an activity feed.

Everything is simulated. Prices are not investment data.
