# Sandeep Database REST API

Base URL: `https://your-database-domain`

All endpoints except `GET /health` require:

```http
Authorization: Bearer YOUR_SDB_API_TOKEN
Content-Type: application/json
```

The API rejects request bodies larger than 25 MiB with HTTP `413 Payload Too Large`.

## Health

- `GET /health` — public liveness check.

## Key/value

- `GET /v1/kv` — list all key/value entries.
- `GET /v1/kv/{key}` — read one value.
- `PUT /v1/kv/{key}` — write `{"value":"text"}`.
- `DELETE /v1/kv/{key}` — delete a key.

## Tables and rows

- `GET /v1/tables` — list table names.
- `POST /v1/tables` — create a table with `{"name":"users","columns":["name","email"]}`.
- `GET /v1/tables/{name}` — return table schema and stored rows.
- `GET /v1/tables/{name}/rows` — list rows. Each row includes `_id`.
- `POST /v1/tables/{name}/rows` — insert a JSON object matching the table columns.
- `PUT /v1/tables/{name}/rows/{id}` — update fields in a row.
- `DELETE /v1/tables/{name}/rows/{id}` — delete a row.

## Query

- `POST /v1/query` — execute the supported SDBQL subset with `{"statement":"SELECT * FROM users"}`.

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

The engine is a single-process database using one append-only file. The API serializes in-process access through a mutex and has automated HTTP tests for public health, bearer-token enforcement, and table/row operations. Startup recovery discards an unterminated final log record but deliberately fails on malformed complete records. It still uses one global API token and one shared database; it does not provide tenant-level isolation, transactions, SQL filtering/joins/indexes, multi-process locking, per-user API keys, rate limiting, or a production deployment. Keep it behind HTTPS and a trusted reverse proxy, restrict access, and do not use it for important customer data until the remaining controls, crash-recovery testing, and operational monitoring are complete.