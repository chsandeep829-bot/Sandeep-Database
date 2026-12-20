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
    cargo run -- --db ./sandeep.db query 'SELECT * FROM users'
    cargo run -- --db ./sandeep.db query 'INSERT INTO users JSON {"name":"Sandeep","age":21}'
    cargo run -- --db ./sandeep.db query 'UPDATE users SET JSON {"age":22} WHERE id = 1'
    cargo run -- --db ./sandeep.db query 'DELETE FROM users WHERE id = 1'
    cargo run -- --db ./sandeep.db backup ./sandeep-backup.sdb
    cargo run -- --db ./sandeep.db restore ./sandeep-backup.sdb
    cargo run -- --db ./sandeep.db verify

## Important limitations
This is an early single-process prototype, not production-ready. SDBQL currently supports only SELECT * FROM table, INSERT INTO table JSON {...}, UPDATE table SET JSON {...} WHERE id = N, and DELETE FROM table WHERE id = N; it is not full SQL and has no filtering, joins, ordering, or transactions. It does not yet implement B+ tree indexes, transactions, multi-process locking, authentication, encryption, or a network API. Database startup now stops with a line-numbered error when the operation log contains malformed JSON or a blank record, rather than silently skipping it. Backup and restore copy the operation log and validate the backup before restoring. Restore stages a validated copy before replacement; keep a separate backup before using it. Checksums are verified for newly written records; legacy records remain readable but are not retroactively protected. A checksum detects accidental data changes, not deliberate rewriting by an attacker. Automatic repair, torn-write recovery, and compacted snapshots are not implemented yet. Back up data files while the storage format is evolving.

## Roadmap
1. Compacted snapshots and safe recovery from interrupted writes
2. Expand SDBQL with typed expressions, filtering, ordering, and constraints
3. B+ tree indexes
4. Transactions and concurrency control
5. Authenticated REST API
6. Web dashboard and Android management app

## License
MIT
