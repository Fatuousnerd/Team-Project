use std::net::SocketAddr;
use std::sync::Arc;
use std::time::Duration;

use trading_bot_logic::db::Db;
use trading_bot_logic::server;
use trading_bot_logic::AppState;

#[tokio::main]
async fn main() {
    tracing_subscriber::fmt()
        .with_env_filter(tracing_subscriber::EnvFilter::from_default_env())
        .init();

    let database_url = std::env::var("DATABASE_URL")
        .unwrap_or_else(|_| "postgres://postgres:postgres@127.0.0.1:54322/postgres".to_string());
    let db = connect_database(&database_url).await;
    db.migrate()
        .await
        .expect("could not apply the Supabase schema");

    let state = Arc::new(AppState::new(db));
    state
        .hydrate()
        .await
        .expect("could not restore accounts from Postgres");
    state
        .seed_demo()
        .await
        .expect("could not seed the demo account");
    state
        .restore_or_seed_bots()
        .await
        .expect("could not restore bot sleeves from Postgres");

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
        let mut ticks: u64 = 0;
        loop {
            interval.tick().await;
            ticks = ticks.wrapping_add(1);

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

            // Checkpoint sleeves to Postgres roughly every five seconds. This
            // keeps balances, positions, counters, and status across restarts
            // without writing six accounts on every 250 ms tick.
            if ticks.is_multiple_of(20) {
                if let Err(error) = ticker.persist_bots().await {
                    tracing::warn!("could not persist bot sleeves: {error:?}");
                }
            }
        }
    });

    let addr: SocketAddr = "0.0.0.0:3001".parse().expect("valid socket address");
    server::run(state, addr).await;
}

/// Wait briefly for the Docker database on a cold start, then give up with a
/// message that points at the compose command.
async fn connect_database(url: &str) -> Db {
    for attempt in 0..30 {
        match Db::connect(url).await {
            Ok(db) => {
                tracing::info!("connected to local Supabase Postgres");
                return db;
            }
            Err(error) => {
                if attempt == 29 {
                    panic!(
                        "could not reach Postgres at {url}. Start it with \
                         `docker compose -f supabase/docker-compose.yml up -d` ({error:?})"
                    );
                }
                if attempt == 0 {
                    tracing::warn!(
                        "waiting for local Supabase Postgres at {url}; start it with \
                         `docker compose -f supabase/docker-compose.yml up -d`"
                    );
                }
                tokio::time::sleep(Duration::from_secs(1)).await;
            }
        }
    }
    unreachable!()
}
