use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::{collections::BTreeMap, fs::{File, OpenOptions}, io::{BufRead, BufReader, Write}, path::{Path, PathBuf}};

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "op", rename_all = "snake_case")]
enum Record {
    Set { key: String, value: String },
    Delete { key: String },
    CreateTable { name: String, columns: Vec<String> },
    InsertRow { table: String, id: u64, row: Value },
    DeleteRow { table: String, id: u64 },
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Table {
    pub columns: Vec<String>,
    pub rows: BTreeMap<u64, Value>,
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
        let file = File::open(&path)?;
        let mut db = Self { path, data: BTreeMap::new(), tables: BTreeMap::new() };
        for line in BufReader::new(file).lines() {
            let line = line?;
            if let Ok(record) = serde_json::from_str::<Record>(&line) { db.apply(record); }
        }
        Ok(db)
    }

    fn apply(&mut self, record: Record) {
        match record {
            Record::Set { key, value } => { self.data.insert(key, value); }
            Record::Delete { key } => { self.data.remove(&key); }
            Record::CreateTable { name, columns } => {
                self.tables.entry(name).or_insert(Table { columns, rows: BTreeMap::new(), next_id: 1 });
            }
            Record::InsertRow { table, id, row } => {
                if let Some(t) = self.tables.get_mut(&table) { t.rows.insert(id, row); t.next_id = t.next_id.max(id.saturating_add(1)); }
            }
            Record::DeleteRow { table, id } => { if let Some(t) = self.tables.get_mut(&table) { t.rows.remove(&id); } }
        }
    }

    fn append(&mut self, record: Record) -> Result<(), DbError> {
        let mut file = OpenOptions::new().append(true).open(&self.path)?;
        serde_json::to_writer(&mut file, &record)?;
        file.write_all(b"\n")?;
        file.sync_data()?;
        self.apply(record);
        Ok(())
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
    fn deletes_values() {
        let dir = tempfile::tempdir().unwrap(); let path = dir.path().join("test.sdb");
        let mut db = Database::open(&path).unwrap(); db.set("temporary", "value").unwrap();
        assert!(db.delete("temporary").unwrap()); assert!(!db.delete("temporary").unwrap());
        drop(db); assert_eq!(Database::open(path).unwrap().get("temporary"), None);
    }
}
