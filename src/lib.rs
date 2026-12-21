use serde::{Deserialize, Serialize};
use serde_json::Value;
use sha2::{Digest, Sha256};
use std::{collections::{BTreeMap, BTreeSet}, fs::{File, OpenOptions}, io::Write, path::{Path, PathBuf}, sync::atomic::{AtomicU64, Ordering}};

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "op", rename_all = "snake_case")]
pub enum TransactionOperation {
    Set { key: String, value: String },
    Delete { key: String },
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "op", rename_all = "snake_case")]
enum Record {
    Snapshot { data: BTreeMap<String, String>, tables: BTreeMap<String, Table> },
    Transaction { operations: Vec<TransactionOperation> },
    Set { key: String, value: String },
    Delete { key: String },
    CreateTable { name: String, columns: Vec<String> },
    InsertRow { table: String, id: u64, row: Value },
    DeleteRow { table: String, id: u64 },
    CreateIndex { table: String, column: String },
    UpdateRow { table: String, id: u64, row: Value },
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct LogEntry { record: Record, checksum: String }
impl LogEntry {
 fn new(record: &Record) -> Result<Self, DbError> {
  let checksum = format!("{:x}", Sha256::digest(serde_json::to_vec(record)?));
  Ok(Self { record: record.clone(), checksum })
 }
 fn verify(self, line: usize) -> Result<Record, DbError> {
  let expected = format!("{:x}", Sha256::digest(serde_json::to_vec(&self.record)?));
  if self.checksum != expected { return Err(DbError::Invalid(format!("Corrupt database log at line {line}: SHA-256 checksum mismatch"))); }
  Ok(self.record)
 }
}
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Table {
    pub columns: Vec<String>,
    pub rows: BTreeMap<u64, Value>,
    #[serde(default)]
    indexes: BTreeMap<String, BTreeMap<String, BTreeSet<u64>>>,
    next_id: u64,
}

#[derive(Debug)]
pub enum DbError { Io(std::io::Error), Json(serde_json::Error), Invalid(String) }
impl std::fmt::Display for DbError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self { Self::Io(e) => write!(f, "I/O error: {e}"), Self::Json(e) => write!(f, "data format error: {e}"), Self::Invalid(e) => write!(f, "{e}") }
    }
}
impl std::error::Error for DbError {}
impl From<std::io::Error> for DbError { fn from(e: std::io::Error) -> Self { Self::Io(e) } }
impl From<serde_json::Error> for DbError { fn from(e: serde_json::Error) -> Self { Self::Json(e) } }

/// Single-process database with an append-only persistent operation log.
#[derive(Debug, Clone, Serialize)]
pub struct DatabaseStats {
    pub key_count: usize,
    pub table_count: usize,
    pub row_count: usize,
    pub storage_bytes: u64,
}

pub struct Database {
    path: PathBuf,
    data: BTreeMap<String, String>,
    tables: BTreeMap<String, Table>,
}

impl Database {
    pub fn open(path: impl AsRef<Path>) -> Result<Self, DbError> {
        let path = path.as_ref().to_path_buf();
        if let Some(parent) = path.parent() { if !parent.as_os_str().is_empty() { std::fs::create_dir_all(parent)?; } }
        if !path.exists() { File::create(&path)?; }
        // A process can stop while the final append is being written. Only an
        // unterminated tail is recoverable; complete malformed records remain errors.
        let contents = std::fs::read(&path)?;
        let valid_len = if contents.last() == Some(&10) {
            contents.len()
        } else {
            contents.iter().rposition(|byte| *byte == 10).map(|index| index + 1).unwrap_or(0)
        };
        if valid_len != contents.len() {
            let file = OpenOptions::new().write(true).open(&path)?;
            file.set_len(valid_len as u64)?;
            file.sync_all()?;
        }
        let text = std::str::from_utf8(&contents[..valid_len])
            .map_err(|error| DbError::Invalid(format!("Database log is not valid UTF-8: {error}")))?;
        let mut db = Self { path, data: BTreeMap::new(), tables: BTreeMap::new() };
        for (index, line) in text.lines().enumerate() {
            if line.trim().is_empty() {
                return Err(DbError::Invalid(format!("Corrupt database log at line {}: blank record", index + 1)));
            }
            let value: Value = serde_json::from_str(line).map_err(|error| DbError::Invalid(format!("Corrupt database log at line {}: {error}", index + 1)))?;
            let record = if value.get("record").is_some() || value.get("checksum").is_some() {
                let entry: LogEntry = serde_json::from_value(value).map_err(|error| DbError::Invalid(format!("Corrupt database log at line {}: invalid checksummed entry: {error}", index + 1)))?;
                entry.verify(index + 1)?
            } else {
                serde_json::from_value::<Record>(value).map_err(|error| DbError::Invalid(format!("Corrupt database log at line {}: {error}", index + 1)))?
            };
            db.apply(record);
        }
        Ok(db)
    }

