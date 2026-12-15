use std::io::Cursor;
use std::num::NonZeroI64;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use plist::Value;

use crate::typedstream::{self, AttributedString, DecodeError};

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct MessageId(pub i64);

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct HandleId(pub i64);

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct ChatId(pub i64);

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct AttachmentId(pub i64);

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Guid(pub String);

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct PartIndex(pub u64);

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct AppleTime(NonZeroI64);

impl AppleTime {
    pub fn from_nanos(nanos: i64) -> Option<Self> {
        NonZeroI64::new(nanos).map(Self)
    }

    pub fn nanos(self) -> i64 {
        self.0.get()
    }

    pub fn to_system_time(self) -> Option<SystemTime> {
        let epoch = UNIX_EPOCH.checked_add(Duration::from_secs(APPLE_EPOCH_UNIX_SECONDS))?;
        let offset = Duration::from_nanos(self.nanos().unsigned_abs());
        if self.nanos() < 0 {
            epoch.checked_sub(offset)
        } else {
            epoch.checked_add(offset)
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RawMessage {
    pub rowid: i64,
    pub guid: String,
    pub text: Option<String>,
    pub attributed_body: Option<Vec<u8>>,
    pub handle_id: i64,
    pub service: Option<String>,
    pub date: Option<i64>,
    pub date_read: Option<i64>,
    pub date_delivered: Option<i64>,
    pub date_edited: Option<i64>,
    pub date_retracted: Option<i64>,
    pub is_from_me: i64,
    pub item_type: i64,
    pub group_action_type: i64,
    pub associated_message_guid: Option<String>,
    pub associated_message_type: i64,
    pub associated_message_emoji: Option<String>,
    pub thread_originator_guid: Option<String>,
    pub thread_originator_part: Option<String>,
    pub reply_to_guid: Option<String>,
    pub balloon_bundle_id: Option<String>,
    pub payload_data: Option<Vec<u8>>,
    pub message_summary_info: Option<Vec<u8>>,
    pub part_count: Option<i64>,
    pub cache_has_attachments: i64,
    pub chat_ids: Vec<i64>,
    pub attachment_ids: Vec<i64>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Author {
    Me,
    Handle(HandleId),
    Unknown,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash)]
pub struct Dates {
    pub sent: Option<AppleTime>,
    pub delivered: Option<AppleTime>,
    pub read: Option<AppleTime>,
    pub edited: Option<AppleTime>,
    pub retracted: Option<AppleTime>,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct Header {
    pub id: MessageId,
    pub guid: Guid,
    pub author: Author,
    pub service: Option<String>,
    pub dates: Dates,
    pub chats: Vec<ChatId>,
    pub attachments: Vec<AttachmentId>,
}

#[derive(Debug, Clone, PartialEq)]
pub enum Body {
    Decoded(AttributedString),
    Plain(String),
    Undecodable {
        blob: Vec<u8>,
        error: DecodeError,
        text: Option<String>,
    },
}

#[derive(Debug, Clone, PartialEq)]
pub struct Revision {
    pub part: PartIndex,
    pub at: Option<AppleTime>,
    pub body: Body,
}

#[derive(Debug, Clone, PartialEq)]
pub enum Changes {
    Known {
        revisions: Vec<Revision>,
        retracted: Vec<PartIndex>,
    },
    Malformed(Vec<u8>),
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct Target {
    pub guid: Guid,
    pub part: Option<PartIndex>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ReactionChange {
    Added,
    Removed,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum ReactionKind {
    Loved,
    Liked,
    Disliked,
    Laughed,
    Emphasized,
    Questioned,
    Emoji(Option<String>),
    Sticker,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct Association {
    pub kind: i64,
    pub guid: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct App {
    pub bundle_id: Option<String>,
    pub payload: Option<Vec<u8>>,
}

#[derive(Debug, Clone, PartialEq)]
pub enum Entry {
    Message {
        header: Header,
        body: Option<Body>,
        changes: Changes,
        thread: Option<Target>,
        association: Option<Association>,
        app: Option<App>,
    },
    Retracted {
        header: Header,
        parts: Vec<PartIndex>,
        revisions: Vec<Revision>,
    },
    Reaction {
        header: Header,
        change: ReactionChange,
        kind: ReactionKind,
        target: Option<Target>,
        body: Option<Body>,
    },
    System {
        header: Header,
        item_type: i64,
        group_action_type: i64,
        body: Option<Body>,
    },
}

const NANOS_PER_SECOND: i64 = 1_000_000_000;
const APPLE_EPOCH_UNIX_SECONDS: u64 = 978_307_200;

impl From<RawMessage> for Entry {
    fn from(raw: RawMessage) -> Self {
        let time = |nanos: Option<i64>| nanos.and_then(AppleTime::from_nanos);
        let header = Header {
            id: MessageId(raw.rowid),
            guid: Guid(raw.guid),
            author: match (raw.is_from_me, raw.handle_id) {
                (0, 0) => Author::Unknown,
                (0, handle) => Author::Handle(HandleId(handle)),
                _ => Author::Me,
            },
            service: raw.service,
            dates: Dates {
                sent: time(raw.date),
                delivered: time(raw.date_delivered),
                read: time(raw.date_read),
                edited: time(raw.date_edited),
                retracted: time(raw.date_retracted),
            },
            chats: raw.chat_ids.into_iter().map(ChatId).collect(),
            attachments: raw.attachment_ids.into_iter().map(AttachmentId).collect(),
        };
        let body = row_body(raw.attributed_body, raw.text);
        if raw.item_type != 0 {
            return Entry::System {
                header,
                item_type: raw.item_type,
                group_action_type: raw.group_action_type,
                body,
            };
        }
        if let Some((change, kind)) =
            reaction(raw.associated_message_type, raw.associated_message_emoji)
        {
            return Entry::Reaction {
                header,
                change,
                kind,
                target: raw
                    .associated_message_guid
                    .as_deref()
                    .and_then(reaction_target),
                body,
            };
        }
        match (body, changes(raw.message_summary_info)) {
            (
                None,
                Changes::Known {
                    revisions,
                    retracted,
                },
            ) if !retracted.is_empty() => Entry::Retracted {
                header,
                parts: retracted,
                revisions,
            },
            (body, changes) => Entry::Message {
                header,
                body,
                changes,
                thread: raw.thread_originator_guid.map(|guid| Target {
                    guid: Guid(guid),
                    part: raw
                        .thread_originator_part
                        .as_deref()
                        .and_then(|part| part.split(':').next()?.parse().ok())
                        .map(PartIndex),
                }),
                association: match (raw.associated_message_type, raw.associated_message_guid) {
                    (0, None) => None,
                    (kind, guid) => Some(Association { kind, guid }),
                },
                app: match (raw.balloon_bundle_id, raw.payload_data) {
                    (None, None) => None,
                    (bundle_id, payload) => Some(App { bundle_id, payload }),
                },
            },
        }
    }
}

fn row_body(blob: Option<Vec<u8>>, text: Option<String>) -> Option<Body> {
    match (blob, text) {
        (Some(blob), text) => Some(blob_body(blob, text)),
        (None, Some(text)) => Some(Body::Plain(text)),
        (None, None) => None,
    }
}

fn blob_body(blob: Vec<u8>, text: Option<String>) -> Body {
    match typedstream::decode(&blob) {
        Ok(decoded) => Body::Decoded(decoded),
        Err(error) => Body::Undecodable { blob, error, text },
    }
}

fn reaction(associated_type: i64, emoji: Option<String>) -> Option<(ReactionChange, ReactionKind)> {
    let (change, offset) = match associated_type {
        1000 => (ReactionChange::Added, 7),
        2000..=2007 => (ReactionChange::Added, associated_type - 2000),
        3000..=3007 => (ReactionChange::Removed, associated_type - 3000),
        _ => return None,
    };
    let kind = match offset {
        0 => ReactionKind::Loved,
        1 => ReactionKind::Liked,
        2 => ReactionKind::Disliked,
        3 => ReactionKind::Laughed,
        4 => ReactionKind::Emphasized,
        5 => ReactionKind::Questioned,
        6 => ReactionKind::Emoji(emoji),
        _ => ReactionKind::Sticker,
    };
    Some((change, kind))
}

fn reaction_target(associated: &str) -> Option<Target> {
    let (part, guid) = match associated.strip_prefix("p:") {
        Some(prefixed) => {
            let (part, guid) = prefixed.split_once('/')?;
            (part.parse().ok().map(PartIndex), guid)
        }
        None => (None, associated.strip_prefix("bp:").unwrap_or(associated)),
    };
    (!guid.is_empty()).then(|| Target {
        guid: Guid(guid.to_owned()),
        part,
    })
}

fn changes(summary_info: Option<Vec<u8>>) -> Changes {
    let Some(bytes) = summary_info else {
        return Changes::Known {
            revisions: vec![],
            retracted: vec![],
        };
    };
    match parse_changes(&bytes) {
        Some((revisions, retracted)) => Changes::Known {
            revisions,
            retracted,
        },
        None => Changes::Malformed(bytes),
    }
}

fn parse_changes(bytes: &[u8]) -> Option<(Vec<Revision>, Vec<PartIndex>)> {
    let value = Value::from_reader(Cursor::new(bytes)).ok()?;
    let summary = value.as_dictionary()?;
    let mut revisions = Vec::new();
    if let Some(history) = summary.get("ec") {
        for (part, events) in history.as_dictionary()? {
            let part = PartIndex(part.parse().ok()?);
            for event in events.as_array()? {
                let event = event.as_dictionary()?;
                revisions.push(Revision {
                    part,
                    at: edit_time(event.get("d")?)?,
                    body: blob_body(event.get("t")?.as_data()?.to_vec(), None),
                });
            }
        }
    }
    revisions.sort_by_key(|revision| revision.part);
    let retracted = match summary.get("rp") {
        None => vec![],
        Some(parts) => parts
            .as_array()?
            .iter()
            .map(|part| part.as_unsigned_integer().map(PartIndex))
            .collect::<Option<_>>()?,
    };
    Some((revisions, retracted))
}

fn edit_time(seconds: &Value) -> Option<Option<AppleTime>> {
    let nanos = match seconds {
        Value::Integer(seconds) => seconds.as_signed()?.checked_mul(NANOS_PER_SECOND)?,
        Value::Real(seconds) => {
            let nanos = (seconds * NANOS_PER_SECOND as f64).round();
            if !(i64::MIN as f64..i64::MAX as f64).contains(&nanos) {
                return None;
            }
            nanos as i64
        }
        _ => return None,
    };
    Some(AppleTime::from_nanos(nanos))
}

#[cfg(test)]
mod tests {
    use plist::Dictionary;

    use super::*;
    use crate::typedstream::Run;

    const ROWID: i64 = 7;
    const GUID: &str = "MESSAGE-GUID";
    const HANDLE: i64 = 3;
    const SENT: i64 = 700_000_000_000_000_000;

    fn row() -> RawMessage {
        RawMessage {
            rowid: ROWID,
            guid: GUID.to_owned(),
            text: None,
            attributed_body: None,
            handle_id: HANDLE,
            service: Some("iMessage".to_owned()),
            date: Some(SENT),
            date_read: Some(0),
            date_delivered: Some(0),
            date_edited: Some(0),
            date_retracted: Some(0),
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
            part_count: Some(1),
            cache_has_attachments: 0,
            chat_ids: vec![],
            attachment_ids: vec![],
        }
    }

    fn header() -> Header {
        Header {
            id: MessageId(ROWID),
            guid: Guid(GUID.to_owned()),
            author: Author::Handle(HandleId(HANDLE)),
            service: Some("iMessage".to_owned()),
            dates: Dates {
                sent: AppleTime::from_nanos(SENT),
                ..Dates::default()
            },
            chats: vec![],
            attachments: vec![],
        }
    }

    fn time(nanos: i64) -> Option<AppleTime> {
        AppleTime::from_nanos(nanos)
    }

    fn int(n: usize) -> Vec<u8> {
        vec![u8::try_from(n).unwrap()]
    }

    fn unshared(bytes: &[u8]) -> Vec<u8> {
        [int(bytes.len()), bytes.to_vec()].concat()
    }

    fn shared(text: &str) -> Vec<u8> {
        [vec![0x84], unshared(text.as_bytes())].concat()
    }

    fn root(name: &str) -> Vec<u8> {
        [name, "NSObject"]
            .iter()
            .flat_map(|name| [vec![0x84], shared(name), int(0)].concat())
            .chain([0x85])
            .collect()
    }

    fn object(class: &str, groups: &[Vec<u8>]) -> Vec<u8> {
        [vec![0x84], root(class), groups.concat(), vec![0x86]].concat()
    }

    fn blob(text: &str) -> Vec<u8> {
        let string = object(
            "NSString",
            &[[shared("+"), unshared(text.as_bytes())].concat()],
        );
        let no_attributes = object("NSDictionary", &[[shared("i"), int(0)].concat()]);
        let attributed = object(
            "NSMutableAttributedString",
            &[
                [shared("@"), string].concat(),
                [shared("iI"), int(1), int(text.len())].concat(),
                [shared("@"), no_attributes].concat(),
            ],
        );
        [
            b"\x04\x0bstreamtyped\x81\xe8\x03".to_vec(),
            shared("@"),
            attributed,
        ]
        .concat()
    }

    fn decoded(text: &str) -> Body {
        Body::Decoded(AttributedString {
            text: text.to_owned(),
            runs: vec![Run {
                utf16_len: text.len(),
                attributes: vec![],
            }],
        })
    }

    fn summary(pairs: Vec<(&str, Value)>) -> Vec<u8> {
        let dictionary: Dictionary = pairs
            .into_iter()
            .map(|(key, value)| (key.to_owned(), value))
            .collect();
        let mut bytes = Vec::new();
        Value::Dictionary(dictionary)
            .to_writer_binary(&mut bytes)
            .unwrap();
        bytes
    }

    fn dict(pairs: Vec<(&str, Value)>) -> Value {
        Value::Dictionary(
            pairs
                .into_iter()
                .map(|(key, value)| (key.to_owned(), value))
                .collect(),
        )
    }

    fn unchanged() -> Changes {
        Changes::Known {
            revisions: vec![],
            retracted: vec![],
        }
    }

    fn message(body: Option<Body>, changes: Changes) -> Entry {
        Entry::Message {
            header: header(),
            body,
            changes,
            thread: None,
            association: None,
            app: None,
        }
    }

    fn reacting(kind: i64, guid: &str) -> RawMessage {
        RawMessage {
            attributed_body: Some(blob("Liked it")),
            associated_message_type: kind,
            associated_message_guid: Some(guid.to_owned()),
            ..row()
        }
    }

    fn unix(seconds: i64, nanos: u32) -> SystemTime {
        let offset = Duration::new(seconds.unsigned_abs(), 0);
        let whole = if seconds < 0 {
            UNIX_EPOCH - offset
        } else {
            UNIX_EPOCH + offset
        };
        whole + Duration::from_nanos(nanos.into())
    }

    #[test]
    fn apple_time_counts_from_2001_in_system_time() {
        const DAY: i64 = 86_400 * NANOS_PER_SECOND;
        for (nanos, expected) in [
            (1, unix(978_307_200, 1)),
            (-1, unix(978_307_199, 999_999_999)),
            (DAY, unix(978_393_600, 0)),
            (
                500_000_000_000_000_000 + 250,
                unix(978_307_200 + 500_000_000, 250),
            ),
            (-(978_307_200 * NANOS_PER_SECOND), UNIX_EPOCH),
            (-(978_307_200 * NANOS_PER_SECOND) - DAY, unix(-86_400, 0)),
            (i64::MAX, unix(978_307_200 + 9_223_372_036, 854_775_807)),
            (i64::MIN, unix(978_307_200 - 9_223_372_037, 145_224_192)),
        ] {
            assert_eq!(
                AppleTime::from_nanos(nanos).unwrap().to_system_time(),
                Some(expected),
                "{nanos}"
            );
        }
    }

    #[test]
    fn ordinary_message_decodes_its_body() {
        let raw = RawMessage {
            attributed_body: Some(blob("hello")),
            text: Some("hello".to_owned()),
            is_from_me: 1,
            date_read: Some(SENT + 1),
            date_delivered: Some(SENT + 2),
            balloon_bundle_id: Some("com.example.app".to_owned()),
            cache_has_attachments: 1,
            message_summary_info: Some(summary(vec![("ust", Value::Boolean(true))])),
            chat_ids: vec![4, 9],
            attachment_ids: vec![3, 8],
            ..row()
        };
        assert_eq!(
            Entry::from(raw),
            Entry::Message {
                header: Header {
                    author: Author::Me,
                    chats: vec![ChatId(4), ChatId(9)],
                    attachments: vec![AttachmentId(3), AttachmentId(8)],
                    dates: Dates {
                        sent: time(SENT),
                        delivered: time(SENT + 2),
                        read: time(SENT + 1),
                        ..Dates::default()
                    },
                    ..header()
                },
                body: Some(decoded("hello")),
                changes: unchanged(),
                thread: None,
                association: None,
                app: Some(App {
                    bundle_id: Some("com.example.app".to_owned()),
                    payload: None,
                }),
            }
        );
    }

    #[test]
    fn received_row_without_handle_has_unknown_author() {
        let raw = RawMessage {
            handle_id: 0,
            date: None,
            attributed_body: Some(blob("hi")),
            ..row()
        };
        let Entry::Message { header, .. } = Entry::from(raw) else {
            panic!("not a message");
        };
        assert_eq!(header.author, Author::Unknown);
        assert_eq!(header.dates, Dates::default());
    }

    #[test]
    fn text_without_attributed_body_is_plain() {
        let raw = RawMessage {
            text: Some("plain".to_owned()),
            ..row()
        };
        assert_eq!(
            Entry::from(raw),
            message(Some(Body::Plain("plain".to_owned())), unchanged())
        );
    }

    #[test]
    fn undecodable_blob_keeps_raw_bytes_and_text() {
        for garbage in [
            b"".to_vec(),
            b"not a typedstream".to_vec(),
            blob("hello")[..20].to_vec(),
            [b"\x04\x0bstreamtyped".to_vec(), vec![0xff; 64]].concat(),
        ] {
            let raw = RawMessage {
                attributed_body: Some(garbage.clone()),
                text: Some("copy".to_owned()),
                ..row()
            };
            let Entry::Message {
                body: Some(Body::Undecodable { blob, text, .. }),
                ..
            } = Entry::from(raw)
            else {
                panic!("not an undecodable message");
            };
            assert_eq!(blob, garbage);
            assert_eq!(text, Some("copy".to_owned()));
        }
    }

    #[test]
    fn edited_message_keeps_every_revision_body() {
        let history = dict(vec![
            (
                "0",
                Value::Array(vec![
                    dict(vec![
                        ("d", Value::Real(690_513_474.5)),
                        ("t", Value::Data(blob("first"))),
                        ("bcg", Value::String("EDIT-GUID".to_owned())),
                    ]),
                    dict(vec![
                        ("d", Value::Integer(690_513_480.into())),
                        ("t", Value::Data(blob("second"))),
                    ]),
                ]),
            ),
            (
                "1",
                Value::Array(vec![dict(vec![
                    ("d", Value::Integer(690_513_490.into())),
                    ("t", Value::Data(b"garbage".to_vec())),
                ])]),
            ),
        ]);
        let raw = RawMessage {
            attributed_body: Some(blob("second")),
            date_edited: Some(690_513_480_000_000_000),
            message_summary_info: Some(summary(vec![("ec", history), ("otr", dict(vec![]))])),
            ..row()
        };
        let Entry::Message {
            header,
            body,
            changes,
            ..
        } = Entry::from(raw)
        else {
            panic!("not a message");
        };
        assert_eq!(header.dates.edited, time(690_513_480_000_000_000));
        assert_eq!(body, Some(decoded("second")));
        let Changes::Known {
            revisions,
            retracted,
        } = changes
        else {
            panic!("changes are malformed");
        };
        assert_eq!(retracted, vec![]);
        assert_eq!(
            revisions[..2],
            [
                Revision {
                    part: PartIndex(0),
                    at: time(690_513_474_500_000_000),
                    body: decoded("first"),
                },
                Revision {
                    part: PartIndex(0),
                    at: time(690_513_480_000_000_000),
                    body: decoded("second"),
                },
            ]
        );
        assert_eq!(revisions.len(), 3);
        assert_eq!(revisions[2].part, PartIndex(1));
        assert_eq!(revisions[2].at, time(690_513_490_000_000_000));
        let Body::Undecodable { blob, text, .. } = &revisions[2].body else {
            panic!("garbage revision decoded");
        };
        assert_eq!(blob, b"garbage");
        assert_eq!(text, &None);
    }

    #[test]
    fn fully_retracted_row_without_body_is_a_tombstone() {
        let raw = RawMessage {
            is_from_me: 1,
            part_count: Some(0),
            message_summary_info: Some(summary(vec![
                ("rp", Value::Array(vec![Value::Integer(0.into())])),
                ("otr", dict(vec![("0", dict(vec![]))])),
                ("euh", Value::Array(vec![Value::String("+1555".to_owned())])),
                ("ust", Value::Boolean(true)),
            ])),
            ..row()
        };
        assert_eq!(
            Entry::from(raw),
            Entry::Retracted {
                header: Header {
                    author: Author::Me,
                    ..header()
                },
                parts: vec![PartIndex(0)],
                revisions: vec![],
            }
        );
    }

    #[test]
    fn tombstone_keeps_bodies_from_edit_history() {
        let raw = RawMessage {
            date_retracted: Some(SENT + 5),
            message_summary_info: Some(summary(vec![
                ("rp", Value::Array(vec![Value::Integer(0.into())])),
                (
                    "ec",
                    dict(vec![(
                        "0",
                        Value::Array(vec![dict(vec![
                            ("d", Value::Integer(1.into())),
                            ("t", Value::Data(blob("before"))),
                        ])]),
                    )]),
                ),
            ])),
            ..row()
        };
        assert_eq!(
            Entry::from(raw),
            Entry::Retracted {
                header: Header {
                    dates: Dates {
                        sent: time(SENT),
                        retracted: time(SENT + 5),
                        ..Dates::default()
                    },
                    ..header()
                },
                parts: vec![PartIndex(0)],
                revisions: vec![Revision {
                    part: PartIndex(0),
                    at: time(1_000_000_000),
                    body: decoded("before"),
                }],
            }
        );
    }

    #[test]
    fn partially_retracted_message_keeps_body_and_retracted_parts() {
        let raw = RawMessage {
            attributed_body: Some(blob("kept")),
            message_summary_info: Some(summary(vec![(
                "rp",
                Value::Array(vec![Value::Integer(1.into())]),
            )])),
            ..row()
        };
        assert_eq!(
            Entry::from(raw),
            message(
                Some(decoded("kept")),
                Changes::Known {
                    revisions: vec![],
                    retracted: vec![PartIndex(1)],
                }
            )
        );
    }

    #[test]
    fn row_without_body_or_retraction_stays_a_message() {
        assert_eq!(Entry::from(row()), message(None, unchanged()));
    }

    #[test]
    fn reaction_names_change_kind_and_target_part() {
        for (kind, guid, change, reaction, part) in [
            (
                2001,
                "p:0/TARGET",
                ReactionChange::Added,
                ReactionKind::Liked,
                Some(PartIndex(0)),
            ),
            (
                3000,
                "p:2/TARGET",
                ReactionChange::Removed,
                ReactionKind::Loved,
                Some(PartIndex(2)),
            ),
            (
                2006,
                "bp:TARGET",
                ReactionChange::Added,
                ReactionKind::Emoji(None),
                None,
            ),
            (
                3007,
                "TARGET",
                ReactionChange::Removed,
                ReactionKind::Sticker,
                None,
            ),
            (
                1000,
                "p:1/TARGET",
                ReactionChange::Added,
                ReactionKind::Sticker,
                Some(PartIndex(1)),
            ),
            (
                2003,
                "p:x/TARGET",
                ReactionChange::Added,
                ReactionKind::Laughed,
                None,
            ),
        ] {
            assert_eq!(
                Entry::from(reacting(kind, guid)),
                Entry::Reaction {
                    header: header(),
                    change,
                    kind: reaction,
                    target: Some(Target {
                        guid: Guid("TARGET".to_owned()),
                        part,
                    }),
                    body: Some(decoded("Liked it")),
                },
                "{kind} {guid}"
            );
        }
    }

    #[test]
    fn emoji_reaction_keeps_its_emoji() {
        let raw = RawMessage {
            associated_message_emoji: Some("\u{1F44D}".to_owned()),
            ..reacting(2006, "p:0/TARGET")
        };
        assert_eq!(
            Entry::from(raw),
            Entry::Reaction {
                header: header(),
                change: ReactionChange::Added,
                kind: ReactionKind::Emoji(Some("\u{1F44D}".to_owned())),
                target: Some(Target {
                    guid: Guid("TARGET".to_owned()),
                    part: Some(PartIndex(0)),
                }),
                body: Some(decoded("Liked it")),
            }
        );
    }

    #[test]
    fn reaction_without_readable_target_keeps_its_body() {
        for guid in [None, Some("p:0"), Some(""), Some("p:0/")] {
            let raw = RawMessage {
                associated_message_guid: guid.map(str::to_owned),
                ..reacting(2000, "")
            };
            assert_eq!(
                Entry::from(raw),
                Entry::Reaction {
                    header: header(),
                    change: ReactionChange::Added,
                    kind: ReactionKind::Loved,
                    target: None,
                    body: Some(decoded("Liked it")),
                },
                "{guid:?}"
            );
        }
    }

    #[test]
    fn other_associated_type_is_a_message_with_its_association() {
        for kind in [3, 2008, 4000] {
            let raw = RawMessage {
                attributed_body: Some(blob("link")),
                associated_message_type: kind,
                associated_message_guid: Some("TARGET".to_owned()),
                ..row()
            };
            assert_eq!(
                Entry::from(raw),
                Entry::Message {
                    header: header(),
                    body: Some(decoded("link")),
                    changes: unchanged(),
                    thread: None,
                    association: Some(Association {
                        kind,
                        guid: Some("TARGET".to_owned()),
                    }),
                    app: None,
                }
            );
        }
    }

    #[test]
    fn thread_reply_names_the_originator_part() {
        for (part, expected) in [
            (Some("2:0:5"), Some(PartIndex(2))),
            (Some("0"), Some(PartIndex(0))),
            (Some("x:0:5"), None),
            (Some(""), None),
            (Some("-1:0:5"), None),
            (None, None),
        ] {
            let raw = RawMessage {
                attributed_body: Some(blob("reply")),
                thread_originator_guid: Some("ROOT".to_owned()),
                thread_originator_part: part.map(str::to_owned),
                ..row()
            };
            let Entry::Message { thread, body, .. } = Entry::from(raw) else {
                panic!("not a message");
            };
            assert_eq!(body, Some(decoded("reply")));
            assert_eq!(
                thread,
                Some(Target {
                    guid: Guid("ROOT".to_owned()),
                    part: expected,
                }),
                "{part:?}"
            );
        }
    }

    #[test]
    fn nonzero_item_type_is_a_system_row() {
        let raw = RawMessage {
            item_type: 3,
            group_action_type: 3,
            handle_id: 0,
            text: Some("event".to_owned()),
            message_summary_info: Some(summary(vec![(
                "rp",
                Value::Array(vec![Value::Integer(0.into())]),
            )])),
            ..row()
        };
        assert_eq!(
            Entry::from(raw),
            Entry::System {
                header: Header {
                    author: Author::Unknown,
                    ..header()
                },
                item_type: 3,
                group_action_type: 3,
                body: Some(Body::Plain("event".to_owned())),
            }
        );
    }

    #[test]
    fn unreadable_summary_info_is_malformed_and_keeps_its_bytes() {
        let edit =
            |entry: Value| summary(vec![("ec", dict(vec![("0", Value::Array(vec![entry]))]))]);
        for info in [
            b"not a plist".to_vec(),
            b"bplist00garbage".to_vec(),
            {
                let mut bytes = Vec::new();
                Value::Array(vec![]).to_writer_binary(&mut bytes).unwrap();
                bytes
            },
            summary(vec![("rp", Value::Integer(0.into()))]),
            summary(vec![(
                "rp",
                Value::Array(vec![Value::Integer((-1).into())]),
            )]),
            summary(vec![("ec", Value::Array(vec![]))]),
            summary(vec![("ec", dict(vec![("zero", Value::Array(vec![]))]))]),
            summary(vec![("ec", dict(vec![("0", dict(vec![]))]))]),
            edit(Value::Integer(1.into())),
            edit(dict(vec![("t", Value::Data(blob("x")))])),
            edit(dict(vec![("d", Value::Integer(1.into()))])),
            edit(dict(vec![
                ("d", Value::String("1".to_owned())),
                ("t", Value::Data(blob("x"))),
            ])),
            edit(dict(vec![
                ("d", Value::Real(f64::NAN)),
                ("t", Value::Data(blob("x"))),
            ])),
            edit(dict(vec![
                ("d", Value::Integer(i64::MAX.into())),
                ("t", Value::Data(blob("x"))),
            ])),
            edit(dict(vec![
                ("d", Value::Integer(1.into())),
                ("t", Value::String("x".to_owned())),
            ])),
        ] {
            let raw = RawMessage {
                attributed_body: Some(blob("body")),
                message_summary_info: Some(info.clone()),
                ..row()
            };
            assert_eq!(
                Entry::from(raw),
                message(Some(decoded("body")), Changes::Malformed(info))
            );
        }
    }

    #[test]
    fn bodiless_row_with_unreadable_summary_info_stays_a_message() {
        let raw = RawMessage {
            message_summary_info: Some(b"garbage".to_vec()),
            ..row()
        };
        assert_eq!(
            Entry::from(raw),
            message(None, Changes::Malformed(b"garbage".to_vec()))
        );
    }

    #[test]
    fn arbitrary_bytes_never_panic() {
        let mut state = 0x2545_f491_4f6c_dd1d_u64;
        for length in 0..512 {
            let bytes: Vec<u8> = (0..length)
                .map(|_| {
                    state ^= state << 13;
                    state ^= state >> 7;
                    state ^= state << 17;
                    state.to_le_bytes()[0]
                })
                .collect();
            let prefixed = |prefix: &[u8]| [prefix, &bytes].concat();
            let raw = RawMessage {
                attributed_body: Some(prefixed(b"\x04\x0bstreamtyped")),
                message_summary_info: Some(prefixed(b"bplist00")),
                thread_originator_guid: Some("ROOT".to_owned()),
                thread_originator_part: Some(String::from_utf8_lossy(&bytes).into_owned()),
                ..row()
            };
            assert!(matches!(Entry::from(raw), Entry::Message { .. }));
        }
    }
}
