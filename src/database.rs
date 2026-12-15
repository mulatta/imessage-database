use std::fmt;
use std::path::Path;

use rusqlite::{Connection, OpenFlags, Params, params};

use crate::message::{AppleTime, MessageId, RawMessage};

#[derive(Debug)]
pub struct Database {
    connection: Connection,
}

#[derive(Debug)]
pub enum OpenError {
    NotChatDb,
    Sqlite(rusqlite::Error),
}

impl fmt::Display for OpenError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            OpenError::NotChatDb => f.write_str("database has no message table"),
            OpenError::Sqlite(error) => write!(f, "sqlite: {error}"),
        }
    }
}

impl std::error::Error for OpenError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            OpenError::Sqlite(error) => Some(error),
            OpenError::NotChatDb => None,
        }
    }
}

impl Database {
    pub fn open(path: &Path) -> Result<Database, OpenError> {
        let connection = Connection::open_with_flags(
            path,
            OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NO_MUTEX,
        )
        .map_err(OpenError::Sqlite)?;
        connection
            .pragma_update(None, "query_only", true)
            .map_err(OpenError::Sqlite)?;
        let has_message: bool = connection
            .query_row(
                "SELECT EXISTS (SELECT 1 FROM sqlite_master WHERE type = 'table' AND name = 'message')",
                [],
                |row| row.get(0),
            )
            .map_err(OpenError::Sqlite)?;
        if !has_message {
            return Err(OpenError::NotChatDb);
        }
        Ok(Database { connection })
    }

    pub fn messages_after(
        &self,
        after: MessageId,
        limit: u32,
    ) -> rusqlite::Result<Vec<RawMessage>> {
        self.messages(
            "WHERE ROWID > ?1 ORDER BY ROWID LIMIT ?2",
            params![after.0, limit],
        )
    }

    pub fn messages_changed_since(&self, since: AppleTime) -> rusqlite::Result<Vec<RawMessage>> {
        self.messages(
            "WHERE date >= ?1 OR date_delivered >= ?1 OR date_read >= ?1
                OR date_edited >= ?1 OR date_retracted >= ?1
             ORDER BY ROWID",
            params![since.nanos()],
        )
    }

    fn messages(&self, filter: &str, params: impl Params) -> rusqlite::Result<Vec<RawMessage>> {
        let mut statement = self.connection.prepare_cached(&format!(
            "SELECT ROWID, guid, text, attributedBody, handle_id, service, date,
                    date_read, date_delivered, date_edited, date_retracted,
                    is_from_me, item_type, group_action_type,
                    associated_message_guid, associated_message_type,
                    associated_message_emoji, thread_originator_guid,
                    thread_originator_part, reply_to_guid, balloon_bundle_id,
                    payload_data, message_summary_info, part_count,
                    cache_has_attachments
             FROM message
             {filter}"
        ))?;
        let rows = statement.query_map(params, |row| {
            Ok(RawMessage {
                rowid: row.get(0)?,
                guid: row.get(1)?,
                text: row.get(2)?,
                attributed_body: row.get(3)?,
                handle_id: row.get(4)?,
                service: row.get(5)?,
                date: row.get(6)?,
                date_read: row.get(7)?,
                date_delivered: row.get(8)?,
                date_edited: row.get(9)?,
                date_retracted: row.get(10)?,
                is_from_me: row.get(11)?,
                item_type: row.get(12)?,
                group_action_type: row.get(13)?,
                associated_message_guid: row.get(14)?,
                associated_message_type: row.get(15)?,
                associated_message_emoji: row.get(16)?,
                thread_originator_guid: row.get(17)?,
                thread_originator_part: row.get(18)?,
                reply_to_guid: row.get(19)?,
                balloon_bundle_id: row.get(20)?,
                payload_data: row.get(21)?,
                message_summary_info: row.get(22)?,
                part_count: row.get(23)?,
                cache_has_attachments: row.get(24)?,
            })
        })?;
        rows.collect()
    }
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;

    use tempfile::TempDir;

    use super::*;

    struct Fixture {
        _dir: TempDir,
        path: PathBuf,
        connection: Connection,
    }