    /// Copy the fully flushed database log to a separate backup file.
    pub fn backup_to(&self, destination: impl AsRef<Path>) -> Result<(), DbError> {
        let destination = destination.as_ref();
        if destination == self.path {
            return Err(DbError::Invalid("Backup destination must differ from the active database path".into()));
        }
        if let Some(parent) = destination.parent() {
            if !parent.as_os_str().is_empty() { std::fs::create_dir_all(parent)?; }
        }
        std::fs::copy(&self.path, destination)?;
        File::open(destination)?.sync_all()?;
        Ok(())
    }

    /// Validate a backup and restore it to the requested database path.
    /// The validated copy is staged beside the destination before replacement.
    pub fn restore_from(backup: impl AsRef<Path>, destination: impl AsRef<Path>) -> Result<(), DbError> {
        let backup = backup.as_ref();
        let destination = destination.as_ref();
        if backup == destination {
            return Err(DbError::Invalid("Backup source and database destination must differ".into()));
        }
        // Backups must be complete snapshots; unlike live startup recovery,
        // restore must never silently discard an incomplete final record.
        let backup_bytes = std::fs::read(backup)?;
        if !backup_bytes.is_empty() && backup_bytes.last() != Some(&10) {
            return Err(DbError::Invalid("Backup is incomplete: final log record is not newline-terminated".into()));
        }
        // Refuse to overwrite a database with an invalid backup.
        let _validated = Database::open(backup)?;
        if let Some(parent) = destination.parent() {
            if !parent.as_os_str().is_empty() { std::fs::create_dir_all(parent)?; }
        }
        // Use an exclusive, process-unique staging file so concurrent restore
        // attempts cannot overwrite each other's temporary data.
        static NEXT_TEMP_ID: AtomicU64 = AtomicU64::new(1);
        let parent = destination.parent().filter(|p| !p.as_os_str().is_empty()).unwrap_or_else(|| Path::new("."));
        let (temp, mut staged_file) = loop {
            let id = NEXT_TEMP_ID.fetch_add(1, Ordering::Relaxed);
            let candidate = parent.join(format!(
                ".sdb-restore-{}-{id}.tmp",
                std::process::id()
            ));
            match OpenOptions::new().write(true).read(true).create_new(true).open(&candidate) {
                Ok(file) => break (candidate, file),
                Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => continue,
                Err(error) => return Err(error.into()),
            }
        };
        let stage_result = (|| -> Result<(), DbError> {
            let mut source = File::open(backup)?;
            std::io::copy(&mut source, &mut staged_file)?;
            staged_file.sync_all()?;
            drop(staged_file);
            // Validate the staged bytes as well before replacing the destination.
            let _staged = Database::open(&temp)?;
            std::fs::rename(&temp, destination)?;
            // Persist the directory entry update where the platform supports it.
            File::open(parent)?.sync_all()?;
            Ok(())
        })();
        if stage_result.is_err() {
            let _ = std::fs::remove_file(&temp);
        }
        stage_result
    }

