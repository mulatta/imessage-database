# Observed iMessage database schema

## Scope and evidence

This is an observation of one local `~/Library/Messages/chat.db` on macOS 27.3
(build 26C62), inspected on 2026-12-15 (Asia/Seoul). It is not an Apple
specification. Do not infer other macOS or iOS versions from it.

The database was opened with `sqlite3 -readonly` from a process with Full Disk
Access. Nothing was written. The file is plain SQLite, not encrypted. Messages,
handles, account identifiers, message text and raw payloads are not in this
repository. The column inventory came from `sqlite_master` and `table_info`.
Fractions below describe that one database and are rounded.

The database has 25 tables and declares no foreign keys. The joins below are
logical, not enforced. It also carries 28 triggers that Messages uses to
keep its own tables consistent. A read-only reader never fires them.

## Main relationships

```text
chat_message_join.(chat_id, message_id)       -> chat.ROWID, message.ROWID
chat_handle_join.(chat_id, handle_id)         -> chat.ROWID, handle.ROWID
message_attachment_join.(message_id, attachment_id)
                                              -> message.ROWID, attachment.ROWID
message.handle_id                             -> handle.ROWID, or 0
message.associated_message_guid               -> message.guid of the target
message.thread_originator_guid                -> message.guid of the thread root
recoverable_message_part.(chat_id, message_id)
                                              -> chat.ROWID, message.ROWID
```

`message.ROWID` is the local order. `message.guid` is the identity that other
rows and other devices use. A message may belong to more than one chat through
`chat_message_join`, so the chat is not a column of the message.

## Message body

- `attributedBody` is the body. It is an `NSAttributedString` archived with
  `NSArchiver` in typedstream format. Every observed blob starts with
  `04 0B streamtyped`. All but two rows carry one.
- `text` is an optional plain copy. About one row in fourteen has it, and every
  row that has it also has `attributedBody`. A reader must decode
  `attributedBody` and must not rely on `text`.
- `part_count` counts body parts. Edits, retractions and thread replies refer to
  a part by its index.
- `payload_data` holds app message payloads (`balloon_bundle_id` names the app).
  It is rare.
- A row with neither `text` nor `attributedBody` is a retracted message or a
  system row such as a group event.

## Message summary info

`message_summary_info` is a binary plist dictionary with short keys. About two
rows in three carry it. Its presence does not mean the message was edited: no
observed row has `date_edited` set, and the common key sets are combinations of
`cmmAO`, `cmmS\x10`, `oui`, `smm`, `enc`, `cws`, `amc`, `ust`, `raa`, `icts`,
`swyan` and `swybid`, none of which carries edit history.

The keys that record edits and retractions, as documented by imessage-exporter
(`imessage-database/src/message_types/edited.rs`):

| key | meaning |
|---|---|
| `otr` | dictionary keyed by part index, one entry per body part |
| `ec` | dictionary of part index to every version of the part, current last, each `{d: seconds, t: attributedBody}` |
| `rp` | array of retracted part indexes |
| `rdfp` | array of part indexes whose retraction failed to deliver |
| `euh` | array of recipient handles whose devices do not support edit and retract |

One outgoing row in the observed database matches the retraction shape: `rp` is
`[0]`, `otr`, `euh` and `ust` are present, `text`, `attributedBody` and
`part_count` are null or zero, and `date_retracted` is 0. So `date_retracted`
alone does not find retracted messages, and a retracted message keeps no body
in `message`. The edit shape was observed in a live experiment, see
[live-experiments.md](live-experiments.md).

## Dates

`date`, `date_read`, `date_delivered`, `date_edited`, `date_retracted` and the
other `date_*` columns are integers counting nanoseconds since
2001-01-01T00:00:00Z. Zero means unset. Every observed `date` value is in
nanoseconds; none is in seconds.

## Detecting changes to existing rows

Messages updates a row in place when it is delivered, read, edited or
retracted. `ROWID` does not change, so paging by `ROWID` sees only new rows.
jesec/imessage-rs, which follows the BlueBubbles contract, polls for rows where
any of `date`, `date_delivered`, `date_read`, `date_edited` or `date_retracted`
is at or after the last check (`append_update_date_sql` in
`crates/imessage-db/src/imessage/repository.rs`). It keeps the dates it last
saw per message to tell new rows from updated ones
(`crates/imessage-watcher/src/pollers.rs`). imessage-exporter reads `ec` and
`rp` only from rows whose `date_edited` is not 0. In the live experiment both an
edit and a retraction set `date_edited` and left `date_retracted` at 0.

