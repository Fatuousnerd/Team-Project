# Meridian — Desktop UI

Tauri v2 desktop terminal for the paper-trading engine in
[`../crates/bot`](../crates/bot). React 19, TypeScript, Tailwind CSS v4, and the
shadcn `base-nova` component set.

The app is a client, not a simulator: prices, candles, depth, positions, orders,
and bot state all come from the Rust engine over REST and WebSocket.

## Run

Start the local Supabase database and the engine first:

```sh
docker compose -f supabase/docker-compose.yml up -d
cargo run -p bot
```

Then the desktop app:

```sh
bun install
bun dev        # browser at http://localhost:1420
bun start      # Tauri window (compiles src-tauri)
bun typescript # tsc + production build
bun lint       # Biome + cargo fmt
```

The API base defaults to `http://localhost:3001`. Set `VITE_API_URL` to point
the UI somewhere else. If the engine is down the connection pill switches to
offline and the client retries with backoff.

## Sign in and account setup

The app boots into `/login`. Sign in with an existing account or create one.
New users are sent to `/setup` to name a paper or margin account and pick a
starting cash balance. The demo login is `demo@meridian.local / meridian`.

The session token is kept in local storage. It is sent as a bearer token on
every REST call and as `?token=...` on the WebSocket. Signing out closes the
socket and clears the local market state.

## Design system

| Token      | Value                                                     |
| ---------- | --------------------------------------------------------- |
| Base       | Ink — near-black neutrals with a faint green undertone     |
| Accent     | Emerald — primary actions, gains, live state               |
| Negative   | Rose — losses, sells, destructive intent                   |
| Contrast   | Flat surfaces, hairline borders, **no gradients anywhere** |
| Type       | Inter Variable, tabular numerals for every price/P&L value |
| Themes     | Dark first, matching light palette, persisted locally      |

All colors live as CSS custom properties in `src/App.css` and are exposed to
Tailwind through `@theme inline`. Edit tokens there, not in components.

## Routes

| Path                | Screen                                                                   |
| ------------------- | ------------------------------------------------------------------------ |
| `/login`            | Sign in or create a local account                                        |
| `/setup`            | Name a paper/margin account and choose starting cash                     |
| `/`                 | Dashboard — equity curve, allocation, positions, watchlist, activity     |
| `/markets`          | Sortable/filterable instrument table with sparklines                     |
| `/markets/:symbol`  | Candlestick chart + order ticket + live order book + time & sales         |
| `/portfolio`        | Positions, allocation, cash deposits/withdrawals, account switching      |
| `/orders`           | Order history with inline cancel                                         |
| `/strategies`       | Bot cards, pause/resume, create-strategy dialog                          |
| `/settings`         | Profile, appearance, trading defaults, notifications                     |

`⌘K` / `Ctrl+K` opens the command palette (pages + all symbols). The sidebar
collapses to icons (`⌘B`). Toasts confirm every paper action.

## Data layer

```text
src/lib/market/
├─ api.ts     # REST calls, auth, WebSocket stream, API -> UI mappers
├─ store.ts   # Zustand: session, quotes, accounts, positions, orders, cash
├─ derive.ts  # selectors, modelled equity curve, derived stats
├─ format.ts  # currency/percent/price formatting
└─ types.ts   # UI-facing Quote/Position/Order/Strategy/User shapes
```

- `bootstrapAuth()` restores a stored token through `GET /auth/me`; the router
  gates the app shell until that completes.
- `startMarketStream()` opens `/ws/stream` once and applies each user-scoped
  snapshot to the store. It also performs an initial `GET /snapshot`.
- `placeOrder`, `cancelOrder`, `toggleStrategy`, and `addStrategy` call the
  engine and refresh the snapshot.
- `deposit` and `withdraw` post to the account cash routes and update the local
  account, cash history, and activity feed immediately.
- `PriceChart` polls `/candles/:symbol` and draws OHLC candlesticks with volume;
  `OrderBook` polls `/orderbook/:symbol`; time & sales uses snapshot fills.
- Only the signed-in user's accounts are returned by the API. Bot sleeves are
  surfaced through the `/bots` cards, while their fills still appear in the
  tape.

## Source layout

```text
src/
├─ components/app/     # App-specific composed UI (tables, ticket, charts…)
├─ components/ui/      # shadcn primitives (generated, do not hand-edit)
├─ hooks/              # useMarketStream, useTheme
├─ layouts/AppShell.tsx
├─ lib/market/         # API client, Zustand store, types, formatting
├─ lib/router.tsx      # Hash router (safer for packaged Tauri builds)
└─ pages/              # One file per route
```

## Notes

- The engine is the single source of truth. There is no local price simulator
  left in the desktop package.
- Sessions, accounts, positions, orders, and cash movements live in the local
  Supabase Postgres database and survive engine restarts.
- Settings switches are presentation-only for the demo; wire them to a config
  store or Tauri store plugin when persistence is needed.
- Tauri `csp` is disabled so the packaged app can reach `localhost:3001` during
  development.
