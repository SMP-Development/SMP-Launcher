//! Favorites and settings in SQLite. The schema matches the old Tk launcher,
//! so its database opens without data migration.

use crate::i18n::trf;
use rusqlite::{params, Connection, OptionalExtension};
use std::path::Path;

pub struct Store(Connection);

#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
pub struct Favorite {
    pub address: String,
    pub name: String,
}

const SCHEMA: &str = "
    CREATE TABLE IF NOT EXISTS favorites (address TEXT PRIMARY KEY, name TEXT NOT NULL);
    CREATE TABLE IF NOT EXISTS settings (key TEXT PRIMARY KEY, value TEXT NOT NULL);
";

fn err(e: rusqlite::Error) -> String {
    trf!("Ошибка базы настроек: {e}", "Settings database error: {e}")
}

impl Store {
    pub fn open(path: &Path) -> Result<Self, String> {
        if let Some(dir) = path.parent() {
            std::fs::create_dir_all(dir).map_err(|e| trf!("Не удалось создать {}: {e}", "Could not create {}: {e}", dir.display()))?;
        }
        Self::init(Connection::open(path).map_err(err)?)
    }

    /// In-memory database: the mock and tests leave nothing on disk.
    pub fn memory() -> Result<Self, String> {
        Self::init(Connection::open_in_memory().map_err(err)?)
    }

    fn init(db: Connection) -> Result<Self, String> {
        db.execute_batch(SCHEMA).map_err(err)?;
        Ok(Store(db))
    }

    pub fn setting(&self, key: &str) -> Option<String> {
        self.0
            .query_row("SELECT value FROM settings WHERE key=?", [key], |r| r.get(0))
            .optional()
            .ok()
            .flatten()
    }

    pub fn save(&self, key: &str, value: &str) -> Result<(), String> {
        self.0
            .execute("INSERT OR REPLACE INTO settings VALUES (?,?)", params![key, value])
            .map(drop)
            .map_err(err)
    }

    pub fn favorites(&self) -> Result<Vec<Favorite>, String> {
        let mut q = self
            .0
            .prepare("SELECT address,name FROM favorites ORDER BY name COLLATE NOCASE")
            .map_err(err)?;
        let rows = q
            .query_map([], |r| Ok(Favorite { address: r.get(0)?, name: r.get(1)? }))
            .map_err(err)?;
        rows.collect::<Result<_, _>>().map_err(err)
    }

    pub fn add_favorite(&self, address: &str, name: &str) -> Result<(), String> {
        self.0
            .execute("INSERT OR IGNORE INTO favorites VALUES (?,?)", params![address, name])
            .map(drop)
            .map_err(err)
    }

    pub fn remove_favorite(&self, address: &str) -> Result<(), String> {
        self.0
            .execute("DELETE FROM favorites WHERE address=?", [address])
            .map(drop)
            .map_err(err)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn favorites_and_settings() {
        let s = Store::memory().unwrap();
        assert_eq!(s.setting("nickname"), None);
        s.save("nickname", "Игрок").unwrap();
        s.save("nickname", "Тони").unwrap();
        assert_eq!(s.setting("nickname").as_deref(), Some("Тони"));
        s.add_favorite("10.0.0.2:7777", "b-сервер").unwrap();
        s.add_favorite("10.0.0.1:7777", "A-сервер").unwrap();
        s.add_favorite("10.0.0.1:7777", "дубль").unwrap();
        let names: Vec<_> = s.favorites().unwrap().into_iter().map(|f| f.name).collect();
        assert_eq!(names, ["A-сервер", "b-сервер"]);
        s.remove_favorite("10.0.0.1:7777").unwrap();
        assert_eq!(s.favorites().unwrap().len(), 1);
    }
}
