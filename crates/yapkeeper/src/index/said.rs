//! Each session's said text, held in memory: its title, its recap and what
//! the person and the assistant said in its own thread, folded and as typed.
//! A word is looked for a session at a time and stops at its first match, so
//! a common word costs no more than a rare one. It hides how that text is
//! loaded, and that only what another commit changed is read again.

use std::collections::{HashMap, HashSet};

use memchr::memmem::Finder;
use rusqlite::{Connection, params};

use super::{OWN_THREAD, key_from_row};
use crate::query::Word;
use crate::{Cause, SessionKey};

/// What a source file was when its text was loaded: device, inode, size,
/// mtime, offset read to, parser version and fold version.
type Stamp = [i64; 7];

/// The said text of every session in the index, as of the last `load`.
#[derive(Default)]
pub(super) struct Said {
    /// The connection's `data_version` at the last load, which changes when
    /// another connection commits; `None` before the first.
    version: Option<i64>,
    /// By source path, so a commit reloads only the files it changed.
    sources: HashMap<Vec<u8>, (Stamp, Text)>,
    sessions: HashMap<SessionKey, Session>,
}

/// Text to look words up in, folded by `query::fold` and as typed. Every
/// piece ends in a newline, which no word can span.
#[derive(Default)]
struct Text {
    folded: String,
    typed: String,
}

struct Session {
    /// Its title and recap.
    heading: Text,
    /// The sources of its own thread.
    sources: Vec<Vec<u8>>,
}

impl Said {
    /// Brings the text up to date with what `connection` reads now. Costs one
    /// pragma when nothing was committed since the last call.
    pub(super) fn load(&mut self, connection: &Connection) -> Result<(), Cause> {
        // One read transaction, so the version and every row agree.
        let transaction = connection.unchecked_transaction()?;
        let version = transaction.query_row("PRAGMA data_version", [], |row| row.get(0))?;
        if self.version == Some(version) {
            return Ok(());
        }
        let mut sessions = headings(&transaction)?;
        let mut loaded = std::mem::take(&mut self.sources);
        let mut statement = transaction.prepare(&format!(
            r#"SELECT threads.provider, threads.session_id, sources.path, sources.dev,
                sources.ino, sources.size, sources.mtime_ns, sources."offset",
                sources.parser_version, sources.fold_version
            FROM threads
            JOIN sources ON sources.provider = threads.provider
                AND sources.thread = threads.thread
            WHERE {OWN_THREAD}"#
        ))?;
        let mut rows = statement.query([])?;
        while let Some(row) = rows.next()? {
            let Some(session) = sessions.get_mut(&key_from_row(row)?) else {
                continue;
            };
            let path: Vec<u8> = row.get(2)?;
            let mut stamp = Stamp::default();
            for (column, value) in (3..).zip(&mut stamp) {
                *value = row.get(column)?;
            }
            let text = match loaded.remove(&path) {
                Some((old, text)) if old == stamp => text,
                _ => said_in(&transaction, &path)?,
            };
            session.sources.push(path.clone());
            self.sources.insert(path, (stamp, text));
        }
        self.sessions = sessions;
        self.version = Some(version);
        Ok(())
    }

    /// Which of `candidates` contain `word` in their said text.
    pub(super) fn matching(
        &self,
        word: &Word,
        candidates: &HashSet<SessionKey>,
    ) -> HashSet<SessionKey> {
        let needle = Finder::new(word.as_typed().unwrap_or(word.key()));
        let holds = |text: &Text| {
            let text = match word.as_typed() {
                Some(_) => &text.typed,
                None => &text.folded,
            };
            needle.find(text.as_bytes()).is_some()
        };
        candidates
            .iter()
            .filter(|key| {
                self.sessions.get(key).is_some_and(|session| {
                    holds(&session.heading)
                        || session
                            .sources
                            .iter()
                            .any(|path| self.sources.get(path).is_some_and(|(_, text)| holds(text)))
                })
            })
            .cloned()
            .collect()
    }
}

/// Every session with its title and recap, and no sources yet.
fn headings(connection: &Connection) -> Result<HashMap<SessionKey, Session>, Cause> {
    let mut statement = connection
        .prepare("SELECT provider, id, title, title_fold, recap, recap_fold FROM sessions")?;
    let sessions = statement.query_map([], |row| {
        let title: String = row.get(2)?;
        let title_fold: String = row.get(3)?;
        let recap: Option<String> = row.get(4)?;
        let recap_fold: Option<String> = row.get(5)?;
        let heading = Text {
            folded: format!("{title_fold}\n{}\n", recap_fold.unwrap_or_default()),
            typed: format!("{title}\n{}\n", recap.unwrap_or_default()),
        };
        let session = Session {
            heading,
            sources: Vec::new(),
        };
        Ok((key_from_row(row)?, session))
    })?;
    Ok(sessions.collect::<Result<_, _>>()?)
}

/// What the person and the assistant said in the source at `path`.
fn said_in(connection: &Connection, path: &[u8]) -> Result<Text, Cause> {
    let mut statement = connection.prepare_cached(
        "SELECT kind, text FROM documents
        WHERE source_path = ?1 AND kind IN ('said', 'said as typed')
        ORDER BY id",
    )?;
    let mut rows = statement.query(params![path])?;
    let mut text = Text::default();
    while let Some(row) = rows.next()? {
        let piece = row.get_ref(1)?.as_str()?;
        match row.get_ref(0)?.as_str()? {
            "said" => text.folded.push_str(piece),
            _ => text.typed.push_str(piece),
        }
    }
    Ok(text)
}
