# Local Supabase database

Meridian uses the official Supabase Postgres image as its local database. There
is no cloud project and no external service: Docker runs Postgres on
`localhost:54322`, the Rust engine applies the schema, and every user, session,
account, order, position, fill, and cash movement is persisted in the
`meridian-pgdata` volume.

## Start

```sh
docker compose -f supabase/docker-compose.yml up -d
```

The engine defaults to:

```text
postgres://postgres:postgres@127.0.0.1:54322/postgres
```

Override with `DATABASE_URL` if needed. Schema lives in
[`migrations/0001_init.sql`](migrations/0001_init.sql) and is applied
idempotently when `cargo run -p bot` starts.

## Stop / reset

```sh
docker compose -f supabase/docker-compose.yml down       # keep data
docker compose -f supabase/docker-compose.yml down -v    # wipe data
```

The first engine start creates one starter login:

```text
demo@meridian.local / meridian
```

New users get their own paper account during onboarding. Deposits and
withdrawals are recorded in `cash_transactions`; positions and order history
are restored from the database when the engine restarts.
