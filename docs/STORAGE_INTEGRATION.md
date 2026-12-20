# Sandeep Storage integration

This document defines how storage will be added to the existing Sandeep Database engine. The database's own append-only log remains the source of truth for storage metadata. No D1, Firebase, Supabase, or other database is part of this design.

## Architecture

- **Metadata:** Sandeep Database tables and its existing persistent log.
- **File payloads:** a separately configured blob backend. The initial planned adapter is Telegram Bot API, subject to its file-size and availability limits.
- **API:** the existing authenticated Rust/Axum service. Storage endpoints will be served by this service, not by a Cloudflare Worker that cannot access the database's local file.
- **Deployment:** a persistent Rust process/container with a durable volume for the database file. A reverse proxy or Cloudflare Tunnel may expose HTTPS access.

## Metadata tables

The service will create these tables on startup if they do not exist:

### storage_buckets
| Column | Meaning |
|---|---|
| name | Unique bucket name |
| created_at | UTC RFC 3339 creation time |

### storage_objects
| Column | Meaning |
|---|---|
| bucket | Parent bucket name |
| key | Object key within the bucket |
| size | Payload size in bytes |
| content_type | MIME type |
| backend | Payload backend identifier |
| backend_file_id | Backend-specific stable file identifier |
| backend_message_id | Optional backend message identifier |
| created_at | UTC RFC 3339 creation time |

The pair `(bucket, key)` must be unique at the API layer. Object replacement must only publish new metadata after the payload upload succeeds. Deletion must remove the payload first and then metadata; failed backend deletion must leave metadata intact so the object is not silently orphaned.

## Planned REST API

All endpoints except `GET /health` require the existing `Authorization: Bearer <SDB_API_TOKEN>` header.

| Method | Path | Purpose |
|---|---|---|
| GET | /v1/storage/buckets | List buckets |
| POST | /v1/storage/buckets | Create bucket: `{"name":"assets"}` |
| DELETE | /v1/storage/buckets/{bucket} | Delete an empty bucket |
| GET | /v1/storage/buckets/{bucket}/objects | List object metadata |
| PUT | /v1/storage/buckets/{bucket}/objects/{key} | Upload raw bytes and metadata |
| GET | /v1/storage/buckets/{bucket}/objects/{key} | Download object bytes |
| DELETE | /v1/storage/buckets/{bucket}/objects/{key} | Delete object and metadata |

## Implementation order and safety

1. Add table-backed bucket/object metadata operations to the Rust engine and test persistence across restart.
2. Add authenticated bucket and object metadata routes.
3. Implement the payload-backend interface and Telegram adapter, keeping tokens in environment secrets only.
4. Add streaming, size limits, MIME handling, replacement/deletion consistency, and integration tests.
5. Document persistent deployment and backups.

## Current status

This is an integration specification, not a claim that the endpoints or Telegram adapter are already implemented. The current HTTP service still exposes only key/value routes. Do not configure Telegram credentials or deploy this design as a working storage API until implementation and tests are complete.