    fn apply(&mut self, record: Record) {
        match record {
            Record::Snapshot { data, tables } => { self.data = data; self.tables = tables; }
            Record::Transaction { operations } => {
                for operation in operations {
                    match operation {
                        TransactionOperation::Set { key, value } => { self.data.insert(key, value); }
                        TransactionOperation::Delete { key } => { self.data.remove(&key); }
                    }
                }
            }
            Record::Set { key, value } => { self.data.insert(key, value); }
            Record::Delete { key } => { self.data.remove(&key); }
            Record::CreateTable { name, columns } => {
                self.tables.entry(name).or_insert(Table { columns, rows: BTreeMap::new(), indexes: BTreeMap::new(), next_id: 1 });
            }
            Record::InsertRow { table, id, row } => {
                if let Some(t) = self.tables.get_mut(&table) {
                    for (column, buckets) in t.indexes.iter_mut() {
                        if let Some(value) = row.get(column) {
                            if let Ok(key) = serde_json::to_string(value) { buckets.entry(key).or_default().insert(id); }
                        }
                    }
                    t.rows.insert(id, row); t.next_id = t.next_id.max(id.saturating_add(1));
                }
            }
            Record::DeleteRow { table, id } => { if let Some(t) = self.tables.get_mut(&table) {
                if let Some(old) = t.rows.remove(&id) {
                    for (column, buckets) in t.indexes.iter_mut() {
                        if let Some(value) = old.get(column) { if let Ok(key) = serde_json::to_string(value) {
                            if let Some(ids) = buckets.get_mut(&key) { ids.remove(&id); if ids.is_empty() { buckets.remove(&key); } }
                        }}
                    }
                }
            }}
            Record::CreateIndex { table, column } => { if let Some(t) = self.tables.get_mut(&table) {
                if !t.indexes.contains_key(&column) {
                    let mut buckets: BTreeMap<String, BTreeSet<u64>> = BTreeMap::new();
                    for (id, row) in &t.rows { if let Some(value) = row.get(&column) {
                        if let Ok(key) = serde_json::to_string(value) { buckets.entry(key).or_default().insert(*id); }
                    }}
                    t.indexes.insert(column, buckets);
                }
            }}
            Record::UpdateRow { table, id, row } => { if let Some(t) = self.tables.get_mut(&table) {
                if let Some(old) = t.rows.get(&id).cloned() {
                    for (column, buckets) in t.indexes.iter_mut() {
                        if let Some(value) = old.get(column) { if let Ok(key) = serde_json::to_string(value) {
                            if let Some(ids) = buckets.get_mut(&key) { ids.remove(&id); if ids.is_empty() { buckets.remove(&key); } }
                        }}
                        if let Some(value) = row.get(column) { if let Ok(key) = serde_json::to_string(value) { buckets.entry(key).or_default().insert(id); } }
                    }
                    t.rows.insert(id, row);
                }
            }}
        }
    }

    fn append(&mut self, record: Record) -> Result<(), DbError> {
        let mut file = OpenOptions::new().append(true).open(&self.path)?;
        let entry = LogEntry::new(&record)?;
        serde_json::to_writer(&mut file, &entry)?;
        file.write_all(b"\n")?;
        file.sync_data()?;
        self.apply(record);
        Ok(())
    }

    /// Apply a batch of key/value mutations as one checksummed log record.
    /// Recovery replays the entire batch or none of it.
    pub fn transaction(&mut self, operations: Vec<TransactionOperation>) -> Result<(), DbError> {
        if operations.is_empty() { return Err(DbError::Invalid("Transaction must contain at least one operation".into())); }
        if operations.len() > 1000 { return Err(DbError::Invalid("Transaction cannot contain more than 1000 operations".into())); }
        self.append(Record::Transaction { operations })
    }

    pub fn set(&mut self, key: impl Into<String>, value: impl Into<String>) -> Result<(), DbError> {
        self.append(Record::Set { key: key.into(), value: value.into() })
    }
    pub fn get(&self, key: &str) -> Option<&str> { self.data.get(key).map(String::as_str) }
    pub fn delete(&mut self, key: impl Into<String>) -> Result<bool, DbError> {
        let key = key.into();
        if !self.data.contains_key(&key) { return Ok(false); }
        self.append(Record::Delete { key })?;
        Ok(true)
    }
    pub fn list(&self) -> impl Iterator<Item = (&str, &str)> {
        self.data.iter().map(|(k, v)| (k.as_str(), v.as_str()))
    }

    pub fn create_table(&mut self, name: impl Into<String>, columns: Vec<String>) -> Result<(), DbError> {
        let name = name.into();
        if name.trim().is_empty() || columns.is_empty() { return Err(DbError::Invalid("Table name and at least one column are required".into())); }
        if self.tables.contains_key(&name) { return Err(DbError::Invalid(format!("Table already exists: {name}"))); }
        let mut unique = std::collections::BTreeSet::new();
        for c in &columns {
            if c.trim().is_empty() || !unique.insert(c) { return Err(DbError::Invalid("Column names must be non-empty and unique".into())); }
        }
        self.append(Record::CreateTable { name, columns })
    }

