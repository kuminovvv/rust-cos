use rusqlite::{params, Connection, OptionalExtension, Result as SqlResult};
use std::path::Path;

pub mod app_server;
pub mod attachments;
pub mod import;
pub mod mcp;
pub mod models;
pub mod provider;
pub mod subscription;

#[derive(Debug, Clone)]
pub struct Chat {
    pub id: i64,
    pub title: String,
    pub workspace: String,
    pub thread: Option<String>,
    pub archive: bool,
    pub plan_account: Option<String>,
    pub stream_account: Option<String>,
}

#[derive(Debug, Clone)]
pub struct Message {
    pub role: String,
    pub content: String,
    pub attachments: Vec<attachments::AttachmentInfo>,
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
             CREATE TABLE IF NOT EXISTS attachments(
                id INTEGER PRIMARY KEY, message_id INTEGER NOT NULL REFERENCES messages(id) ON DELETE CASCADE,
                name TEXT NOT NULL, kind TEXT NOT NULL CHECK(kind IN ('text','png','jpeg')), data BLOB NOT NULL);
             CREATE INDEX IF NOT EXISTS attachments_message ON attachments(message_id,id);
             CREATE TABLE IF NOT EXISTS plan_chats(
                chat_id INTEGER PRIMARY KEY REFERENCES chats(id) ON DELETE CASCADE,
                account_id TEXT NOT NULL);
             CREATE TABLE IF NOT EXISTS stream_chats(
                chat_id INTEGER PRIMARY KEY REFERENCES chats(id) ON DELETE CASCADE,
                account_id TEXT NOT NULL);
             PRAGMA user_version=5;"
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

    pub fn new_plan_chat(&mut self, account_id: &str) -> SqlResult<i64> {
        if account_id.trim().is_empty() {
            return Err(rusqlite::Error::InvalidParameterName("account_id".into()));
        }
        let tx = self.0.transaction()?;
        tx.execute(
            "INSERT INTO chats(title,workspace) VALUES('Новый чат','')",
            [],
        )?;
        let id = tx.last_insert_rowid();
        tx.execute(
            "INSERT INTO plan_chats(chat_id,account_id) VALUES(?1,?2)",
            params![id, account_id],
        )?;
        tx.commit()?;
        Ok(id)
    }

    pub fn add_project(&self, path: &str) -> SqlResult<()> {
        self.0
            .execute("INSERT OR IGNORE INTO projects(path) VALUES(?1)", [path])?;
        Ok(())
    }