Date polling misses a change that sets no date. The one retracted row in the
observed database, an outgoing message, carries `rp` while both
`date_edited` and `date_retracted` are 0. It was likely retracted on another
device and synced. No date poll returns that row after the retraction, and
imessage-exporter does not read its `rp`. A full read still finds it, and
decoding `message_summary_info` classifies it as retracted.

Deleting a message on the Mac sets no date either. It only removes the row's
`chat_message_join` link, so a deletion shows as a message no chat links to.

## Reactions and threads

- `associated_message_type` 0 is an ordinary message. Observed reactions use
  2000 and 2001, and their `associated_message_guid` names the target with a
  part prefix such as `p:0/`. imessage-exporter reads 1000 and 2000 to 2007 as reactions
  added and 3000 to 3007 as reactions removed. Type 3 also occurs, with an
  `associated_message_guid` that has no part prefix.
- `thread_originator_guid` names the thread root. `thread_originator_part` is
  `<part index>:<start>:<length>` per imessage-exporter. No observed row is a
  thread reply.
- `reply_to_guid` is set on about one row in twenty-five and is not a thread
  reply marker by itself.

## Deletion tables

`deleted_messages`, `recoverable_message_part`,
`chat_recoverable_message_join` and `unsynced_removed_recoverable_messages` are
all empty in the observed database. `recoverable_message_part` has a
`part_text` column, but a message deleted or retracted on this Mac in the live
experiment left all of them empty. The deleted message kept its row and body in
`message`.

## Message columns

The `message` table has 103 columns. Columns a reader needs:

| column | type | note |
|---|---|---|
| `ROWID` | INTEGER | local order |
| `guid` | TEXT | identity across rows and devices |
| `text` | TEXT | optional plain body |
| `attributedBody` | BLOB | typedstream body |
| `handle_id` | INTEGER | sender handle; on own messages usually 0, sometimes the recipient |
| `service` | TEXT | `iMessage`, `SMS` or `RCS` |
| `date` | INTEGER | sent or received time |
| `date_read`, `date_delivered` | INTEGER | receipt times |
| `date_edited`, `date_retracted` | INTEGER | lifecycle times |
| `is_from_me` | INTEGER | 1 for own messages |
| `item_type` | INTEGER | 0 for messages; imessage-exporter reads 1 to 8 as group events, kept messages, shared locations and SOS rows |
| `associated_message_guid`, `associated_message_type` | TEXT, INTEGER | reactions |
| `thread_originator_guid`, `thread_originator_part` | TEXT, TEXT | thread replies |
| `balloon_bundle_id`, `payload_data` | TEXT, BLOB | app messages |
| `message_summary_info` | BLOB | binary plist, see above |
| `part_count` | INTEGER | body parts |
| `cache_has_attachments` | INTEGER | attachment rows exist |

Every `date_*` column observed holds integers only. `date_updated`,
`retry_count` and the `date_preview_*` columns are null on most rows.

## Attachments

`message_attachment_join` links a message to its rows in `attachment`. In the
observed database, `cache_has_attachments` agrees with that table. Every
message with the flag set has join rows, and every message with join rows has
the flag set. A reader can take the attachment list from the join alone.

About seven attachment rows in eight are linked to a message through
`message_attachment_join`. The other rows belong to no message.

`filename` starts with `~/` in about four rows in five and is null in about one
in five. No observed `filename` is an absolute path. `~/` stands for the home
directory of the user who owns the database.

Fewer than one `~/` path in ten names a file that exists on disk on the observed
Mac. A missing file is a normal state, not a broken row. The file was likely
offloaded to iCloud or never downloaded. A reader that opens attachment files
must expect it.

Observed `transfer_state` values are 0, 5 and 7. `hide_attachment` is set on a
few rows.

| column | type | note |
|---|---|---|
| `ROWID` | INTEGER | joined from `message_attachment_join.attachment_id` |
| `guid` | TEXT | declared NOT NULL |
| `filename` | TEXT | `~/` path or null |
| `uti` | TEXT | type identifier such as `public.jpeg` |
| `mime_type` | TEXT | MIME type |
| `transfer_name` | TEXT | file name without a directory |
| `total_bytes` | INTEGER | size in bytes |
| `transfer_state` | INTEGER | 0, 5 or 7 observed |
| `is_outgoing` | INTEGER | 1 for outgoing attachments |
| `is_sticker` | INTEGER | 0 on every observed row |
| `hide_attachment` | INTEGER | 1 on a few rows |

Every integer column above is declared with `DEFAULT 0` but without NOT NULL.