    /// Create a persistent equality index for an existing table column.
    pub fn create_index(&mut self, table: &str, column: &str) -> Result<(), DbError> {
        let t = self.tables.get(table).ok_or_else(|| DbError::Invalid(format!("Unknown table: {table}")))?;
        if !t.columns.iter().any(|c| c == column) {
            return Err(DbError::Invalid(format!("Unknown column '{column}' in table '{table}'")));
        }
        if t.indexes.contains_key(column) {
            return Err(DbError::Invalid(format!("Index already exists on {table}.{column}")));
        }
        self.append(Record::CreateIndex { table: table.to_owned(), column: column.to_owned() })
    }

    /// Return row IDs matching an indexed column value, in ascending ID order.
    pub fn lookup_index(&self, table: &str, column: &str, value: &Value) -> Result<Vec<u64>, DbError> {
        let t = self.tables.get(table).ok_or_else(|| DbError::Invalid(format!("Unknown table: {table}")))?;
        let index = t.indexes.get(column).ok_or_else(|| DbError::Invalid(format!("No index on {table}.{column}")))?;
        let key = serde_json::to_string(value)?;
        Ok(index.get(&key).map(|ids| ids.iter().copied().collect()).unwrap_or_default())
    }

    /// Rewrite the operation log as one checksummed snapshot of current state.
    /// The replacement is staged and synced before an atomic rename.
    pub fn compact(&mut self) -> Result<(), DbError> {
        static NEXT_COMPACT_ID: AtomicU64 = AtomicU64::new(1);
        let parent = self.path.parent().filter(|p| !p.as_os_str().is_empty()).unwrap_or_else(|| Path::new("."));
        let (temp, mut file) = loop {
            let id = NEXT_COMPACT_ID.fetch_add(1, Ordering::Relaxed);
            let candidate = parent.join(format!(".sdb-compact-{}-{id}.tmp", std::process::id()));
            match OpenOptions::new().write(true).create_new(true).open(&candidate) {
                Ok(file) => break (candidate, file),
                Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => continue,
                Err(error) => return Err(error.into()),
            }
        };
        let result = (|| -> Result<(), DbError> {
            let record = Record::Snapshot { data: self.data.clone(), tables: self.tables.clone() };
            let entry = LogEntry::new(&record)?;
            serde_json::to_writer(&mut file, &entry)?;
            file.write_all(b"\\n")?;
            file.sync_all()?;
            drop(file);
            // Validate the exact staged file before replacing the active log.
            let _validated = Database::open(&temp)?;
            std::fs::rename(&temp, &self.path)?;
            File::open(parent)?.sync_all()?;
            Ok(())
        })();
        if result.is_err() { let _ = std::fs::remove_file(&temp); }
        result
    }

    /// Return logical record counts and the current on-disk log size.
    pub fn stats(&self) -> Result<DatabaseStats, DbError> {
        let row_count = self.tables.values().map(|table| table.rows.len()).sum();
        let storage_bytes = std::fs::metadata(&self.path)?.len();
        Ok(DatabaseStats { key_count: self.data.len(), table_count: self.tables.len(), row_count, storage_bytes })
    }

    pub fn table_names(&self) -> impl Iterator<Item = &str> { self.tables.keys().map(String::as_str) }
    pub fn table(&self, name: &str) -> Option<&Table> { self.tables.get(name) }

    pub fn insert(&mut self, table: &str, row: Value) -> Result<u64, DbError> {
        let t = self.tables.get(table).ok_or_else(|| DbError::Invalid(format!("Unknown table: {table}")))?;
        let object = row.as_object().ok_or_else(|| DbError::Invalid("A row must be a JSON object".into()))?;
        for key in object.keys() {
            if !t.columns.contains(key) { return Err(DbError::Invalid(format!("Unknown column '{key}' in table '{table}'"))); }
        }
        for column in &t.columns {
            if !object.contains_key(column) { return Err(DbError::Invalid(format!("Missing column '{column}'"))); }
        }
        let id = t.next_id;
        self.append(Record::InsertRow { table: table.to_string(), id, row })?;
        Ok(id)
    }

