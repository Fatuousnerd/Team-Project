# system1

Ollama-backed **System 1** decision layer for the Meridian trading app.

The crate is intentionally independent from `crates/bot`. It accepts a
point-in-time market/account snapshot, asks a locally served **decision model**
for an action, and returns an order-ready decision after deterministic risk
guardrails. The desktop app (or a future bot loop) can depend on it without
pulling in Axum or the mock engine.

Default model: **`tev1:4b`** at `http://127.0.0.1:11434`.

## Why a separate crate?

- **Fast loop, small context.** The model sees compact indicators plus the last
  N candles, not the whole order history.
- **Deterministic safety.** The model proposes; `validate` disposes. Spread,
  freshness, confidence, sizing, stops, shorting, and exposure limits are
  enforced in Rust.
- **Testable.** `System1<B: DecisionBackend>` accepts a fake backend, so retry
  and guardrail behavior is covered without Ollama running.
- **Reusable.** The same logic can serve the Tauri UI, the Axum engine, or a
  headless paper-trading worker.

## Decision models, not chat models

`tev1:4b` advertises only the `decision` capability. It does **not** support
`/api/chat`; asking it to chat returns:

```text
HTTP 400: "tev1:4b" does not support chat
```

The crate therefore calls Ollama's System One endpoint,
`POST /v1/systemone`, with a shared `state` and typed questions. It also checks
`/api/tags` for the model's capabilities and fails early with a clear error if
the configured model is not decision-capable.

## Flow

```text
market/account state
        │
        ▼
MarketFeatures::compute   (SMA/EMA/MACD/RSI/ATR/vol/range/book imbalance)
        │
        ▼
build_request             (JSON state + 5 typed questions)
        │
        ▼
Ollama /v1/systemone      (action, edge, risk, stop, target)
        │
        ▼
proposal_from_response    (criterion index -> quantity / stop / target)
        │
        ▼
validate                  (risk guardrails, sizing, stops)
        │
        ▼
DecisionOutcome { decision, proposal, features, report, answers, source }
```

If the model returns missing or malformed answers, the engine returns a
**defensive hold** (`DecisionSource::FallbackHold`). Transport errors are
returned as `Err`; `decide_or_hold` converts them to a hold.

## Questions asked

| Name | Type | Purpose |
|------|------|---------|
| `action` | `choice` | `buy`, `sell`, `hold`, or `close`, with a description of each. |
| `confidence` | `noul` | Probability that the snapshot offers a clear positive-expectancy trade after spread, fees, slippage, and required edge. |
| `risk` | `score` | Fraction of equity to commit, from 0.25 % to 7.5 %. |
| `stop_atr` | `score` | Protective stop distance, from 0.5× to 5× ATR. |
| `target_rr` | `score` | Take-profit reward/risk, from 1R to 5R. |

The engine maps the `action` choice and the `confidence` probability into a
combined confidence (`edge × chosen-action probability`). Entries below
`RiskPolicy::min_confidence` are blocked by the guardrails. Scores are rounded
to the nearest criterion index and then mapped to a notional, stop price, and
target price.

The model's `state` includes the quote, indicators, the last 40 valid candles,
top book levels, account/position, open orders, recent fills, risk limits,
all-in costs, and the deterministic blockers that will be enforced afterwards.
Showing the blockers lets the model hold for the same reasons the guardrails
would block it.

## Quick start

```rust
use system1::{Action, System1, TradingContext};

let system = System1::from_env()?;          // model defaults to tev1:4b
system.ensure_model().await?;               // checks presence + decision capability

let outcome = system.decide(&context).await?;
match outcome.decision.action {
    Action::Buy | Action::Sell | Action::Close => execute(outcome.decision),
    Action::Hold => log(outcome.decision.rationale),
}
```

`TradingContext` owns the snapshot. `RiskPolicy` lives inside it, so the demo
UI can use the same engine with different guardrails per account.

## Configuration

`OllamaConfig::from_env()` reads:

| Variable | Default | Purpose |
|----------|---------|---------|
| `SYSTEM1_OLLAMA_URL` or `OLLAMA_HOST` | `http://127.0.0.1:11434` | Ollama base URL. A bare `host:port` gets `http://`. |
| `SYSTEM1_MODEL` | `tev1:4b` | Decision model tag. |
| `SYSTEM1_TIMEOUT_SECS` | `1800` | Per-request timeout (1–3600). |
| `SYSTEM1_KEEP_ALIVE` | `10m` | How long Ollama keeps the model loaded. |

