import { DurableObject } from "cloudflare:workers";

const json = (data, status = 200) =>
  new Response(JSON.stringify(data), {
    status,
    headers: { "content-type": "application/json; charset=utf-8", "cache-control": "no-store" },
  });

const error = (message, status = 400) => json({ error: message }, status);

function safeName(value, label = "name") {
  if (typeof value !== "string" || !/^[A-Za-z_][A-Za-z0-9_-]{0,62}$/.test(value)) {
    throw new Error(`Invalid ${label}. Use 1-63 letters, numbers, underscores or hyphens; start with a letter or underscore.`);
  }
  return value;
}

async function readJson(request) {
  try { return await request.json(); }
  catch { throw new Error("Request body must be valid JSON"); }
}

export class SandeepDatabase extends DurableObject {
  constructor(ctx, env) {
    super(ctx, env);
    this.ctx.blockConcurrencyWhile(async () => {
      this.ctx.storage.sql.exec(`
        CREATE TABLE IF NOT EXISTS sdb_kv (
          key TEXT PRIMARY KEY,
          value TEXT NOT NULL
        );
        CREATE TABLE IF NOT EXISTS sdb_tables (
          name TEXT PRIMARY KEY,
          columns_json TEXT NOT NULL,
          next_id INTEGER NOT NULL DEFAULT 1
        );
        CREATE TABLE IF NOT EXISTS sdb_rows (
          table_name TEXT NOT NULL,
          row_id INTEGER NOT NULL,
          data_json TEXT NOT NULL,
          PRIMARY KEY (table_name, row_id)
        );
        CREATE INDEX IF NOT EXISTS sdb_rows_table_idx ON sdb_rows(table_name, row_id);
      `);
    });
  }