    pub fn update_row(&mut self, table: &str, id: u64, changes: Value) -> Result<bool, DbError> {
        let t = self.tables.get(table).ok_or_else(|| DbError::Invalid(format!("Unknown table: {table}")))?;
        let current = match t.rows.get(&id) { Some(row) => row, None => return Ok(false) };
        let patch = changes.as_object().ok_or_else(|| DbError::Invalid("Update data must be a JSON object".into()))?;
        let mut updated = current.clone();
        let object = updated.as_object_mut().ok_or_else(|| DbError::Invalid("Stored row is not an object".into()))?;
        for (key, value) in patch {
            if !t.columns.contains(key) { return Err(DbError::Invalid(format!("Unknown column '{key}' in table '{table}'"))); }
            object.insert(key.clone(), value.clone());
        }
        self.append(Record::UpdateRow { table: table.to_string(), id, row: updated })?;
        Ok(true)
    }

    /// Execute the initial SDBQL subset. Statements end with an optional semicolon.
    /// Supported: SELECT * FROM table; INSERT INTO table JSON {...};
    /// UPDATE table SET JSON {...} WHERE id = N; DELETE FROM table WHERE id = N.
    pub fn execute(&mut self, statement: &str) -> Result<String, DbError> {
        let q = statement.trim().trim_end_matches(';').trim();
        let upper = q.to_ascii_uppercase();
        if upper.starts_with("SELECT * FROM ") {
            let rest = q[14..].trim();
            let (table, filter) = if let Some(position) = rest.to_ascii_uppercase().find(" WHERE ") {
                (&rest[..position], Some(rest[position + 7..].trim()))
            } else { (rest, None) };
            let t = self.tables.get(table).ok_or_else(|| DbError::Invalid(format!("Unknown table: {table}")))?;
            let ids: Vec<u64> = if let Some(filter) = filter {
                let (column, raw_value) = filter.split_once('=')
                    .ok_or_else(|| DbError::Invalid("Use: SELECT * FROM table WHERE column = JSON_VALUE".into()))?;
                let column = column.trim();
                if !t.columns.iter().any(|c| c == column) {
                    return Err(DbError::Invalid(format!("Unknown column '{column}' in table '{table}'")));
                }
                let value: Value = serde_json::from_str(raw_value.trim())
                    .map_err(|_| DbError::Invalid("WHERE value must be valid JSON (for example: 21 or \"name\")".into()))?;
                if let Some(index) = t.indexes.get(column) {
                    let key = serde_json::to_string(&value)?;
                    index.get(&key).map(|set| set.iter().copied().collect()).unwrap_or_default()
                } else {
                    t.rows.iter().filter_map(|(id, row)| (row.get(column) == Some(&value)).then_some(*id)).collect()
                }
            } else { t.rows.keys().copied().collect() };
            let rows: Vec<Value> = ids.into_iter().filter_map(|id| t.rows.get(&id).map(|row| {
                let mut value = row.clone();
                if let Some(obj) = value.as_object_mut() { obj.insert("_id".into(), Value::from(id)); }
                value
            })).collect();
            return Ok(serde_json::to_string_pretty(&rows)?);
        }
        if upper.starts_with("INSERT INTO ") {
            let rest = &q[12..];
            let (table, json) = rest.split_once(" JSON ").or_else(|| rest.split_once(" json "))
                .ok_or_else(|| DbError::Invalid("Use: INSERT INTO table JSON {\"column\":value}".into()))?;
            let row: Value = serde_json::from_str(json.trim())?;
            let id = self.insert(table.trim(), row)?;
            return Ok(format!("Inserted row id {id}"));
        }
        if upper.starts_with("UPDATE ") {
            let rest = &q[7..];
            let (table, tail) = rest.split_once(" SET JSON ").or_else(|| rest.split_once(" set json "))
                .ok_or_else(|| DbError::Invalid("Use: UPDATE table SET JSON {\"column\":value} WHERE id = N".into()))?;
            let (json, where_part) = tail.rsplit_once(" WHERE id = ")
                .or_else(|| tail.rsplit_once(" where id = "))
                .ok_or_else(|| DbError::Invalid("UPDATE requires WHERE id = N".into()))?;
            let changes: Value = serde_json::from_str(json.trim())?;
            let id: u64 = where_part.trim().parse().map_err(|_| DbError::Invalid("Invalid row id".into()))?;
            return Ok(if self.update_row(table.trim(), id, changes)? { "Row updated".into() } else { "Row not found".into() });
        }
        if upper.starts_with("DELETE FROM ") {
            let rest = &q[12..];
            let (table, id_text) = rest.split_once(" WHERE id = ")
                .or_else(|| rest.split_once(" where id = "))
                .ok_or_else(|| DbError::Invalid("DELETE requires WHERE id = N".into()))?;
            let id: u64 = id_text.trim().parse().map_err(|_| DbError::Invalid("Invalid row id".into()))?;
            return Ok(if self.delete_row(table.trim(), id)? { "Row deleted".into() } else { "Row not found".into() });
        }
        Err(DbError::Invalid("Unsupported SDBQL statement. Supported: SELECT * FROM, INSERT INTO ... JSON, UPDATE ... SET JSON ... WHERE id, DELETE FROM ... WHERE id".into()))
    }

