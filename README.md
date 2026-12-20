# Sandeep Database

An independent database engine written in Rust. This repository is under active development.

## Implemented
- Append-only JSON-lines operation log with synchronous data flushes
- SHA-256 checksums for new log records, verified during database startup
- Backward-compatible replay of legacy records without checksums
- Persistent key/value operations: set, get, delete, list
- Persistent table catalog and JSON-object rows
- Table column validation and automatic row IDs
- Initial SDBQL query executor: SELECT, JSON-based INSERT/UPDATE, and DELETE by row ID
- Replay of operations after process restart
- Validated file-level backup and restore operations
- Authenticated HTTP key/value API with bearer-token protection
- Docker image definition for running the Rust database service
- Rust unit tests and GitHub Actions CI workflow

## Build and test
Requires stable Rust.

    cargo test
    cargo build --release

## Run the HTTP API
Set a strong token (at least 32 characters) before starting the API:

    export SDB_API_TOKEN="replace-with-a-long-random-secret"
    cargo run --release -- --db ./sandeep.db serve --bind 0.0.0.0:8787

The authenticated API exposes health, key/value, table, row, and query routes. See [`docs/REST_API.md`](docs/REST_API.md) for the complete route list and examples. The current query language is a limited SDBQL subset, not full SQL.

Example:

    curl -H "Authorization: Bearer $SDB_API_TOKEN" http://127.0.0.1:8787/v1/kv
    curl -X PUT -H "Authorization: Bearer $SDB_API_TOKEN" -H "Content-Type: application/json" -d '{"value":"Hello"}' http://127.0.0.1:8787/v1/kv/greeting

## Run on Android with Termux
See [`docs/TERMUX.md`](docs/TERMUX.md) for a free development setup using your Android phone. The phone must stay awake, powered, and online; this is not reliable production hosting.

## Native VPS deployment (no Docker)
See [`docs/DEPLOYMENT.md`](docs/DEPLOYMENT.md) for a native Ubuntu deployment using systemd and a persistent disk.

## CLI examples

    cargo run -- --db ./sandeep.db set greeting "Hello"
    cargo run -- --db ./sandeep.db get greeting
    cargo run -- --db ./sandeep.db create-table users name age
    cargo run -- --db ./sandeep.db insert users '{"name":"Sandeep","age":21}'
    cargo run -- --db ./sandeep.db select users
    cargo run -- --db ./sandeep.db tables
    cargo run -- --db ./sandeep.db delete-row users 1
    cargo run -- --db ./sandeep.db query 'SELECT * FROM users'
    cargo run -- --db ./sandeep.db backup ./sandeep-backup.sdb
    cargo run -- --db ./sandeep.db restore ./sandeep-backup.sdb
    cargo run -- --db ./sandeep.db verify

## Cloudflare deployment

The repository now includes a Cloudflare Workers API backed by a SQLite-backed Durable Object. The Cloudflare runtime uses SQLite directly through `ctx.storage.sql`; it does not use D1, Turso, or another external database provider. The existing Rust append-only engine remains available for local/Termux use and its tests.

- Worker entry point: `worker/index.js`
- Cloudflare configuration: `wrangler.jsonc`
- Durable Object class: `SandeepDatabase`
- Public API: same REST routes documented in `docs/REST_API.md`
- GitHub Actions: `.github/workflows/cloudflare-deploy.yml`

The API currently routes all requests to one named Durable Object (`sandeep-primary`). This provides a simple single-database deployment, not multi-tenant database isolation or horizontal database sharding. Cloudflare Durable Objects persist their SQLite state independently of Worker process lifetime. Cloudflare usage and storage are subject to the account's current plan limits and billing.

### GitHub Actions deployment

Add these repository Actions secrets:
- `CLOUDFLARE_API_TOKEN`: an API token with permission to deploy Workers and manage the Durable Object namespace.
- `CLOUDFLARE_ACCOUNT_ID`: your Cloudflare account ID.

The workflow runs Rust tests and validates the Worker on pushes and pull requests. On pushes to `main`, it deploys only when both Cloudflare secrets are present. Without them, checks still run and deployment is skipped.

See [Cloudflare deployment setup](docs/CLOUDFLARE_DEPLOYMENT.md) before the first deployment.

## Important limitations
This remains an early single-process prototype, not production-ready. The HTTP API currently exposes key/value operations only. SDBQL is a limited subset, with no filtering, joins, ordering, transactions, B+ tree indexes, multi-process locking, encryption, or automatic crash repair. The API uses a bearer token supplied through `SDB_API_TOKEN`; keep it private and use HTTPS. Checksums detect accidental data changes, not deliberate rewriting by an attacker. Back up data files while the storage format is evolving.

## Sandeep Storage integration

The storage integration is being designed to use Sandeep Database itself for bucket and object metadata. It does not use Cloudflare D1 or another external database. The planned payload adapter is separate from metadata storage (initially Telegram Bot API), while the authenticated Rust/Axum service remains the API host because it must access the persistent database file. See [`docs/STORAGE_INTEGRATION.md`](docs/STORAGE_INTEGRATION.md) for the architecture, metadata tables, planned routes, and implementation status. The storage endpoints and payload adapter are not yet implemented.

## Roadmap
1. Snapshot compaction and safe recovery from interrupted writes
2. Expand SDBQL with typed expressions, filtering, ordering, and constraints
3. B+ tree indexes
4. Transactions and concurrency control
5. R2 backup integration and deployment automation
6. Web dashboard and Android management app

## License
MIT
