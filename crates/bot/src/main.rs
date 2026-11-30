use std::net::SocketAddr;
use std::sync::Arc;
use std::time::Duration;

use trading_bot_logic::server;
use trading_bot_logic::AppState;

#[tokio::main]
async fn main() {
    tracing_subscriber::fmt()
        .with_env_filter(tracing_subscriber::EnvFilter::from_default_env())
        .init();

    let state = Arc::new(AppState::new());
    state.engine.seed_accounts();
    state.seed_bots();

    // Prime the books and account equity before the first request.
    {
        let market = state.market.read().unwrap();
        state.engine.refresh_liquidity(&market);
        state.engine.mark_to_market(&market);
    }

    // Simulation loop: prices, candles, liquidity, equity, then bots.
    let ticker = state.clone();
    tokio::spawn(async move {
        let mut interval = tokio::time::interval(Duration::from_millis(250));
        loop {
            interval.tick().await;

            {
                let mut market = ticker.market.write().unwrap();
                market.tick();
            }
            {
                let market = ticker.market.read().unwrap();
                ticker.candles.write().unwrap().update(&market);
                ticker.engine.refresh_liquidity(&market);
                ticker.engine.mark_to_market(&market);
            }
            {
                let market = ticker.market.read().unwrap();
                let candles = ticker.candles.read().unwrap();
                ticker
                    .bots
                    .write()
                    .unwrap()
                    .run_tick(&ticker.engine, &market, &candles);
            }
        }
    });

    let addr: SocketAddr = "0.0.0.0:3001".parse().expect("valid socket address");
    server::run(state, addr).await;
}