    pub fn delete_row(&mut self, table: &str, id: u64) -> Result<bool, DbError> {
        let t = self.tables.get(table).ok_or_else(|| DbError::Invalid(format!("Unknown table: {table}")))?;
        if !t.rows.contains_key(&id) { return Ok(false); }
        self.append(Record::DeleteRow { table: table.to_string(), id })?;
        Ok(true)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn select_where_uses_equality_index_and_returns_matching_rows() {
        let dir = tempfile::tempdir().unwrap();
        let mut db = Database::open(dir.path().join("select-index.sdb")).unwrap();
        db.create_table("users", vec!["name".into(), "age".into()]).unwrap();
        db.insert("users", serde_json::json!({"name":"A","age":20})).unwrap();
        db.insert("users", serde_json::json!({"name":"B","age":21})).unwrap();
        db.create_index("users", "age").unwrap();
        let result: Value = serde_json::from_str(&db.execute("SELECT * FROM users WHERE age = 21").unwrap()).unwrap();
        assert_eq!(result.as_array().unwrap().len(), 1);
        assert_eq!(result[0]["name"], "B");
        assert_eq!(result[0]["_id"], 2);
        let fallback: Value = serde_json::from_str(&db.execute("SELECT * FROM users WHERE name = \"A\"").unwrap()).unwrap();
        assert_eq!(fallback.as_array().unwrap().len(), 1);
        assert_eq!(fallback[0]["age"], 20);
    }

    #[test]
    fn persistent_index_tracks_insert_update_delete_and_replay() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("index.sdb");
        {
            let mut db = Database::open(&path).unwrap();
            db.create_table("users", vec!["name".into(), "age".into()]).unwrap();
            db.insert("users", serde_json::json!({"name":"A","age":20})).unwrap();
            db.insert("users", serde_json::json!({"name":"B","age":20})).unwrap();
            db.create_index("users", "age").unwrap();
            assert_eq!(db.lookup_index("users", "age", &Value::from(20)).unwrap(), vec![1,2]);
            db.update_row("users", 1, serde_json::json!({"age":21})).unwrap();
            assert_eq!(db.lookup_index("users", "age", &Value::from(20)).unwrap(), vec![2]);
            assert_eq!(db.lookup_index("users", "age", &Value::from(21)).unwrap(), vec![1]);
            db.delete_row("users", 2).unwrap();
        }
        let db = Database::open(&path).unwrap();
        assert_eq!(db.lookup_index("users", "age", &Value::from(20)).unwrap(), Vec::<u64>::new());
        assert_eq!(db.lookup_index("users", "age", &Value::from(21)).unwrap(), vec![1]);
    }

