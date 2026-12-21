# Sandeep Database REST API

Base URL: `https://your-database-domain`

All endpoints except `GET /health` require:

```http
Authorization: Bearer YOUR_SDB_API_TOKEN
Content-Type: application/json
```

The API rejects request bodies larger than 25 MiB with HTTP `413 Payload Too Large`.

## Per-database isolation

The server supports separate database files and bearer tokens for each configured tenant. Configure `SDB_DATABASE_TOKENS` as a comma-separated list of `database_name=token` entries. Each token must contain at least 32 characters; database names may contain only letters, numbers, `_`, and `-` (maximum 64 characters). Example:

```bash
export SDB_DATABASE_TOKENS="app1=REPLACE_WITH_A_RANDOM_32_CHAR_SECRET,app2=REPLACE_WITH_ANOTHER_RANDOM_32_CHAR_SECRET"
```

Tenant files are stored in the `sdb-databases` directory beside the main `--db` file. A tenant token can access only its matching database name. These routes provide tenant-isolated key/value, table, row, and query operations:

- `GET /v1/databases/{database}/kv` — list keys and values.
- `GET /v1/databases/{database}/kv/{key}` — read a value.
- `PUT /v1/databases/{database}/kv/{key}` — write `{"value":"text"}`.
- `DELETE /v1/databases/{database}/kv/{key}` — delete a key.

Tenant table and query routes are:

## Health and statistics

- `GET /health` — public liveness check.
- `GET /v1/stats` — authenticated main-database counts: `key_count`, `table_count`, `row_count`, and `storage_bytes`.
- `GET /v1/databases/{database}/stats` — the same statistics for an authenticated tenant database, including its database name.

## Key/value

- `GET /v1/kv` — list all key/value entries.
- `GET /v1/kv/page?limit=100&offset=0&prefix=user:` — return a page of key/value entries, optionally filtered by key prefix. `limit` must be 1–1000; the response includes `items`, `total`, `limit`, `offset`, and `prefix`.
- Tenant equivalent: `GET /v1/databases/{database}/kv/page?limit=100&offset=0&prefix=user:`.
- `GET /v1/kv/{key}` — read one value.
- `PUT /v1/kv/{key}` — write `{"value":"text"}`.
- `DELETE /v1/kv/{key}` — delete a key.

## Tables and rows

- `GET /v1/tables` — list table names.
- `POST /v1/tables` — create a table with `{"name":"users","columns":["name","email"]}`.
- `GET /v1/tables/{name}` — return table schema and stored rows.
- `GET /v1/tables/{name}/rows` — list all rows. Each row includes `_id`.
- `GET /v1/tables/{name}/rows/page?limit=100&offset=0` — list a page of rows. `limit` defaults to 100 and must be 1–1000; `offset` defaults to 0. Returns `{\"rows\":[...],\"limit\":100,\"offset\":0,\"total\":N}`.
- Tenant equivalent: `GET /v1/databases/{database}/tables/{table}/rows/page?limit=100&offset=0`.
- `POST /v1/tables/{name}/rows` — insert a JSON object matching the table columns.
- `PUT /v1/tables/{name}/rows/{id}` — update fields in a row.
- `DELETE /v1/tables/{name}/rows/{id}` — delete a row.

## Transactions

A transaction request uses an `operations` array. Each operation is either a set operation (`op`, `key`, `value`) or a delete operation (`op`, `key`). The full batch is stored as one checksummed append-only record, so startup replay applies the batch as a unit. Empty batches and batches over 1000 operations are rejected. This initial transaction API covers key/value mutations only; it does not yet combine table and row mutations.

Example:

```bash
curl -X POST "$SDB_URL/v1/transaction" \
  -H "Authorization: Bearer $SDB_API_TOKEN" \
  -H "Content-Type: application/json" \
  -d '{"operations":[{"op":"set","key":"name","value":"Sandeep"},{"op":"delete","key":"old"}]}'
```

## Query

- `POST /v1/query` — execute the supported SDBQL subset with `{"statement":"SELECT * FROM users"}`.
- `POST /v1/transaction` — atomically apply up to 1000 key/value operations in one checksummed log record.

Current SDBQL supports `SELECT * FROM table`, JSON-based `INSERT`, JSON-based `UPDATE ... WHERE id = N`, and `DELETE ... WHERE id = N`. It is not a full SQL implementation yet.

## Examples

Create a table:

```bash
curl -X POST "$SDB_URL/v1/tables" \
  -H "Authorization: Bearer $SDB_API_TOKEN" \
  -H "Content-Type: application/json" \
  -d '{"name":"users","columns":["name","email"]}'
```

Insert a row:

```bash
curl -X POST "$SDB_URL/v1/tables/users/rows" \
  -H "Authorization: Bearer $SDB_API_TOKEN" \
  -H "Content-Type: application/json" \
  -d '{"name":"Sandeep","email":"sandeep@example.com"}'
```

Read rows:

```bash
curl "$SDB_URL/v1/tables/users/rows" \
  -H "Authorization: Bearer $SDB_API_TOKEN"
```

Query:

```bash
curl -X POST "$SDB_URL/v1/query" \
  -H "Authorization: Bearer $SDB_API_TOKEN" \
  -H "Content-Type: application/json" \
  -d '{"statement":"SELECT * FROM users"}'
```

## Important current limitations

The engine is a single-process database using append-only files. The API serializes in-process access through mutexes. Startup recovery discards an unterminated final log record but deliberately fails on malformed complete records. Tenant databases have independent files and configured bearer tokens, but tokens are currently supplied as plaintext environment configuration and there is no API for creating, rotating, or revoking them. Transactions currently cover key/value operations only. The engine does not yet provide SQL filtering/joins/indexes, multi-process locking, rate limiting, or a production deployment. Keep it behind HTTPS and a trusted reverse proxy, restrict access, and do not use it for important customer data until the remaining controls, crash-recovery testing, and operational monitoring are complete.

## Table indexes

Create a persistent equality index on a table column:

```http
POST /v1/tables/users/indexes
Authorization: Bearer YOUR_SDB_API_TOKEN
Content-Type: application/json

{"column":"email"}
```

Look up rows by an indexed value:

```http
POST /v1/tables/users/indexes/email/lookup
Authorization: Bearer YOUR_SDB_API_TOKEN
Content-Type: application/json

{"value":"user@example.com"}
```

The lookup response is `{"rows":[...]}`. Indexes are rebuilt from the operation log during startup and maintained on inserts, updates, and deletes. The tenant equivalents are under `/v1/databases/{database}/tables/{table}/indexes` and `/v1/databases/{database}/tables/{table}/indexes/{column}/lookup`, using that database's tenant bearer token. Indexes currently support equality lookups on JSON values; range scans and unique constraints are not provided.


## Equality-filtered SELECT

The SDBQL query endpoint also supports equality filters:

```json
{"statement":"SELECT * FROM users WHERE age = 21"}
```

The right-hand value must be valid JSON (for example, a number, boolean, null, or quoted string). If the selected column has an index, the engine uses that index; otherwise it scans the table. This is equality-only filtering: range comparisons, joins, ordering, and arbitrary SQL are not supported.
