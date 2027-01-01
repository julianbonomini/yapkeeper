# Said text is searched in memory, a session at a time

## Context

A word was looked up by finding every message that holds it, then working out which sessions those belong to. The palette only needs the sessions, so a common word read tens of thousands of messages to match a few hundred sessions, and on real histories took longer than the 50 ms target.

## Decision

`index/said.rs` holds each session's title, recap and own-thread user and assistant text in memory, folded and as typed. A word is looked for a session at a time and stops at its first match. It is loaded from the `documents` rows the index already stores, so the schema is unchanged.

The text is a cache of the index, which stays its only owner. `PRAGMA data_version` says whether another connection has committed since the last load; if so, titles and recaps are read again, and only the source files whose stamp changed have their text reloaded.

The search worker loads it as it starts, off the palette's thread, so launch doesn't wait. A search asked for before the load ends waits for it.

A search that includes tool-level text still runs in SQLite. That text is much larger and is searched only on request.

## Rejected

Keeping the SQLite lookup as a fallback while the text loads: two paths to keep in step, to save a few milliseconds once.

Holding only the folded text and checking case-sensitive words against the messages: a common capitalised word would read as many messages as before.

The indexer handing changed text to the worker: it would not see another process's commits.

## Consequences

- The palette holds the said text twice over in memory, once folded and once as typed. A catalog that searches on the caller's thread holds its own copy.
- `yapkeeper list` with a word loads all the said text to search once.
- The first search after a commit also pays for reloading what changed.