    fn chat_db() -> Fixture {
        let dir = TempDir::new().unwrap();
        let path = dir.path().join("chat.db");
        let connection = Connection::open(&path).unwrap();
        connection
            .execute_batch(
                "CREATE TABLE message (
                     ROWID INTEGER PRIMARY KEY AUTOINCREMENT,
                     guid TEXT UNIQUE NOT NULL,
                     text TEXT,
                     attributedBody BLOB,
                     handle_id INTEGER DEFAULT 0,
                     service TEXT,
                     date INTEGER,
                     date_read INTEGER,
                     date_delivered INTEGER,
                     date_edited INTEGER DEFAULT 0,
                     date_retracted INTEGER DEFAULT 0,
                     is_from_me INTEGER DEFAULT 0,
                     item_type INTEGER DEFAULT 0,
                     group_action_type INTEGER DEFAULT 0,
                     associated_message_guid TEXT DEFAULT NULL,
                     associated_message_type INTEGER DEFAULT 0,
                     associated_message_emoji TEXT DEFAULT NULL,
                     thread_originator_guid TEXT DEFAULT NULL,
                     thread_originator_part TEXT DEFAULT NULL,
                     reply_to_guid TEXT DEFAULT NULL,
                     balloon_bundle_id TEXT DEFAULT NULL,
                     payload_data BLOB,
                     message_summary_info BLOB DEFAULT NULL,
                     part_count INTEGER DEFAULT 0,
                     cache_has_attachments INTEGER DEFAULT 0
                 );",
            )
            .unwrap();
        Fixture {
            _dir: dir,
            path,
            connection,
        }
    }

    fn sparse(rowid: i64) -> RawMessage {
        RawMessage {
            rowid,
            guid: format!("GUID-{rowid}"),
            text: None,
            attributed_body: None,
            handle_id: 0,
            service: None,
            date: None,
            date_read: None,
            date_delivered: None,
            date_edited: None,
            date_retracted: None,
            is_from_me: 0,
            item_type: 0,
            group_action_type: 0,
            associated_message_guid: None,
            associated_message_type: 0,
            associated_message_emoji: None,
            thread_originator_guid: None,
            thread_originator_part: None,
            reply_to_guid: None,
            balloon_bundle_id: None,
            payload_data: None,
            message_summary_info: None,
            part_count: None,
            cache_has_attachments: 0,
        }
    }

    fn full(rowid: i64) -> RawMessage {
        RawMessage {
            rowid,
            guid: format!("GUID-{rowid}"),
            text: Some(format!("text {rowid}")),
            attributed_body: Some(vec![0x04, 0x0b, rowid as u8]),
            handle_id: 3,
            service: Some("iMessage".to_owned()),
            date: Some(700_000_000_000_000_000 + rowid),
            date_read: Some(700_000_000_000_000_100),
            date_delivered: Some(700_000_000_000_000_050),
            date_edited: Some(700_000_000_000_000_200),
            date_retracted: Some(700_000_000_000_000_300),
            is_from_me: 1,
            item_type: 1,
            group_action_type: 2,
            associated_message_guid: Some("p:0/TARGET".to_owned()),
            associated_message_type: 2000,
            associated_message_emoji: Some("+".to_owned()),
            thread_originator_guid: Some("ROOT".to_owned()),
            thread_originator_part: Some("0:0:5".to_owned()),
            reply_to_guid: Some("REPLY".to_owned()),
            balloon_bundle_id: Some("com.example.app".to_owned()),
            payload_data: Some(vec![1, 2, 3]),
            message_summary_info: Some(vec![4, 5, 6]),
            part_count: Some(2),
            cache_has_attachments: 1,
        }
    }

    fn insert(connection: &Connection, raw: &RawMessage) {
        connection
            .execute(
                "INSERT INTO message (
                     ROWID, guid, text, attributedBody, handle_id, service, date,
                     date_read, date_delivered, date_edited, date_retracted,
                     is_from_me, item_type, group_action_type,
                     associated_message_guid, associated_message_type,
                     associated_message_emoji, thread_originator_guid,
                     thread_originator_part, reply_to_guid, balloon_bundle_id,
                     payload_data, message_summary_info, part_count,
                     cache_has_attachments
                 ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13,
                           ?14, ?15, ?16, ?17, ?18, ?19, ?20, ?21, ?22, ?23, ?24, ?25)",
                params![
                    raw.rowid,
                    raw.guid,
                    raw.text,
                    raw.attributed_body,
                    raw.handle_id,
                    raw.service,
                    raw.date,
                    raw.date_read,
                    raw.date_delivered,
                    raw.date_edited,
                    raw.date_retracted,
                    raw.is_from_me,
                    raw.item_type,
                    raw.group_action_type,
                    raw.associated_message_guid,
                    raw.associated_message_type,
                    raw.associated_message_emoji,
                    raw.thread_originator_guid,
                    raw.thread_originator_part,
                    raw.reply_to_guid,
                    raw.balloon_bundle_id,
                    raw.payload_data,
                    raw.message_summary_info,
                    raw.part_count,
                    raw.cache_has_attachments,
                ],
            )
            .unwrap();
    }

    #[test]
    fn reads_rows_after_cursor_in_rowid_order_up_to_limit() {
        let fixture = chat_db();
        for rowid in [30, 10, 20, 50, 40] {
            insert(&fixture.connection, &sparse(rowid));
        }
        let database = Database::open(&fixture.path).unwrap();
        assert_eq!(
            database.messages_after(MessageId(10), 3).unwrap(),
            vec![sparse(20), sparse(30), sparse(40)]
        );
        assert_eq!(
            database.messages_after(MessageId(40), 10).unwrap(),
            vec![sparse(50)]
        );
        assert_eq!(database.messages_after(MessageId(50), 10).unwrap(), vec![]);
    }

    #[test]
    fn null_and_set_columns_round_trip() {
        let fixture = chat_db();
        insert(&fixture.connection, &sparse(1));
        insert(&fixture.connection, &full(2));
        let database = Database::open(&fixture.path).unwrap();
        assert_eq!(
            database.messages_after(MessageId(0), 10).unwrap(),
            vec![sparse(1), full(2)]
        );
    }

    #[test]
    fn reads_rows_with_any_date_at_or_after_since_in_rowid_order() {
        const SINCE: i64 = 700_000_000_000_000_000;
        let old = |rowid| RawMessage {
            date: Some(SINCE - 1),
            date_read: Some(SINCE - 1),
            date_delivered: Some(SINCE - 1),
            date_edited: Some(0),
            date_retracted: Some(0),
            ..sparse(rowid)
        };
        let sent = RawMessage {
            date: Some(SINCE),
            ..old(60)
        };
        let delivered = RawMessage {
            date_delivered: Some(SINCE + 1),
            ..old(20)
        };
        let read = RawMessage {
            date_read: Some(SINCE + 2),
            ..old(50)
        };
        let edited = RawMessage {
            date_edited: Some(SINCE + 3),
            ..old(10)
        };
        let retracted = RawMessage {
            date_retracted: Some(SINCE),
            ..old(40)
        };
        let fixture = chat_db();
        for raw in [
            &sent,
            &delivered,
            &old(30),
            &read,
            &edited,
            &sparse(70),
            &retracted,
        ] {
            insert(&fixture.connection, raw);
        }
        let database = Database::open(&fixture.path).unwrap();
        assert_eq!(
            database
                .messages_changed_since(AppleTime::from_nanos(SINCE).unwrap())
                .unwrap(),
            vec![edited, delivered, retracted, read, sent]
        );
        assert_eq!(
            database
                .messages_changed_since(AppleTime::from_nanos(SINCE + 4).unwrap())
                .unwrap(),
            vec![]
        );
    }

    #[test]
    fn sqlite_file_without_message_table_is_not_chat_db() {
        let dir = TempDir::new().unwrap();
        let path = dir.path().join("other.db");
        Connection::open(&path)
            .unwrap()
            .execute_batch("CREATE TABLE note (body TEXT);")
            .unwrap();
        assert!(matches!(Database::open(&path), Err(OpenError::NotChatDb)));
    }

    #[test]
    fn non_database_file_is_sqlite_error() {
        let dir = TempDir::new().unwrap();
        let path = dir.path().join("chat.db");
        std::fs::write(&path, vec![0x5a; 4096]).unwrap();
        assert!(matches!(Database::open(&path), Err(OpenError::Sqlite(_))));
        assert!(matches!(
            Database::open(&dir.path().join("missing.db")),
            Err(OpenError::Sqlite(_))
        ));
    }

    #[test]
    fn connection_cannot_write() {
        let fixture = chat_db();
        insert(&fixture.connection, &sparse(1));
        let database = Database::open(&fixture.path).unwrap();
        assert!(
            database
                .connection
                .execute("DELETE FROM message", [])
                .is_err()
        );
        assert_eq!(
            fixture
                .connection
                .query_row("SELECT count(*) FROM message", [], |row| row
                    .get::<_, i64>(0))
                .unwrap(),
            1
        );
    }
}
