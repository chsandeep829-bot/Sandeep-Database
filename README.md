# Sandeep Database

Sandeep Database is an independent persistent database engine written in Rust. The native Rust engine and its HTTP API are the database implementation; this project does not require Cloudflare D1, Durable Objects, Turso, Firebase, or Supabase.

## Current implementation

- Persistent append-only JSON-lines database file
- SHA-256 checksums on new log records, checked on startup
- Backward-compatible replay of legacy log records
- Startup recovery truncates an incomplete final append while rejecting corruption in complete records
- Persistent key/value operations: set, get, delete, list
- Persistent tables and JSON-object rows with automatic row IDs
- Column validation for inserts and updates
- Initial SDBQL subset: SELECT, JSON INSERT, JSON UPDATE, DELETE by row ID
- File backup and validated restore with unique staging and durability syncs
- Atomic log compaction into a checksummed snapshot, preserving keys, tables, row IDs, and indexes
- Authenticated database statistics for key, table, row, and storage-byte counts
- Authenticated Rust/Axum HTTP API
- Isolated per-database files with independent bearer tokens configured through `SDB_DATABASE_TOKENS`
- Tenant-isolated table, row, query, and key/value APIs
- Atomic key/value transactions persisted as a single checksummed log record (up to 1000 operations)
- Rust unit tests, HTTP API integration tests, and GitHub Actions CI

## Build and test

Requires stable Rust:

```bash
cargo test --all-targets
cargo build --release
```

## Run the API

Set a private token with at least 32 characters:

```bash
export SDB_API_TOKEN="$(openssl rand -hex 32)"
cargo run --release -- --db ./sandeep.db serve --bind 127.0.0.1:8787
```

The service exposes health, authenticated statistics, key/value, table, row, and query routes. See [REST API documentation](docs/REST_API.md).

## CLI examples

```bash
cargo run -- --db ./sandeep.db set greeting "Hello"
cargo run -- --db ./sandeep.db get greeting
cargo run -- --db ./sandeep.db create-table users name age
cargo run -- --db ./sandeep.db insert users '{"name":"Sandeep","age":21}'
cargo run -- --db ./sandeep.db select users
cargo run -- --db ./sandeep.db tables
cargo run -- --db ./sandeep.db backup ./sandeep-backup.sdb
cargo run -- --db ./sandeep.db verify
cargo run -- --db ./sandeep.db compact
```

## Hosting

- [Native Ubuntu VPS deployment](docs/DEPLOYMENT.md)
- [Android Termux setup](docs/TERMUX.md)

The database file must live on persistent storage. Termux on a phone is suitable for development/testing, not reliable always-on production hosting. For public access, use HTTPS through a properly configured reverse proxy or tunnel and keep the database file on a persistent disk.

## Current limitations

This is an early single-process engine, not production-ready. Tenant-isolated databases support key/value, tables, rows, queries, and key/value transactions through `/v1/databases/{database}/...`, with separate tokens configured by `SDB_DATABASE_TOKENS`. The main database routes use the administrator bearer token from `SDB_API_TOKEN`. Token hashing/rotation, table/row transactions, SQL filtering/joins/order-by, indexes, multi-process locking, encryption at rest, rate limiting, and automatic background log compaction is not implemented; run `sdb compact` (or `cargo run -- compact`) to compact manually. Protect it and use HTTPS. SHA-256 checksums detect accidental corruption, not deliberate tampering by an attacker.

## Sandeep Storage integration

Sandeep Storage is not yet implemented in this repository. The intended design stores bucket/object metadata in this database and keeps file payloads in the configured blob backend (initially Telegram). See [Storage integration plan](docs/STORAGE_INTEGRATION.md) for the unfinished work.

## Roadmap

1. Extend tenant isolation to tables, rows, and queries; add secure key rotation
2. Multi-process-safe storage and transaction support
3. Log compaction and recovery improvements
4. Expanded SDBQL, filtering, ordering, and indexes
5. Sandeep Storage metadata and Telegram payload adapter
6. Web dashboard and Android management app

## License

MIT
