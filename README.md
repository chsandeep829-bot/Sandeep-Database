# Sandeep Database

An independent database engine written in Rust. This repository is under active development.

## Implemented
- Append-only JSON-lines operation log with synchronous data flushes
- Persistent key/value operations: set, get, delete, list
- Persistent table catalog and JSON-object rows
- Table column validation and automatic row IDs
- Replay of operations after process restart
- Rust unit tests and GitHub Actions CI workflow

## Build and test
Requires stable Rust.

    cargo test
    cargo build --release

## CLI examples

    cargo run -- --db ./sandeep.db set greeting "Hello"
    cargo run -- --db ./sandeep.db get greeting
    cargo run -- --db ./sandeep.db create-table users name age
    cargo run -- --db ./sandeep.db insert users '{"name":"Sandeep","age":21}'
    cargo run -- --db ./sandeep.db select users
    cargo run -- --db ./sandeep.db tables
    cargo run -- --db ./sandeep.db delete-row users 1

## Important limitations
This is an early single-process prototype, not production-ready. It does not yet implement SQL/SDBQL, B+ tree indexes, transactions, multi-process locking, authentication, encryption, or a network API. The log currently skips malformed records during replay; robust corruption detection and recovery are future work. Back up data files while the storage format is evolving.

## Roadmap
1. Storage integrity checks, snapshots, and recovery
2. Typed schemas, constraints, and query language (SDBQL)
3. B+ tree indexes
4. Transactions and concurrency control
5. Authenticated REST API
6. Web dashboard and Android management app

## License
MIT