    #[test]
    fn reports_database_statistics() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("stats.sdb");
        let mut db = Database::open(&path).unwrap();
        db.set("one", "1").unwrap();
        db.create_table("users", vec!["name".into()]).unwrap();
        db.insert("users", serde_json::json!({"name":"Sandeep"})).unwrap();
        let stats = db.stats().unwrap();
        assert_eq!(stats.key_count, 1);
        assert_eq!(stats.table_count, 1);
        assert_eq!(stats.row_count, 1);
        assert!(stats.storage_bytes > 0);
    }

    #[test]
    fn persists_and_replays_values() {
        let dir = tempfile::tempdir().unwrap(); let path = dir.path().join("test.sdb");
        { let mut db = Database::open(&path).unwrap(); db.set("name", "Sandeep").unwrap(); db.set("city", "Vemulawada").unwrap(); }
        let db = Database::open(&path).unwrap();
        assert_eq!(db.get("name"), Some("Sandeep")); assert_eq!(db.get("city"), Some("Vemulawada"));
    }
    #[test]
    fn tables_and_rows_survive_restart() {
        let dir = tempfile::tempdir().unwrap(); let path = dir.path().join("tables.sdb");
        { let mut db = Database::open(&path).unwrap(); db.create_table("users", vec!["name".into(), "age".into()]).unwrap();
          let id = db.insert("users", serde_json::json!({"name":"Sandeep","age":21})).unwrap(); assert_eq!(id, 1); }
        let db = Database::open(&path).unwrap(); let table = db.table("users").unwrap();
        assert_eq!(table.rows.get(&1).unwrap()["name"], "Sandeep");
    }
    #[test]
    fn rejects_invalid_rows_and_duplicate_tables() {
        let dir = tempfile::tempdir().unwrap(); let mut db = Database::open(dir.path().join("test.sdb")).unwrap();
        db.create_table("users", vec!["name".into()]).unwrap();
        assert!(db.create_table("users", vec!["name".into()]).is_err());
        assert!(db.insert("users", serde_json::json!({"wrong":"x"})).is_err());
    }
    #[test]
    fn key_value_transaction_commits_as_one_replayable_record() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("transaction.sdb");
        {
            let mut db = Database::open(&path).unwrap();
            db.set("old", "before").unwrap();
            db.transaction(vec![
                TransactionOperation::Set { key: "old".into(), value: "after".into() },
                TransactionOperation::Set { key: "new".into(), value: "created".into() },
                TransactionOperation::Delete { key: "remove".into() },
            ]).unwrap();
            assert_eq!(db.get("old"), Some("after"));
            assert_eq!(db.get("new"), Some("created"));
        }
        let db = Database::open(&path).unwrap();
        assert_eq!(db.get("old"), Some("after"));
        assert_eq!(db.get("new"), Some("created"));
    }

    #[test]
    fn rejects_empty_or_oversized_transactions() {
        let dir = tempfile::tempdir().unwrap();
        let mut db = Database::open(dir.path().join("transaction-limits.sdb")).unwrap();
        assert!(db.transaction(vec![]).is_err());
        let ops = (0..1001).map(|i| TransactionOperation::Set { key: format!("k{i}"), value: "v".into() }).collect();
        assert!(db.transaction(ops).is_err());
    }

    #[test]
    fn deletes_values() {
        let dir = tempfile::tempdir().unwrap(); let path = dir.path().join("test.sdb");
        let mut db = Database::open(&path).unwrap(); db.set("temporary", "value").unwrap();
        assert!(db.delete("temporary").unwrap()); assert!(!db.delete("temporary").unwrap());
        drop(db); assert_eq!(Database::open(path).unwrap().get("temporary"), None);
    }
    #[test]
    fn sdbql_select_insert_update_delete() {
        let dir = tempfile::tempdir().unwrap();
        let mut db = Database::open(dir.path().join("query.sdb")).unwrap();
        db.create_table("users", vec!["name".into(), "age".into()]).unwrap();
        assert_eq!(db.execute(r#"INSERT INTO users JSON {"name":"Sandeep","age":21}"#).unwrap(), "Inserted row id 1");
        let selected = db.execute("SELECT * FROM users;").unwrap();
        assert!(selected.contains("Sandeep"));
        assert_eq!(db.execute(r#"UPDATE users SET JSON {"age":22} WHERE id = 1"#).unwrap(), "Row updated");
        assert_eq!(db.table("users").unwrap().rows[&1]["age"], 22);
        assert_eq!(db.execute("DELETE FROM users WHERE id = 1").unwrap(), "Row deleted");
        assert!(db.table("users").unwrap().rows.is_empty());
    }

    #[test]
    fn recovers_an_unterminated_final_append() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("recover.sdb");
        {
            let mut db = Database::open(&path).unwrap();
            db.set("stable", "yes").unwrap();
        }
        let valid_len = std::fs::metadata(&path).unwrap().len();
        use std::io::Write;
        OpenOptions::new().append(true).open(&path).unwrap()
            .write_all(br#"{"op":"set","key":"broken","value":"partial""#).unwrap();
        let db = Database::open(&path).unwrap();
        assert_eq!(db.get("stable"), Some("yes"));
        assert_eq!(db.get("broken"), None);
        assert_eq!(std::fs::metadata(&path).unwrap().len(), valid_len);
    }

    #[test]
    fn refuses_corrupt_log_with_line_number() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("corrupt.sdb");
        std::fs::write(&path, "{\"op\":\"set\",\"key\":\"ok\",\"value\":\"yes\"}\nnot-json\n").unwrap();
        let error = Database::open(&path).err().unwrap().to_string();
        assert!(error.contains("line 2"), "unexpected error: {error}");
        assert!(error.contains("Corrupt database log"), "unexpected error: {error}");
    }

    #[test]
    fn refuses_blank_log_records() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("blank.sdb");
        std::fs::write(&path, "\n").unwrap();
        assert!(Database::open(&path).is_err());
    }

    #[test]
    fn backup_and_restore_preserve_database_state() {
        let dir = tempfile::tempdir().unwrap();
        let original = dir.path().join("original.sdb");
        let backup = dir.path().join("backup.sdb");
        let restored = dir.path().join("restored.sdb");
        {
            let mut db = Database::open(&original).unwrap();
            db.set("owner", "Sandeep").unwrap();
            db.create_table("users", vec!["name".into()]).unwrap();
            db.insert("users", serde_json::json!({"name":"Sandeep"})).unwrap();
            db.backup_to(&backup).unwrap();
        }
        Database::restore_from(&backup, &restored).unwrap();
        let db = Database::open(&restored).unwrap();
        assert_eq!(db.get("owner"), Some("Sandeep"));
        assert_eq!(db.table("users").unwrap().rows[&1]["name"], "Sandeep");
    }

    #[test]
    fn restore_rejects_corrupt_backup_without_overwriting_destination() {
        let dir = tempfile::tempdir().unwrap();
        let backup = dir.path().join("bad.sdb");
        let destination = dir.path().join("live.sdb");
        std::fs::write(&backup, "not-json\\n").unwrap();
        std::fs::write(&destination, "").unwrap();
        assert!(Database::restore_from(&backup, &destination).is_err());
        assert_eq!(std::fs::read_to_string(&destination).unwrap(), "");
    }

    #[test]
    fn checksummed_records_detect_tampering() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("checksummed.sdb");
        let mut db = Database::open(&path).unwrap();
        db.set("account", "original").unwrap();
        drop(db);
        let contents = std::fs::read_to_string(&path).unwrap();
        std::fs::write(&path, contents.replace("original", "modified")).unwrap();
        let error = Database::open(&path).err().unwrap().to_string();
        assert!(error.contains("SHA-256 checksum mismatch"), "unexpected error: {error}");
    }

    #[test]
    fn replays_legacy_unchecksummed_records() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("legacy.sdb");
        std::fs::write(&path, "{\"op\":\"set\",\"key\":\"legacy\",\"value\":\"works\"}\n").unwrap();
        let db = Database::open(&path).unwrap();
        assert_eq!(db.get("legacy"), Some("works"));
    }

    #[test]
    fn compaction_preserves_state_and_reduces_log_size() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("compact.sdb");
        {
            let mut db = Database::open(&path).unwrap();
            db.set("owner", "Sandeep").unwrap();
            db.set("temporary", "old").unwrap();
            db.delete("temporary").unwrap();
            db.create_table("users", vec!["name".into(), "age".into()]).unwrap();
            db.insert("users", serde_json::json!({"name":"A","age":20})).unwrap();
            db.insert("users", serde_json::json!({"name":"B","age":21})).unwrap();
            db.create_index("users", "age").unwrap();
            db.update_row("users", 1, serde_json::json!({"age":22})).unwrap();
            db.delete_row("users", 2).unwrap();
            let before = db.stats().unwrap().storage_bytes;
            db.compact().unwrap();
            let after = db.stats().unwrap().storage_bytes;
            assert!(after < before, "compaction should reduce log size: before={before}, after={after}");
        }
        let mut db = Database::open(&path).unwrap();
        assert_eq!(db.get("owner"), Some("Sandeep"));
        assert_eq!(db.get("temporary"), None);
        assert_eq!(db.lookup_index("users", "age", &Value::from(22)).unwrap(), vec![1]);
        assert_eq!(db.insert("users", serde_json::json!({"name":"C","age":23})).unwrap(), 3);
    }

}

pub mod server;
