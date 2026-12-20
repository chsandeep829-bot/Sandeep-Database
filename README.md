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

The API exposes:
- `GET /health` — public liveness check
- `GET /v1/kv` — list key/value entries (Bearer token required)
- `GET /v1/kv/{key}` — read a value (Bearer token required)
- `PUT /v1/kv/{key}` — write JSON body `{"value":"text"}` (Bearer token required)
- `DELETE /v1/kv/{key}` — delete a key (Bearer token required)

Example:

    curl -H "Authorization: Bearer $SDB_API_TOKEN" http://127.0.0.1:8787/v1/kv
    curl -X PUT -H "Authorization: Bearer $SDB_API_TOKEN" -H "Content-Type: application/json" -d '{"value":"Hello"}' http://127.0.0.1:8787/v1/kv/greeting

## Docker
Build and run with a persistent volume:

    docker build -t sandeep-database .
    docker run -d --name sandeep-database -p 8787:8787 -v sdb-data:/var/lib/sandeep-db -e SDB_API_TOKEN="$SDB_API_TOKEN" sandeep-database

Keep the database directory on persistent storage and back it up regularly.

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

## Cloudflare deployment notes
The Rust engine must run in a persistent container or server; a Worker alone cannot host its local append-only database file. Cloudflare can sit in front of the service using a supported tunnel or container deployment, and R2 can hold off-host backup copies. This repository does not yet deploy automatically to Cloudflare or upload backups to R2. Do not add API credentials until the deployment target and resource bindings are configured.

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