    pub fn new_stream_chat(&mut self, account: &str) -> SqlResult<i64> {
        if account.len() != 64 || !account.bytes().all(|b| b.is_ascii_hexdigit()) {
            return Err(rusqlite::Error::InvalidParameterName(
                "stream_account".into(),
            ));
        }
        let tx = self.0.transaction()?;
        tx.execute(
            "INSERT INTO chats(title,workspace) VALUES('Новый чат','')",
            [],
        )?;
        let id = tx.last_insert_rowid();
        tx.execute(
            "INSERT INTO stream_chats(chat_id,account_id) VALUES(?1,?2)",
            params![id, account],
        )?;
        tx.commit()?;
        Ok(id)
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
            for attachment in msg.attachments {
                output.push_str(&format!(
                    "Вложение: {} ({} байт)\n\n",
                    attachment.name.replace(['\r', '\n'], " "),
                    attachment.bytes
                ));
            }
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
            "SELECT id,title,workspace,thread,EXISTS(SELECT 1 FROM archive_imports a WHERE a.chat_id=chats.id),(SELECT account_id FROM plan_chats p WHERE p.chat_id=chats.id),(SELECT account_id FROM stream_chats s WHERE s.chat_id=chats.id) FROM chats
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
                plan_account: r.get(5)?,
                stream_account: r.get(6)?,
            })
        })?;
        rows.collect()
    }

    pub fn messages(&self, id: i64) -> SqlResult<Vec<Message>> {
        let mut attachments_by_message =
            std::collections::HashMap::<i64, Vec<attachments::AttachmentInfo>>::new();
        let mut attached = self.0.prepare(
            "SELECT a.message_id,a.name,length(a.data),a.id FROM attachments a JOIN messages m ON m.id=a.message_id WHERE m.chat_id=?1 ORDER BY a.id"
        )?;
        for row in attached.query_map([id], |r| {
            Ok((
                r.get::<_, i64>(0)?,
                attachments::AttachmentInfo {
                    id: Some(r.get(3)?),
                    name: r.get(1)?,
                    bytes: r.get(2)?,
                },
            ))
        })? {
            let (message_id, info) = row?;
            attachments_by_message
                .entry(message_id)
                .or_default()
                .push(info);
        }
        let mut statement = self
            .0
            .prepare("SELECT role,content,id FROM messages WHERE chat_id=?1 ORDER BY id")?;
        let rows = statement.query_map([id], |r| {
            Ok(Message {
                role: r.get(0)?,
                content: r.get(1)?,
                attachments: attachments_by_message
                    .remove(&r.get::<_, i64>(2)?)
                    .unwrap_or_default(),
            })
        })?;
        rows.collect()
    }

    pub fn attachment(&self, chat: i64, id: i64) -> Result<attachments::Attachment, String> {
        let row: Option<(String, Vec<u8>)> = self.0.query_row(
            "SELECT a.name,a.data FROM attachments a JOIN messages m ON m.id=a.message_id WHERE a.id=?1 AND m.chat_id=?2 AND length(a.data) BETWEEN 1 AND 8388608",
            params![id, chat],
            |r| Ok((r.get(0)?, r.get(1)?)),
        ).optional().map_err(|e| e.to_string())?;
        let (name, bytes) = row.ok_or("Вложение не найдено в этом чате")?;
        attachments::Attachment::from_bytes(name, bytes)
    }

    pub fn add_message(&mut self, id: i64, role: &str, content: &str) -> SqlResult<()> {
        self.add_message_with_attachments(id, role, content, &[])
    }

    pub fn add_message_with_attachments(
        &mut self,
        id: i64,
        role: &str,
        content: &str,
        attachments: &[attachments::Attachment],
    ) -> SqlResult<()> {
        if attachments.len() > attachments::MAX_ATTACHMENTS
            || (!attachments.is_empty() && role != "user")
        {
            return Err(rusqlite::Error::InvalidParameterName("attachments".into()));
        }
        let tx = self.0.transaction()?;
        tx.execute(
            "INSERT INTO messages(chat_id,role,content) VALUES(?1,?2,?3)",
            params![id, role, content],
        )?;
        let message_id = tx.last_insert_rowid();
        for attachment in attachments {
            tx.execute(
                "INSERT INTO attachments(message_id,name,kind,data) VALUES(?1,?2,?3,?4)",
                params![
                    message_id,
                    attachment.name,
                    attachment.kind.key(),
                    attachment.bytes
                ],
            )?;
        }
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
    fn stream_chat_is_distinct_and_persistent() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("history.sqlite");
        let account = "a".repeat(64);
        let mut store = Store::open(&path).unwrap();
        let legacy = store.new_chat("project").unwrap();
        let stream = store.new_stream_chat(&account).unwrap();
        assert!(store.new_stream_chat("wrong").is_err());
        store.add_message(stream, "user", "test").unwrap();
        drop(store);
        let store = Store::open(&path).unwrap();
        let chats = store.chats("").unwrap();
        let chat = chats.iter().find(|c| c.id == stream).unwrap();
        assert_eq!(chat.stream_account.as_deref(), Some(account.as_str()));
        assert!(chat.plan_account.is_none() && chat.workspace.is_empty());
        assert!(chats
            .iter()
            .find(|c| c.id == legacy)
            .unwrap()
            .stream_account
            .is_none());
        assert_eq!(store.messages(stream).unwrap()[0].content, "test");
        assert_eq!(store.projects().unwrap(), vec!["project"]);
    }
    #[test]
    fn plan_chat_account_binding_survives_restart() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("history.sqlite");
        let mut store = Store::open(&path).unwrap();
        let codex = store.new_chat("project").unwrap();
        let first = store.new_plan_chat("oaiapp_test_a").unwrap();
        let second = store.new_plan_chat("oaiapp_test_b").unwrap();
        store.add_message(first, "user", "private A").unwrap();
        store.add_message(second, "user", "private B").unwrap();
        drop(store);
        let store = Store::open(&path).unwrap();
        let chats = store.chats("").unwrap();
        assert!(chats
            .iter()
            .find(|c| c.id == codex)
            .unwrap()
            .plan_account
            .is_none());
        assert_eq!(
            chats
                .iter()
                .find(|c| c.id == first)
                .unwrap()
                .plan_account
                .as_deref(),
            Some("oaiapp_test_a")
        );
        assert_eq!(
            chats
                .iter()
                .find(|c| c.id == second)
                .unwrap()
                .plan_account
                .as_deref(),
            Some("oaiapp_test_b")
        );
        assert_eq!(store.messages(first).unwrap()[0].content, "private A");
        assert_eq!(store.messages(second).unwrap()[0].content, "private B");
        assert_eq!(store.projects().unwrap(), vec!["project"]);
        store.delete_chat(first).unwrap();
        let count: i64 = store
            .0
            .query_row(
                "SELECT count(*) FROM plan_chats WHERE chat_id=?1",
                [first],
                |r| r.get(0),
            )
            .unwrap();
        assert_eq!(count, 0);
    }
    #[test]
    fn attachment_snapshot_persists_and_cascades() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("notes.txt");
        std::fs::write(&path, "snapshot").unwrap();
        let snapshot = attachments::Attachment::load(&path).unwrap();
        let db = dir.path().join("test.sqlite");
        let mut store = Store::open(&db).unwrap();
        let id = store.new_chat("test").unwrap();
        store
            .add_message_with_attachments(id, "user", "read", &[snapshot])
            .unwrap();
        std::fs::write(&path, "changed").unwrap();
        drop(store);
        let store = Store::open(&db).unwrap();
        assert_eq!(
            store.messages(id).unwrap()[0].attachments[0].name,
            "notes.txt"
        );
        let data: Vec<u8> = store
            .0
            .query_row("SELECT data FROM attachments", [], |r| r.get(0))
            .unwrap();
        assert_eq!(data, b"snapshot");
        let attachment_id = store.messages(id).unwrap()[0].attachments[0].id.unwrap();
        let restored = store.attachment(id, attachment_id).unwrap();
        let another = store.new_chat("another").unwrap();
        assert!(store.attachment(another, attachment_id).is_err());
        assert_eq!(restored.bytes(), b"snapshot");
        let output = dir.path().join("restored.txt");
        restored.save_copy(&output).unwrap();
        assert_eq!(std::fs::read(&output).unwrap(), b"snapshot");
        assert!(restored.save_copy(&path).is_err());
        assert_eq!(std::fs::read(&path).unwrap(), b"changed");
        assert!(store.export_markdown(id).unwrap().contains("notes.txt"));
        store.delete_chat(id).unwrap();
        let count: i64 = store
            .0
            .query_row("SELECT count(*) FROM attachments", [], |r| r.get(0))
            .unwrap();
        assert_eq!(count, 0);
    }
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
