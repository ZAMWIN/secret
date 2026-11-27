//! Bounded offline search over messages already loaded by this session.

use std::collections::VecDeque;
use std::sync::Mutex;

use anyhow::{anyhow, Context as _, Result};
use tantivy::collector::TopDocs;
use tantivy::query::{BooleanQuery, Occur, QueryParser, TermQuery};
use tantivy::schema::{
    Field, IndexRecordOption, Schema, TantivyDocument, Value as _, INDEXED, STORED, STRING, TEXT,
};
use tantivy::{Index, IndexWriter, Term};

use super::{MessageInfo, PeerId};

const WRITER_BUDGET: usize = 15 * 1024 * 1024;
const MESSAGE_LIMIT: usize = 2_000;

/// All methods perform synchronous work and must run on the blocking pool.
pub struct LocalIndex {
    index: Index,
    data: Mutex<LocalData>,
    key: Field,
    peer: Field,
    id: Field,
    text: Field,
}

struct LocalData {
    writer: IndexWriter<TantivyDocument>,
    messages: VecDeque<(PeerId, MessageInfo)>,
}

impl LocalIndex {
    /// Create an empty index for a single authenticated session.
    pub fn new() -> Result<Self> {
        let mut schema = Schema::builder();
        let key = schema.add_text_field("key", STRING);
        let peer = schema.add_text_field("peer", STRING);
        let id = schema.add_i64_field("id", STORED | INDEXED);
        let text = schema.add_text_field("text", TEXT);
        let index = Index::create_in_ram(schema.build());
        let writer = index
            .writer(WRITER_BUDGET)
            .context("open local index writer")?;
        let data = Mutex::new(LocalData {
            writer,
            messages: VecDeque::new(),
        });
        Ok(Self {
            index,
            data,
            key,
            peer,
            id,
            text,
        })
    }

    fn key(&self, peer: PeerId, id: i32) -> Term {
        Term::from_field_text(self.key, &format!("{}:{id}", peer_key(peer)))
    }

    /// Upsert a batch, evict old snapshots, and commit once.
    pub fn remember(&self, peer: PeerId, messages: Vec<MessageInfo>) -> Result<()> {
        let mut data = self
            .data
            .lock()
            .map_err(|_| anyhow!("local index lock poisoned"))?;
        let LocalData {
            writer,
            messages: cached,
        } = &mut *data;
        let mut changed = false;
        for message in messages.into_iter().filter(|message| message.id > 0) {
            if let Some(row) = cached
                .iter()
                .position(|(p, known)| *p == peer && known.id == message.id)
            {
                if cached[row].1.text == message.text {
                    cached[row].1 = message;
                    continue;
                }
                cached.remove(row);
                writer.delete_term(self.key(peer, message.id));
            }
            let mut document = TantivyDocument::default();
            document.add_text(self.key, format!("{}:{}", peer_key(peer), message.id));
            document.add_text(self.peer, peer_key(peer));
            document.add_i64(self.id, i64::from(message.id));
            document.add_text(self.text, &message.text);
            writer
                .add_document(document)
                .context("add local index document")?;
            cached.push_back((peer, message));
            if cached.len() > MESSAGE_LIMIT {
                if let Some((old_peer, old)) = cached.pop_front() {
                    writer.delete_term(self.key(old_peer, old.id));
                }
            }
            changed = true;
        }
        if changed {
            writer.commit().context("commit local index batch")?;
        }
        Ok(())
    }

    /// Delete a message and its snapshot from this chat.
    pub fn remove(&self, peer: PeerId, id: i32) -> Result<()> {
        let mut data = self
            .data
            .lock()
            .map_err(|_| anyhow!("local index lock poisoned"))?;
        data.writer.delete_term(self.key(peer, id));
        data.writer.commit().context("commit local index removal")?;
        data.messages
            .retain(|(p, message)| *p != peer || message.id != id);
        Ok(())
    }

    /// Apply a protocol deletion without treating a channel ID as account-wide.
    pub fn remove_deleted(&self, scope: super::updates::DeleteScope, ids: &[i32]) -> Result<()> {
        let mut data = self
            .data
            .lock()
            .map_err(|_| anyhow!("local index lock poisoned"))?;
        let LocalData { writer, messages } = &mut *data;
        let mut changed = false;
        for (peer, message) in messages
            .iter()
            .filter(|(peer, message)| scope.matches(*peer) && ids.contains(&message.id))
        {
            writer.delete_term(self.key(*peer, message.id));
            changed = true;
        }
        if changed {
            writer.commit().context("commit live index removal")?;
            messages.retain(|(peer, message)| !(scope.matches(*peer) && ids.contains(&message.id)));
        }
        Ok(())
    }

    /// Return matching snapshots from the requested chat, best match first.
    pub fn search(&self, peer: PeerId, query: &str, limit: usize) -> Result<Vec<MessageInfo>> {
        let data = self
            .data
            .lock()
            .map_err(|_| anyhow!("local index lock poisoned"))?;
        let reader = self.index.reader().context("open local index reader")?;
        let searcher = reader.searcher();
        let parser = QueryParser::for_index(&self.index, vec![self.text]);
        let parsed = parser
            .parse_query(query)
            .context("parse local search query")?;
        let chat = TermQuery::new(
            Term::from_field_text(self.peer, &peer_key(peer)),
            IndexRecordOption::Basic,
        );
        let filter = BooleanQuery::new(vec![(Occur::Must, parsed), (Occur::Must, Box::new(chat))]);
        let top = searcher
            .search(&filter, &TopDocs::with_limit(limit))
            .context("search local index")?;
        let mut results = Vec::with_capacity(top.len());
        for (_, address) in top {
            let document = searcher
                .doc::<TantivyDocument>(address)
                .context("read local index document")?;
            let id = document.get_first(self.id).and_then(|value| value.as_i64());
            if let Some((_, message)) = data
                .messages
                .iter()
                .find(|(p, message)| *p == peer && id == Some(i64::from(message.id)))
            {
                results.push(message.clone());
            }
        }
        Ok(results)
    }
}

fn peer_key(peer: PeerId) -> String {
    peer.bot_api_dialog_id()
        .map_or_else(|| "self".into(), |id| id.to_string())
}

#[cfg(test)]
mod tests;
