use rusqlite::{params, Connection, OptionalExtension, Result as SqlResult};
use std::path::Path;

pub mod import;
pub mod provider;

#[derive(Debug, Clone)]
pub struct Chat {
    pub id: i64,
    pub title: String,
    pub workspace: String,
    pub thread: Option<String>,
    pub archive: bool,
}

#[derive(Debug, Clone)]
pub struct Message {
    pub role: String,
    pub content: String,
}

pub struct Store(Connection);

impl Store {
    pub fn open(path: impl AsRef<Path>) -> SqlResult<Self> {
        let conn = Connection::open(path)?;
        conn.execute_batch(
            "PRAGMA foreign_keys=ON; PRAGMA journal_mode=WAL;
             CREATE TABLE IF NOT EXISTS chats(
                id INTEGER PRIMARY KEY, title TEXT NOT NULL, workspace TEXT NOT NULL,
                thread TEXT, updated INTEGER NOT NULL DEFAULT(unixepoch()));
             CREATE TABLE IF NOT EXISTS messages(
                id INTEGER PRIMARY KEY, chat_id INTEGER NOT NULL REFERENCES chats(id) ON DELETE CASCADE,
                role TEXT NOT NULL CHECK(role IN ('user','assistant','note')),
                content TEXT NOT NULL, created INTEGER NOT NULL DEFAULT(unixepoch()));
             CREATE INDEX IF NOT EXISTS messages_chat ON messages(chat_id,id);
             CREATE TABLE IF NOT EXISTS archive_imports(
                chat_id INTEGER PRIMARY KEY REFERENCES chats(id) ON DELETE CASCADE,
                account TEXT NOT NULL, source_id TEXT NOT NULL, UNIQUE(account,source_id));
             CREATE VIRTUAL TABLE IF NOT EXISTS message_fts USING fts5(content, content='messages', content_rowid='id');
             CREATE TRIGGER IF NOT EXISTS messages_ai AFTER INSERT ON messages BEGIN
                INSERT INTO message_fts(rowid,content) VALUES(new.id,new.content); END;
             CREATE TRIGGER IF NOT EXISTS messages_ad AFTER DELETE ON messages BEGIN
                INSERT INTO message_fts(message_fts,rowid,content) VALUES('delete',old.id,old.content); END;
             CREATE TABLE IF NOT EXISTS settings(key TEXT PRIMARY KEY,value TEXT NOT NULL);
             CREATE TABLE IF NOT EXISTS projects(path TEXT PRIMARY KEY);
             INSERT OR IGNORE INTO projects(path) SELECT DISTINCT workspace FROM chats WHERE workspace<>'';
             PRAGMA user_version=2;"
        )?;
        Ok(Self(conn))
    }

    pub fn new_chat(&self, workspace: &str) -> SqlResult<i64> {
        self.add_project(workspace)?;
        self.0.execute(
            "INSERT INTO chats(title,workspace) VALUES('Новый чат',?1)",
            [workspace],
        )?;
        Ok(self.0.last_insert_rowid())
    }

    pub fn add_project(&self, path: &str) -> SqlResult<()> {
        self.0
            .execute("INSERT OR IGNORE INTO projects(path) VALUES(?1)", [path])?;
        Ok(())
    }

    pub fn projects(&self) -> SqlResult<Vec<String>> {
        let mut stmt = self
            .0
            .prepare("SELECT path FROM projects ORDER BY path COLLATE NOCASE")?;
        let rows = stmt.query_map([], |r| r.get(0))?;
        rows.collect()
    }

    pub fn setting(&self, key: &str) -> SqlResult<Option<String>> {
        self.0
            .query_row("SELECT value FROM settings WHERE key=?1", [key], |r| {
                r.get(0)
            })
            .optional()
    }

    pub fn set_setting(&self, key: &str, value: &str) -> SqlResult<()> {
        self.0.execute("INSERT INTO settings(key,value) VALUES(?1,?2) ON CONFLICT(key) DO UPDATE SET value=excluded.value",params![key,value])?;
        Ok(())
    }

    pub fn rename_chat(&self, id: i64, title: &str) -> SqlResult<bool> {
        let title = title.trim();
        if title.is_empty() {
            return Ok(false);
        }
        Ok(self.0.execute(
            "UPDATE chats SET title=?2 WHERE id=?1",
            params![id, title.chars().take(160).collect::<String>()],
        )? == 1)
    }

    pub fn export_markdown(&self, id: i64) -> SqlResult<String> {
        let title: String = self
            .0
            .query_row("SELECT title FROM chats WHERE id=?1", [id], |r| r.get(0))?;
        let mut output = format!("# {}\n\n", title.replace(['\r', '\n'], " "));
        for msg in self.messages(id)? {
            let role = match msg.role.as_str() {
                "user" => "Пользователь",
                "assistant" => "Ассистент",
                _ => "Система",
            };
            output.push_str(&format!("## {role}\n\n{}\n\n", msg.content));
        }
        Ok(output)
    }

    pub fn chats(&self, query: &str) -> SqlResult<Vec<Chat>> {
        let query = query.trim();
        let escaped = format!(
            "%{}%",
            query
                .replace('\\', "\\\\")
                .replace('%', "\\%")
                .replace('_', "\\_")
        );
        let mut statement = self.0.prepare(
            "SELECT id,title,workspace,thread,EXISTS(SELECT 1 FROM archive_imports a WHERE a.chat_id=chats.id) FROM chats
             WHERE ?1='' OR title LIKE ?2 ESCAPE '\\' OR id IN
             (SELECT chat_id FROM messages WHERE content LIKE ?2 ESCAPE '\\')
             ORDER BY updated DESC,id DESC",
        )?;
        let rows = statement.query_map(params![query, escaped], |r| {
            Ok(Chat {
                id: r.get(0)?,
                title: r.get(1)?,
                workspace: r.get(2)?,
                thread: r.get(3)?,
                archive: r.get(4)?,
            })
        })?;
        rows.collect()
    }

