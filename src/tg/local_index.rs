//! In-memory full-text index for messages the client has already loaded.
//!
//! Tantivy keeps the index off the network path: queries work even when the
//! account is offline. Only message ids are stored, and the application keeps
//! the matching snapshots in its own bounded cache.

use std::sync::Mutex;

use anyhow::{Context as _, Result};
use tantivy::collector::TopDocs;
use tantivy::query::QueryParser;
use tantivy::schema::TantivyDocument;
use tantivy::schema::{Field, Schema, Value as _, INDEXED, STORED, TEXT};
use tantivy::{Index, IndexWriter, Term};

use super::MessageInfo;

/// Memory budget for the writer; small because the index holds only ids and text.
const WRITER_BUDGET: usize = 15 * 1024 * 1024;

/// Thread-safe owner of a Tantivy index and its writer.
pub struct LocalIndex {
    index: Index,
    writer: Mutex<IndexWriter<TantivyDocument>>,
    id_field: Field,
    text_field: Field,
}

impl LocalIndex {
    /// Create a fresh in-memory index with an `id` and a `text` field.
    ///
    /// # Errors
    ///
    /// Returns an error when the writer cannot be opened.
    pub fn new() -> Result<Self> {
        let mut schema = Schema::builder();
        let id_field = schema.add_i64_field("id", INDEXED | STORED);
        let text_field = schema.add_text_field("text", TEXT | STORED);
        let index = Index::create_in_ram(schema.build());
        let writer = index
            .writer(WRITER_BUDGET)
            .context("open local index writer")?;
        Ok(Self {
            index,
            writer: Mutex::new(writer),
            id_field,
            text_field,
        })
    }

    /// Add one message. Optimistic bubbles get skipped by the caller.
    ///
    /// # Errors
    ///
    /// Returns an error when the document cannot be written or committed.
    pub fn add(&self, message: &MessageInfo) -> Result<()> {
        if message.id <= 0 {
            return Ok(());
        }
        let mut document = TantivyDocument::default();
        document.add_i64(self.id_field, i64::from(message.id));
        document.add_text(self.text_field, &message.text);
        let mut writer = self.writer.lock().expect("local index writer poisoned");
        writer
            .add_document(document)
            .context("add local index document")?;
        writer.commit().context("commit local index")?;
        Ok(())
    }

    /// Remove a deleted message from the index.
    pub fn remove(&self, msg_id: i32) {
        let mut writer = self.writer.lock().expect("local index writer poisoned");
        let _ = writer.delete_term(Term::from_field_i64(self.id_field, i64::from(msg_id)));
        let _ = writer.commit();
    }

    /// Return message ids matching `query`, best match first.
    ///
    /// # Errors
    ///
    /// Returns an error when the query is malformed or the index cannot be read.
    pub fn search(&self, query: &str, limit: usize) -> Result<Vec<i32>> {
        let reader = self.index.reader().context("open local index reader")?;
        let searcher = reader.searcher();
        let parser = QueryParser::for_index(&self.index, vec![self.text_field]);
        let parsed = parser
            .parse_query(query)
            .context("parse local search query")?;
        let top = searcher
            .search(&parsed, &TopDocs::with_limit(limit))
            .context("search local index")?;
        let mut ids = Vec::with_capacity(top.len());
        for (_, address) in top {
            let document = searcher
                .doc::<TantivyDocument>(address)
                .context("read local index document")?;
            if let Some(value) = document.get_first(self.id_field) {
                if let Some(id) = value.as_i64() {
                    ids.push(id as i32);
                }
            }
        }
        Ok(ids)
    }
}

#[cfg(test)]
mod tests;
