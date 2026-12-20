use serde::{Deserialize, Serialize};
use std::{collections::BTreeMap, fs::{File, OpenOptions}, io::{BufRead, BufReader, Write}, path::{Path, PathBuf}};

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "op", rename_all = "snake_case")]
enum Record { Set { key: String, value: String }, Delete { key: String } }

#[derive(Debug)]
pub enum DbError { Io(std::io::Error), Json(serde_json::Error) }
impl std::fmt::Display for DbError {
 fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result { match self { Self::Io(e) => write!(f, "I/O error: {e}"), Self::Json(e) => write!(f, "data format error: {e}") } }
}
impl std::error::Error for DbError {}
impl From<std::io::Error> for DbError { fn from(e: std::io::Error) -> Self { Self::Io(e) } }
impl From<serde_json::Error> for DbError { fn from(e: serde_json::Error) -> Self { Self::Json(e) } }

/// A single-process persistent key-value database.
pub struct Database { path: PathBuf, data: BTreeMap<String, String> }
impl Database {
 /// Opens a database and replays its log. Creates the file if needed.
 pub fn open(path: impl AsRef<Path>) -> Result<Self, DbError> {
  let path = path.as_ref().to_path_buf();
  if let Some(parent) = path.parent() { if !parent.as_os_str().is_empty() { std::fs::create_dir_all(parent)?; } }
  if !path.exists() { File::create(&path)?; }
  let file = File::open(&path)?; let mut data = BTreeMap::new();
  for line in BufReader::new(file).lines() { let line = line?; if let Ok(record) = serde_json::from_str::<Record>(&line) { Self::apply(&mut data, record); } }
  Ok(Self { path, data })
 }
 fn apply(data: &mut BTreeMap<String, String>, record: Record) { match record { Record::Set { key, value } => { data.insert(key, value); }, Record::Delete { key } => { data.remove(&key); } } }
 fn append(&mut self, record: Record) -> Result<(), DbError> {
  let mut file = OpenOptions::new().append(true).open(&self.path)?; serde_json::to_writer(&mut file, &record)?; file.write_all(b"\n")?; file.sync_data()?; Self::apply(&mut self.data, record); Ok(())
 }
 pub fn set(&mut self, key: impl Into<String>, value: impl Into<String>) -> Result<(), DbError> { self.append(Record::Set { key: key.into(), value: value.into() }) }
 pub fn get(&self, key: &str) -> Option<&str> { self.data.get(key).map(String::as_str) }
 pub fn delete(&mut self, key: impl Into<String>) -> Result<bool, DbError> { let key = key.into(); let existed = self.data.contains_key(&key); if existed { self.append(Record::Delete { key })?; } Ok(existed) }
 pub fn list(&self) -> impl Iterator<Item = (&str, &str)> { self.data.iter().map(|(k, v)| (k.as_str(), v.as_str())) }
}

#[cfg(test)]
mod tests {
 use super::*;
 #[test] fn persists_and_replays_values() { let dir = tempfile::tempdir().unwrap(); let path = dir.path().join("test.sdb"); { let mut db = Database::open(&path).unwrap(); db.set("name", "Sandeep").unwrap(); db.set("city", "Vemulawada").unwrap(); } let db = Database::open(&path).unwrap(); assert_eq!(db.get("name"), Some("Sandeep")); assert_eq!(db.get("city"), Some("Vemulawada")); }
 #[test] fn deletes_values() { let dir = tempfile::tempdir().unwrap(); let path = dir.path().join("test.sdb"); let mut db = Database::open(&path).unwrap(); db.set("temporary", "value").unwrap(); assert!(db.delete("temporary").unwrap()); assert!(!db.delete("temporary").unwrap()); assert_eq!(db.get("temporary"), None); drop(db); assert_eq!(Database::open(path).unwrap().get("temporary"), None); }
}
