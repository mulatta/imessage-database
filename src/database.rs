use std::fmt;
use std::path::{Path, PathBuf};

use rusqlite::{Connection, OpenFlags, OptionalExtension, Params, params};

use crate::message::{AppleTime, AttachmentId, ChatId, HandleId, MessageId, RawMessage};

#[derive(Debug)]
pub struct Database {
    connection: Connection,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RawChat {
    pub rowid: i64,
    pub guid: String,
    pub style: Option<i64>,
    pub chat_identifier: Option<String>,
    pub service_name: Option<String>,
    pub display_name: Option<String>,
    pub group_id: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RawHandle {
    pub rowid: i64,
    pub id: String,
    pub country: Option<String>,
    pub service: String,
    pub uncanonicalized_id: Option<String>,
    pub person_centric_id: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RawAttachment {
    pub rowid: i64,
    pub guid: String,
    pub filename: Option<String>,
    pub uti: Option<String>,
    pub mime_type: Option<String>,
    pub transfer_name: Option<String>,
    pub total_bytes: Option<i64>,
    pub transfer_state: Option<i64>,
    pub is_outgoing: Option<i64>,
    pub is_sticker: Option<i64>,
    pub hide_attachment: Option<i64>,
}

impl RawAttachment {
    pub fn path(&self, home: &Path) -> Option<PathBuf> {
        let filename = self.filename.as_deref()?;
        match filename.strip_prefix("~/") {
            Some(relative) => Some(home.join(relative)),
            None => Path::new(filename)
                .is_absolute()
                .then(|| PathBuf::from(filename)),
        }
    }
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

pub fn default_path(home: &Path) -> PathBuf {
    home.join("Library/Messages/chat.db")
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

    pub fn chats(&self) -> rusqlite::Result<Vec<RawChat>> {
        let mut statement = self.connection.prepare_cached(
            "SELECT ROWID, guid, style, chat_identifier, service_name, display_name, group_id
             FROM chat
             ORDER BY ROWID",
        )?;
        let rows = statement.query_map([], |row| {
            Ok(RawChat {
                rowid: row.get(0)?,
                guid: row.get(1)?,
                style: row.get(2)?,
                chat_identifier: row.get(3)?,
                service_name: row.get(4)?,
                display_name: row.get(5)?,
                group_id: row.get(6)?,
            })
        })?;
        rows.collect()
    }

    pub fn handles(&self) -> rusqlite::Result<Vec<RawHandle>> {
        let mut statement = self.connection.prepare_cached(
            "SELECT ROWID, id, country, service, uncanonicalized_id, person_centric_id
             FROM handle
             ORDER BY ROWID",
        )?;
        let rows = statement.query_map([], |row| {
            Ok(RawHandle {
                rowid: row.get(0)?,
                id: row.get(1)?,
                country: row.get(2)?,
                service: row.get(3)?,
                uncanonicalized_id: row.get(4)?,
                person_centric_id: row.get(5)?,
            })
        })?;
        rows.collect()
    }

    pub fn chat_handles(&self) -> rusqlite::Result<Vec<(ChatId, HandleId)>> {
        let mut statement = self.connection.prepare_cached(
            "SELECT chat_id, handle_id FROM chat_handle_join ORDER BY chat_id, handle_id",
        )?;
        let rows =
            statement.query_map([], |row| Ok((ChatId(row.get(0)?), HandleId(row.get(1)?))))?;
        rows.collect()
    }

    pub fn unlinked_message_ids(&self) -> rusqlite::Result<Vec<MessageId>> {
        let mut statement = self.connection.prepare_cached(
            "SELECT ROWID FROM message
             WHERE NOT EXISTS (
                 SELECT 1 FROM chat_message_join WHERE message_id = message.ROWID
             )
             ORDER BY ROWID",
        )?;
        let rows = statement.query_map([], |row| Ok(MessageId(row.get(0)?)))?;
        rows.collect()
    }

    pub fn attachments(&self, ids: &[AttachmentId]) -> rusqlite::Result<Vec<RawAttachment>> {
        let mut statement = self.connection.prepare_cached(
            "SELECT ROWID, guid, filename, uti, mime_type, transfer_name, total_bytes,
                    transfer_state, is_outgoing, is_sticker, hide_attachment
             FROM attachment
             WHERE ROWID = ?1",
        )?;
        let mut ids = ids.to_vec();
        ids.sort();
        ids.dedup();
        ids.into_iter()
            .filter_map(|id| {
                statement
                    .query_row([id.0], |row| {
                        Ok(RawAttachment {
                            rowid: row.get(0)?,
                            guid: row.get(1)?,
                            filename: row.get(2)?,
                            uti: row.get(3)?,
                            mime_type: row.get(4)?,
                            transfer_name: row.get(5)?,
                            total_bytes: row.get(6)?,
                            transfer_state: row.get(7)?,
                            is_outgoing: row.get(8)?,
                            is_sticker: row.get(9)?,
                            hide_attachment: row.get(10)?,
                        })
                    })
                    .optional()
                    .transpose()
            })
            .collect()
    }

    fn messages(&self, filter: &str, params: impl Params) -> rusqlite::Result<Vec<RawMessage>> {
        let mut chats = self.connection.prepare_cached(
            "SELECT chat_id FROM chat_message_join WHERE message_id = ?1 ORDER BY chat_id",
        )?;
        let mut attachments = self.connection.prepare_cached(
            "SELECT attachment_id FROM message_attachment_join
             WHERE message_id = ?1
             ORDER BY attachment_id",
        )?;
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
            let rowid = row.get(0)?;
            Ok(RawMessage {
                rowid,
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
                chat_ids: chats
                    .query_map([rowid], |chat| chat.get(0))?
                    .collect::<rusqlite::Result<_>>()?,
                attachment_ids: attachments
                    .query_map([rowid], |attachment| attachment.get(0))?
                    .collect::<rusqlite::Result<_>>()?,
            })
        })?;
        rows.collect()
    }
}

#[cfg(test)]
mod tests {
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
                 );
                 CREATE TABLE chat_message_join (
                     chat_id INTEGER,
                     message_id INTEGER,
                     PRIMARY KEY (chat_id, message_id)
                 );
                 CREATE TABLE chat (
                     ROWID INTEGER PRIMARY KEY AUTOINCREMENT,
                     guid TEXT UNIQUE NOT NULL,
                     style INTEGER,
                     chat_identifier TEXT,
                     service_name TEXT,
                     display_name TEXT,
                     group_id TEXT
                 );
                 CREATE TABLE handle (
                     ROWID INTEGER PRIMARY KEY AUTOINCREMENT UNIQUE,
                     id TEXT NOT NULL,
                     country TEXT,
                     service TEXT NOT NULL,
                     uncanonicalized_id TEXT,
                     person_centric_id TEXT
                 );
                 CREATE TABLE chat_handle_join (
                     chat_id INTEGER,
                     handle_id INTEGER,
                     UNIQUE (chat_id, handle_id)
                 );
                 CREATE TABLE message_attachment_join (
                     message_id INTEGER,
                     attachment_id INTEGER,
                     UNIQUE (message_id, attachment_id)
                 );
                 CREATE TABLE attachment (
                     ROWID INTEGER PRIMARY KEY AUTOINCREMENT,
                     guid TEXT UNIQUE NOT NULL,
                     filename TEXT,
                     uti TEXT,
                     mime_type TEXT,
                     transfer_state INTEGER DEFAULT 0,
                     is_outgoing INTEGER DEFAULT 0,
                     transfer_name TEXT,
                     total_bytes INTEGER DEFAULT 0,
                     is_sticker INTEGER DEFAULT 0,
                     hide_attachment INTEGER DEFAULT 0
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
            chat_ids: vec![],
            attachment_ids: vec![],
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
            chat_ids: vec![],
            attachment_ids: vec![],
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
        for chat_id in &raw.chat_ids {
            connection
                .execute(
                    "INSERT INTO chat_message_join (chat_id, message_id) VALUES (?1, ?2)",
                    params![chat_id, raw.rowid],
                )
                .unwrap();
        }
        for attachment_id in &raw.attachment_ids {
            connection
                .execute(
                    "INSERT INTO message_attachment_join (message_id, attachment_id) VALUES (?1, ?2)",
                    params![raw.rowid, attachment_id],
                )
                .unwrap();
        }
    }

    fn bare_attachment(rowid: i64) -> RawAttachment {
        RawAttachment {
            rowid,
            guid: format!("ATTACHMENT-{rowid}"),
            filename: None,
            uti: None,
            mime_type: None,
            transfer_name: None,
            total_bytes: None,
            transfer_state: None,
            is_outgoing: None,
            is_sticker: None,
            hide_attachment: None,
        }
    }

    fn full_attachment(rowid: i64) -> RawAttachment {
        RawAttachment {
            rowid,
            guid: format!("ATTACHMENT-{rowid}"),
            filename: Some(format!("~/Library/Messages/Attachments/{rowid}/photo.jpeg")),
            uti: Some("public.jpeg".to_owned()),
            mime_type: Some("image/jpeg".to_owned()),
            transfer_name: Some("photo.jpeg".to_owned()),
            total_bytes: Some(2048),
            transfer_state: Some(5),
            is_outgoing: Some(1),
            is_sticker: Some(0),
            hide_attachment: Some(1),
        }
    }

    fn insert_attachment(connection: &Connection, raw: &RawAttachment) {
        connection
            .execute(
                "INSERT INTO attachment (
                     ROWID, guid, filename, uti, mime_type, transfer_name, total_bytes,
                     transfer_state, is_outgoing, is_sticker, hide_attachment
                 ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11)",
                params![
                    raw.rowid,
                    raw.guid,
                    raw.filename,
                    raw.uti,
                    raw.mime_type,
                    raw.transfer_name,
                    raw.total_bytes,
                    raw.transfer_state,
                    raw.is_outgoing,
                    raw.is_sticker,
                    raw.hide_attachment,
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
    fn rows_carry_every_chat_they_belong_to_in_ascending_order() {
        const SINCE: i64 = 700_000_000_000_000_000;
        let in_chats = |rowid, chat_ids| RawMessage {
            date: Some(SINCE),
            chat_ids,
            ..sparse(rowid)
        };
        let fixture = chat_db();
        for raw in [
            in_chats(1, vec![]),
            in_chats(2, vec![7]),
            in_chats(3, vec![12, 5]),
        ] {
            insert(&fixture.connection, &raw);
        }
        let expected = vec![
            in_chats(1, vec![]),
            in_chats(2, vec![7]),
            in_chats(3, vec![5, 12]),
        ];
        let database = Database::open(&fixture.path).unwrap();
        assert_eq!(database.messages_after(MessageId(0), 10).unwrap(), expected);
        assert_eq!(
            database
                .messages_changed_since(AppleTime::from_nanos(SINCE).unwrap())
                .unwrap(),
            expected
        );
    }

    #[test]
    fn rows_carry_every_attachment_they_link_in_ascending_order() {
        const SINCE: i64 = 700_000_000_000_000_000;
        let with_attachments = |rowid, attachment_ids| RawMessage {
            date: Some(SINCE),
            attachment_ids,
            ..sparse(rowid)
        };
        let fixture = chat_db();
        for raw in [
            with_attachments(1, vec![]),
            with_attachments(2, vec![7]),
            with_attachments(3, vec![12, 5]),
        ] {
            insert(&fixture.connection, &raw);
        }
        let expected = vec![
            with_attachments(1, vec![]),
            with_attachments(2, vec![7]),
            with_attachments(3, vec![5, 12]),
        ];
        let database = Database::open(&fixture.path).unwrap();
        assert_eq!(database.messages_after(MessageId(0), 10).unwrap(), expected);
        assert_eq!(
            database
                .messages_changed_since(AppleTime::from_nanos(SINCE).unwrap())
                .unwrap(),
            expected
        );
    }

    #[test]
    fn attachments_round_trip_in_rowid_order_without_unknown_ids() {
        let fixture = chat_db();
        for raw in [full_attachment(3), bare_attachment(1), full_attachment(2)] {
            insert_attachment(&fixture.connection, &raw);
        }
        let database = Database::open(&fixture.path).unwrap();
        assert_eq!(
            database
                .attachments(&[
                    AttachmentId(3),
                    AttachmentId(99),
                    AttachmentId(1),
                    AttachmentId(3),
                ])
                .unwrap(),
            vec![bare_attachment(1), full_attachment(3)]
        );
        assert_eq!(database.attachments(&[]).unwrap(), vec![]);
    }

    #[test]
    fn attachment_path_expands_home_and_keeps_absolute_paths() {
        let home = Path::new("/Users/example");
        for (filename, expected) in [
            (
                Some("~/Library/Messages/Attachments/a/photo.jpeg"),
                Some("/Users/example/Library/Messages/Attachments/a/photo.jpeg"),
            ),
            (Some("/var/tmp/photo.jpeg"), Some("/var/tmp/photo.jpeg")),
            (None, None),
            (Some("Library/photo.jpeg"), None),
            (Some("~other/photo.jpeg"), None),
            (Some("~"), None),
            (Some(""), None),
        ] {
            let attachment = RawAttachment {
                filename: filename.map(str::to_owned),
                ..bare_attachment(1)
            };
            assert_eq!(
                attachment.path(home),
                expected.map(PathBuf::from),
                "{filename:?}"
            );
        }
    }

    #[test]
    fn chats_handles_and_their_joins_round_trip() {
        let fixture = chat_db();
        fixture
            .connection
            .execute_batch(
                "INSERT INTO chat (ROWID, guid, style, chat_identifier, service_name, display_name, group_id)
                 VALUES (1, 'CHAT-1', 45, 'one', 'iMessage', NULL, 'GROUP-1'),
                        (2, 'CHAT-2', NULL, NULL, NULL, 'Team', NULL);
                 INSERT INTO handle (ROWID, id, country, service, uncanonicalized_id, person_centric_id)
                 VALUES (1, 'a', 'kr', 'SMS', 'A', 'P-1'),
                        (2, 'b', NULL, 'iMessage', NULL, NULL);
                 INSERT INTO chat_handle_join (chat_id, handle_id) VALUES (2, 2), (2, 1), (1, 1);",
            )
            .unwrap();
        let database = Database::open(&fixture.path).unwrap();
        assert_eq!(
            database.chats().unwrap(),
            vec![
                RawChat {
                    rowid: 1,
                    guid: "CHAT-1".to_owned(),
                    style: Some(45),
                    chat_identifier: Some("one".to_owned()),
                    service_name: Some("iMessage".to_owned()),
                    display_name: None,
                    group_id: Some("GROUP-1".to_owned()),
                },
                RawChat {
                    rowid: 2,
                    guid: "CHAT-2".to_owned(),
                    style: None,
                    chat_identifier: None,
                    service_name: None,
                    display_name: Some("Team".to_owned()),
                    group_id: None,
                },
            ]
        );
        assert_eq!(
            database.handles().unwrap(),
            vec![
                RawHandle {
                    rowid: 1,
                    id: "a".to_owned(),
                    country: Some("kr".to_owned()),
                    service: "SMS".to_owned(),
                    uncanonicalized_id: Some("A".to_owned()),
                    person_centric_id: Some("P-1".to_owned()),
                },
                RawHandle {
                    rowid: 2,
                    id: "b".to_owned(),
                    country: None,
                    service: "iMessage".to_owned(),
                    uncanonicalized_id: None,
                    person_centric_id: None,
                },
            ]
        );
        assert_eq!(
            database.chat_handles().unwrap(),
            vec![
                (ChatId(1), HandleId(1)),
                (ChatId(2), HandleId(1)),
                (ChatId(2), HandleId(2)),
            ]
        );
    }

    #[test]
    fn unlinked_message_ids_are_rows_in_no_chat_in_ascending_order() {
        let in_chats = |rowid, chat_ids| RawMessage {
            chat_ids,
            ..sparse(rowid)
        };
        let fixture = chat_db();
        let database = Database::open(&fixture.path).unwrap();
        assert_eq!(database.unlinked_message_ids().unwrap(), vec![]);
        for raw in [
            in_chats(40, vec![]),
            in_chats(10, vec![3]),
            in_chats(30, vec![3, 8]),
            in_chats(20, vec![]),
        ] {
            insert(&fixture.connection, &raw);
        }
        assert_eq!(
            database.unlinked_message_ids().unwrap(),
            vec![MessageId(20), MessageId(40)]
        );
    }

    #[test]
    fn default_path_is_under_home_library_messages() {
        assert_eq!(
            default_path(Path::new("/Users/example")),
            PathBuf::from("/Users/example/Library/Messages/chat.db")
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