    pub fn messages(&self, id: i64) -> SqlResult<Vec<Message>> {
        let mut statement = self
            .0
            .prepare("SELECT role,content FROM messages WHERE chat_id=?1 ORDER BY id")?;
        let rows = statement.query_map([id], |r| {
            Ok(Message {
                role: r.get(0)?,
                content: r.get(1)?,
            })
        })?;
        rows.collect()
    }

    pub fn add_message(&mut self, id: i64, role: &str, content: &str) -> SqlResult<()> {
        let tx = self.0.transaction()?;
        tx.execute(
            "INSERT INTO messages(chat_id,role,content) VALUES(?1,?2,?3)",
            params![id, role, content],
        )?;
        if role == "user" {
            let title: String = content
                .split_whitespace()
                .collect::<Vec<_>>()
                .join(" ")
                .chars()
                .take(64)
                .collect();
            tx.execute("UPDATE chats SET title=CASE WHEN title='Новый чат' THEN ?2 ELSE title END,updated=unixepoch() WHERE id=?1", params![id,title])?;
        } else {
            tx.execute("UPDATE chats SET updated=unixepoch() WHERE id=?1", [id])?;
        }
        tx.commit()
    }

    pub fn set_thread(&self, id: i64, thread: &str) -> SqlResult<()> {
        self.0.execute(
            "UPDATE chats SET thread=?2 WHERE id=?1",
            params![id, thread],
        )?;
        Ok(())
    }

    pub fn delete_chat(&self, id: i64) -> SqlResult<()> {
        self.0.execute("DELETE FROM chats WHERE id=?1", [id])?;
        Ok(())
    }

    pub fn import_archive(&mut self, json: &str, account: &str) -> Result<usize, String> {
        if account.trim().is_empty() {
            return Err("Specify an account label".into());
        }
        let chats = import::parse(json)?;
        let tx = self.0.transaction().map_err(|e| e.to_string())?;
        let mut imported = 0;
        for chat in chats {
            let exists: bool = tx.query_row("SELECT EXISTS(SELECT 1 FROM archive_imports WHERE account=?1 AND source_id=?2)",params![account.trim(),chat.source_id],|r|r.get(0)).map_err(|e|e.to_string())?;
            if exists {
                continue;
            }
            tx.execute(
                "INSERT INTO chats(title,workspace) VALUES(?1,'')",
                [format!("{} · {}", account.trim(), chat.title)],
            )
            .map_err(|e| e.to_string())?;
            let id = tx.last_insert_rowid();
            tx.execute(
                "INSERT INTO archive_imports(chat_id,account,source_id) VALUES(?1,?2,?3)",
                params![id, account.trim(), chat.source_id],
            )
            .map_err(|e| e.to_string())?;
            for message in chat.messages {
                tx.execute(
                    "INSERT INTO messages(chat_id,role,content) VALUES(?1,?2,?3)",
                    params![id, message.role, message.content],
                )
                .map_err(|e| e.to_string())?;
            }
            imported += 1;
        }
        tx.commit().map_err(|e| e.to_string())?;
        Ok(imported)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn local_history_search_and_delete() {
        let mut s = Store::open(":memory:").unwrap();
        let id = s.new_chat("test").unwrap();
        s.add_message(id, "user", "Привет Rust").unwrap();
        s.add_message(id, "assistant", "100% result").unwrap();
        assert_eq!(s.chats("Rust").unwrap()[0].id, id);
        assert_eq!(s.chats("100%").unwrap().len(), 1);
        assert!(s.chats("100_").unwrap().is_empty());
        assert_eq!(s.messages(id).unwrap().len(), 2);
        s.set_thread(id, "abc").unwrap();
        assert_eq!(s.chats("").unwrap()[0].thread.as_deref(), Some("abc"));
        s.delete_chat(id).unwrap();
        assert!(s.messages(id).unwrap().is_empty());
        assert!(s.chats("").unwrap().is_empty());
    }
    #[test]
    fn invalid_role_and_chat_rejected() {
        let mut s = Store::open(":memory:").unwrap();
        let id = s.new_chat("test").unwrap();
        assert!(s.add_message(id, "invalid", "x").is_err());
        assert!(s.add_message(999, "user", "x").is_err());
    }

    #[test]
    fn projects_settings_rename_and_export() {
        let mut s = Store::open(":memory:").unwrap();
        s.add_project("empty").unwrap();
        let id = s.new_chat("work").unwrap();
        assert_eq!(s.projects().unwrap(), vec!["empty", "work"]);
        s.set_setting("theme", "light").unwrap();
        s.set_setting("theme", "dark").unwrap();
        assert_eq!(s.setting("theme").unwrap().as_deref(), Some("dark"));
        assert!(s.rename_chat(id, "My project").unwrap());
        assert!(!s.rename_chat(id, " ").unwrap());
        s.add_message(id, "user", "Hello").unwrap();
        s.add_message(id, "assistant", "**Done**").unwrap();
        let md = s.export_markdown(id).unwrap();
        assert!(md.starts_with("# My project"));
        assert!(md.contains("**Done**"));
        s.delete_chat(id).unwrap();
        assert_eq!(s.projects().unwrap().len(), 2);
    }
}
