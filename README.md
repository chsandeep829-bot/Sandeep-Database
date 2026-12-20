# Sandeep Database

An independent database engine written in Rust. The first milestone is a persistent key-value engine with a command-line interface, built as the foundation for tables, SDBQL, indexes, transactions, an API, and management apps.

## Current milestone
- Append-only JSON-lines storage log
- Persistent set, get, delete, and list operations
- Replay on startup
- Basic CLI and unit tests

This is an early development engine, not production-ready. SQL, multi-process locking, concurrent transactions, encryption, and network access are not implemented yet.

## Build
Requires stable Rust.

    cargo test
    cargo build --release

## Run

    cargo run -- --db ./sandeep.db set greeting "Hello, Sandeep"
    cargo run -- --db ./sandeep.db get greeting
    cargo run -- --db ./sandeep.db list
    cargo run -- --db ./sandeep.db delete greeting

## Roadmap
1. Storage format and recovery tests
2. Tables, schemas, and typed values
3. SDBQL query parser and executor
4. B+ tree indexes
5. Transactions and crash recovery
6. Authenticated REST API
7. Web dashboard and Android management app

## License
MIT
