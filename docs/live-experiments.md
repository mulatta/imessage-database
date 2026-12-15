# Live edit, retract and delete experiments

## Scope and method

These experiments ran on 2026-12-15 (Asia/Seoul) on macOS 27.3 (build 26C62)
with the Messages app. They change what [db-schema.md](db-schema.md) could only
take from other implementations.

Each experiment copied the live `chat.db` with its WAL and SHM files, performed
the action in Messages, copied the database again and compared the two copies
row by row and column by column. Every message was sent to the account's own
address over iMessage, with invented text. The copies were deleted afterwards.
Only column names, row shapes and plist key shapes are recorded here.

A message sent to oneself is stored twice: an outgoing row and an incoming row
in the same chat. Both are described below.

## Actions

1. Send message A, then edit it to new text.
1. Send message B, then retract it with Undo Send.
1. Send message B again, then delete it from the conversation on this Mac.

The three actions added six rows and no other row changed.

## Edit

The outgoing row of A:

- `date_edited` is set. `date_retracted` stays 0.
- `attributedBody` and `text` hold the new text. `part_count` stays 1.
- `message_summary_info` gains `ec`, `ep`, `eogcd`, `otr` and `ust`.
- `ec` maps part `"0"` to two entries in order. The first `t` is the original
  `attributedBody`, the second is the current one. So `ec` holds every version
  of the part including the current body, not only earlier ones.
- `d` in each `ec` entry is a real number of seconds, not nanoseconds.
- `ep` is an array of edited part indexes. `otr` maps each part index to
  `{lo, le}`, its location and length.

The incoming row of A kept the original text and its summary holds only `enc`.
No `date_edited` was set on it during the experiment.

## Retract

The outgoing row of B:

- `date_edited` is set. `date_retracted` stays 0.
- `text` and `attributedBody` are null and `part_count` is 0.
- `message_summary_info` holds `rp: [0]`, `otr`, `eogcd` and `ust`.
- `recoverable_message_part`, `unsynced_removed_recoverable_messages` and
  `deleted_messages` stay empty.

So on this version Undo Send is recorded as an edit. imessage-exporter's
contract holds: it reads `rp` from rows whose `date_edited` is set. The
BlueBubbles contract followed by jesec/imessage-rs also polls `date_edited`,
so it sees the change, but `date_retracted` is not the column that moves.

The incoming row of B kept its body and its summary holds only `enc`.

## Delete

The outgoing row of the second B:

- The row stays in `message` with its body, `part_count` and every date
  column unchanged.
- Its `chat_message_join` row is removed. No other row is linked or unlinked.
- `deleted_messages`, `recoverable_message_part`,
  `chat_recoverable_message_join` and `unsynced_removed_recoverable_messages`
  stay empty.

A deletion on the Mac therefore sets no date, so date polling cannot see it.
The only change is a message that no chat links to any more. The observed
database had other messages linked to no chat before the experiment; they are
likely earlier deletions, but a message may also never have had a chat.

## What a reader takes from this

- Poll `date_edited` to see edits and retractions. `date_retracted` stayed 0 in
  every observed case.
- Classify a retraction from `rp`, not from a date column.
- Treat the last `ec` entry of a part as the current body.
- Detect a deletion by watching the set of messages linked to no chat grow.
- The incoming copy of a message sent to oneself does not follow the edit or the
  retraction, at least not within the experiment.