`OllamaConfig` also exposes `base_url`, `model`, `request_timeout`,
`connect_timeout`, and `keep_alive` directly. Generation controls such as
temperature and seed are not used: the System One endpoint does not accept
them.

## Guardrails

All percentages in `RiskPolicy` are **fractions of equity** (`0.05` = 5 %), not
percent units.

| Guard | Default | Behavior |
|-------|---------|----------|
| `max_order_notional_pct` | `0.05` | Caps a single order; downsizes. |
| `max_position_notional_pct` | `0.20` | Caps post-fill position; downsizes or blocks increases. |
| `max_gross_exposure_pct` | `1.00` | Caps total account exposure when supplied. |
| `max_risk_per_trade_pct` | `0.01` | Sizes quantity from entry-to-stop risk. |
| `max_daily_loss_pct` | `0.03` | Blocks new risk; `close` still allowed. |
| `min_confidence` | `0.60` | Blocks entries below the threshold. |
| `max_spread_bps` | `20` | No new entries in a wide market. |
| `max_limit_deviation_bps` | `75` | Rejects far-away limit prices. |
| `require_stop_loss` | `true` | Derives a stop from ATR if the model omits one. |
| `min/max_stop_distance_bps` | `15 / 1200` | Rejects stops inside noise or absurdly far. |
| `allow_short` | `false` | Sells are capped to an existing long. |
| `allow_margin` | `false` | Buys are capped by cash. |
| `quantity_step` / `min_quantity` / `max_quantity` | `0` | Exchange sizing rules. |
| `price_tick` | `0` | Rounds limit/stop/target prices. |
| `min_seconds_between_trades` | `30` | Cooldown from `seconds_since_last_trade`. |

`close` bypasses most entry gates because reducing risk should remain possible,
but it still needs a valid quote, respects limit-price deviation, and is capped
to the current position.

Every adjustment is listed in `DecisionOutcome::report.adjustments`; warnings
(e.g. take-profit reward/risk below target) go in `warnings`. A blocked entry
comes back as `Hold` with `source = GuardrailHold` and the reason in
`blocked_reason`. The raw model answers are kept in
`DecisionOutcome::answers` for audit and UI transparency.

## Testing

```sh
cargo test -p system1          # 45 unit tests, no network
cargo clippy -p system1 --all-targets
```

With Ollama running:

```sh
ollama pull tev1:4b
cargo run -p system1 --example decide
cargo test -p system1 --test live_ollama -- --ignored
```

The example prints the model, available models, capabilities, latency,
attempts, and the full `DecisionOutcome` as JSON. It exits with a readable
message if Ollama is down, the model is missing, or the model is not a decision
model.

## Integrating with the app

1. Translate the engine/UI state into `TradingContext` (prices in quote
   currency, signed position quantity, policy fractions).
2. Run `System1::decide_or_hold` on a blocking task or a dedicated worker.
3. If the action is `Buy`/`Sell`, submit the returned `quantity` (and limit price
   if `order_type = Limit`). If `Close`, flatten/reduce.
4. Persist the whole outcome for audit; it includes the proposal, raw answers,
   features, adjustments, model, latency, and attempt count.

The crate does not place orders and does not know about `crates/bot` order
types. That translation belongs in the caller, which keeps the model layer
independent and prevents accidental coupling to the mock engine.

## Limitations

- Designed for a local, trusted Ollama instance. No authentication or TLS is
  configured by default (HTTPS URLs are accepted if the build has a TLS
  backend; the default features deliberately do not include one).
- Decision models score each question with a forward pass, and Ollama counts
  the shared state again for each question. On the 4-core CPU machine used for
  development, the full five-question profile took about **17 minutes** per
  decision (21k evaluated input tokens across five passes). The default timeout
  is set to 30 minutes for that reason. Use a GPU, keep the model loaded, or
  switch to a smaller decision model such as `tev1:0.8b` when latency matters.
- Small models can be confidently wrong. The guardrails cap damage; they do not
  guarantee profit. Paper-trade and review outcomes before risking capital.
- The state is capped at 40 candles by default to stay well inside an 8k
  context window.