  async listValues() {
    return this.ctx.storage.sql.exec("SELECT key, value FROM sdb_kv ORDER BY key").toArray();
  }
  async getValue(key) {
    return this.ctx.storage.sql.exec("SELECT key, value FROM sdb_kv WHERE key = ?", key).toArray()[0] ?? null;
  }
  async putValue(key, value) {
    this.ctx.storage.sql.exec(
      "INSERT INTO sdb_kv (key, value) VALUES (?, ?) ON CONFLICT(key) DO UPDATE SET value = excluded.value",
      key, value,
    );
  }
  async deleteValue(key) {
    const result = this.ctx.storage.sql.exec("DELETE FROM sdb_kv WHERE key = ?", key);
    return result.rowsWritten > 0;
  }
  async listTables() {
    return this.ctx.storage.sql.exec("SELECT name FROM sdb_tables ORDER BY name").toArray().map((row) => row.name);
  }
  async createTable(name, columns) {
    if (!Array.isArray(columns) || columns.length === 0 ||
        columns.some((c) => typeof c !== "string" || !/^[A-Za-z_][A-Za-z0-9_]{0,62}$/.test(c)) ||
        new Set(columns).size !== columns.length) {
      throw new Error("Columns must be a non-empty array of unique valid column names");
    }
    if (this.ctx.storage.sql.exec("SELECT name FROM sdb_tables WHERE name = ?", name).toArray().length) {
      throw new Error(`Table already exists: ${name}`);
    }
    this.ctx.storage.sql.exec("INSERT INTO sdb_tables (name, columns_json, next_id) VALUES (?, ?, 1)", name, JSON.stringify(columns));
    return { name, created: true };
  }
  async getTable(name) {
    const table = this.ctx.storage.sql.exec(
      "SELECT name, columns_json, next_id FROM sdb_tables WHERE name = ?", name,
    ).toArray()[0];
    if (!table) return null;
    const rows = await this.listRows(name);
    return { columns: JSON.parse(table.columns_json), rows: Object.fromEntries(rows.map((r) => [r._id, Object.fromEntries(Object.entries(r).filter(([k]) => k !== "_id"))])), next_id: table.next_id };
  }
  async listRows(name) {
    const exists = this.ctx.storage.sql.exec("SELECT name FROM sdb_tables WHERE name = ?", name).toArray().length;
    if (!exists) return null;
    return this.ctx.storage.sql.exec(
      "SELECT row_id, data_json FROM sdb_rows WHERE table_name = ? ORDER BY row_id", name,
    ).toArray().map((row) => ({ ...JSON.parse(row.data_json), _id: row.row_id }));
  }
  async insertRow(name, row) {
    const table = this.ctx.storage.sql.exec(
      "SELECT columns_json, next_id FROM sdb_tables WHERE name = ?", name,
    ).toArray()[0];
    if (!table) throw new Error(`Unknown table: ${name}`);
    if (!row || typeof row !== "object" || Array.isArray(row)) throw new Error("A row must be a JSON object");
    const columns = JSON.parse(table.columns_json);
    for (const key of Object.keys(row)) if (!columns.includes(key)) throw new Error(`Unknown column '${key}' in table '${name}'`);
    for (const column of columns) if (!Object.hasOwn(row, column)) throw new Error(`Missing column '${column}'`);
    const id = table.next_id;
    this.ctx.storage.sql.exec("INSERT INTO sdb_rows (table_name, row_id, data_json) VALUES (?, ?, ?)", name, id, JSON.stringify(row));
    this.ctx.storage.sql.exec("UPDATE sdb_tables SET next_id = ? WHERE name = ?", id + 1, name);
    return { id, table: name };
  }
  async updateRow(name, id, changes) {
    const table = this.ctx.storage.sql.exec("SELECT columns_json FROM sdb_tables WHERE name = ?", name).toArray()[0];
    if (!table) throw new Error(`Unknown table: ${name}`);
    if (!changes || typeof changes !== "object" || Array.isArray(changes)) throw new Error("Update data must be a JSON object");
    const columns = JSON.parse(table.columns_json);
    for (const key of Object.keys(changes)) if (!columns.includes(key)) throw new Error(`Unknown column '${key}' in table '${name}'`);
    const current = this.ctx.storage.sql.exec(
      "SELECT data_json FROM sdb_rows WHERE table_name = ? AND row_id = ?", name, id,
    ).toArray()[0];
    if (!current) return false;
    this.ctx.storage.sql.exec(
      "UPDATE sdb_rows SET data_json = ? WHERE table_name = ? AND row_id = ?",
      JSON.stringify({ ...JSON.parse(current.data_json), ...changes }), name, id,
    );
    return true;
  }
  async deleteRow(name, id) {
    const result = this.ctx.storage.sql.exec(
      "DELETE FROM sdb_rows WHERE table_name = ? AND row_id = ?", name, id,
    );
    return result.rowsWritten > 0;
  }
  async execute(statement) {
    if (typeof statement !== "string" || statement.length > 10000) throw new Error("Query statement must be a string of at most 10,000 characters");
    const q = statement.trim().replace(/;\s*$/, "").trim();
    let match = q.match(/^SELECT\s+\*\s+FROM\s+([A-Za-z_][A-Za-z0-9_-]{0,62})$/i);
    if (match) {
      const rows = await this.listRows(match[1]);
      if (!rows) throw new Error(`Unknown table: ${match[1]}`);
      return JSON.stringify(rows, null, 2);
    }
    match = q.match(/^INSERT\s+INTO\s+([A-Za-z_][A-Za-z0-9_-]{0,62})\s+JSON\s+(\{[\s\S]*\})$/i);
    if (match) return `Inserted row id ${(await this.insertRow(match[1], JSON.parse(match[2]))).id}`;
    match = q.match(/^UPDATE\s+([A-Za-z_][A-Za-z0-9_-]{0,62})\s+SET\s+JSON\s+(\{[\s\S]*\})\s+WHERE\s+id\s*=\s*(\d+)$/i);
    if (match) return await this.updateRow(match[1], Number(match[3]), JSON.parse(match[2])) ? "Row updated" : "Row not found";
    match = q.match(/^DELETE\s+FROM\s+([A-Za-z_][A-Za-z0-9_-]{0,62})\s+WHERE\s+id\s*=\s*(\d+)$/i);
    if (match) return await this.deleteRow(match[1], Number(match[2])) ? "Row deleted" : "Row not found";
    throw new Error("Unsupported SDBQL statement. Supported: SELECT * FROM, JSON INSERT, JSON UPDATE ... WHERE id, DELETE ... WHERE id");
  }
}

export default {
  async fetch(request, env) {
    const url = new URL(request.url);
    if (request.method === "GET" && url.pathname === "/health") {
      return json({ service: "Sandeep Database", status: "online", engine: "SQLite Durable Objects", version: "cloudflare" });
    }
    if (!env.SDB_API_TOKEN || env.SDB_API_TOKEN.length < 32) return error("SDB_API_TOKEN is not configured", 503);
    if (request.headers.get("authorization") !== `Bearer ${env.SDB_API_TOKEN}`) {
      return error("Missing or invalid bearer token", 401);
    }
    const db = env.SDB_DB.get(env.SDB_DB.idFromName("sandeep-primary"));
    try {
      if (request.method === "GET" && url.pathname === "/v1/kv") return json(await db.listValues());
      let m = url.pathname.match(/^\/v1\/kv\/(.+)$/);
      if (m) {
        const key = decodeURIComponent(m[1]);
        if (request.method === "GET") {
          const value = await db.getValue(key);
          return value ? json(value) : error("Key not found", 404);
        }
        if (request.method === "PUT") {
          const body = await readJson(request);
          if (typeof body.value !== "string") return error("value must be a string");
          await db.putValue(key, body.value);
          return new Response(null, { status: 204 });
        }
        if (request.method === "DELETE") return await db.deleteValue(key) ? new Response(null, { status: 204 }) : error("Key not found", 404);
      }
      if (url.pathname === "/v1/tables" && request.method === "GET") return json(await db.listTables());
      if (url.pathname === "/v1/tables" && request.method === "POST") {
        const body = await readJson(request);
        const name = safeName(body.name, "table name");
        return json(await db.createTable(name, body.columns), 201);
      }
      m = url.pathname.match(/^\/v1\/tables\/([^/]+)$/);
      if (m && request.method === "GET") {
        const table = await db.getTable(safeName(decodeURIComponent(m[1]), "table name"));
        return table ? json(table) : error("Table not found", 404);
      }
      m = url.pathname.match(/^\/v1\/tables\/([^/]+)\/rows$/);
      if (m) {
        const name = safeName(decodeURIComponent(m[1]), "table name");
        if (request.method === "GET") {
          const rows = await db.listRows(name);
          return rows ? json(rows) : error("Table not found", 404);
        }
        if (request.method === "POST") return json(await db.insertRow(name, await readJson(request)), 201);
      }
      m = url.pathname.match(/^\/v1\/tables\/([^/]+)\/rows\/(\d+)$/);
      if (m) {
        const name = safeName(decodeURIComponent(m[1]), "table name");
        const id = Number(m[2]);
        if (!Number.isSafeInteger(id) || id < 1) return error("Invalid row id");
        if (request.method === "PUT") return await db.updateRow(name, id, await readJson(request)) ? json({ updated: true, id }) : error("Row not found", 404);
        if (request.method === "DELETE") return await db.deleteRow(name, id) ? new Response(null, { status: 204 }) : error("Row not found", 404);
      }
      if (url.pathname === "/v1/query" && request.method === "POST") {
        const body = await readJson(request);
        return json({ result: await db.execute(body.statement) });
      }
      return error("Not found", 404);
    } catch (e) {
      const message = e instanceof Error ? e.message : "Database operation failed";
      const status = message.startsWith("Unknown table:") ? 404 : 400;
      return error(message, status);
    }
  },
};
