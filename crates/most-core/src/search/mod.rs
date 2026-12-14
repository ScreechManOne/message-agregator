//! Unified offline full-text search over messages (package 6).
//!
//! The index is built with Tantivy. Every message is analysed twice, with Russian and with
//! English morphology (Snowball stemmers), so a query for «договор» also finds «договора» and
//! «договором», and «contract» finds «contracts». Filters (sender, service, account,
//! conversation, period, attachments) narrow the text match. Nothing here talks to the
//! network, so search works offline.

use std::path::Path;
use std::sync::Mutex;

use most_types::{
    AccountId, ConversationId, Message, MessageBody, MessageId, SearchHit, SearchQuery,
    ServiceKind, TimestampMs,
};
use serde::{Deserialize, Serialize};
use tantivy::collector::{Count, TopDocs};
use tantivy::query::{AllQuery, BooleanQuery, Occur, Query, QueryParser, RangeQuery, TermQuery};
use tantivy::schema::{
    FAST, Field, INDEXED, IndexRecordOption, STORED, STRING, Schema, TextFieldIndexing,
    TextOptions, Value,
};
use tantivy::snippet::SnippetGenerator;
use tantivy::tokenizer::{
    Language, LowerCaser, RemoveLongFilter, SimpleTokenizer, Stemmer, TextAnalyzer,
};
use tantivy::{Index, IndexReader, IndexWriter, ReloadPolicy, TantivyDocument, Term, doc};

const RU: &str = "most_ru";
const EN: &str = "most_en";
const WRITER_HEAP: usize = 50_000_000;
const DEFAULT_LIMIT: usize = 50;
const SNIPPET_CHARS: usize = 160;

/// Errors of the search index.
#[derive(Debug, thiserror::Error)]
pub enum SearchError {
    /// The underlying Tantivy index failed.
    #[error("search index error: {0}")]
    Index(#[from] tantivy::TantivyError),
    /// The index directory could not be opened.
    #[error("cannot open the search index directory: {0}")]
    Directory(#[from] tantivy::directory::error::OpenDirectoryError),
    /// An I/O error while preparing the index directory.
    #[error("search index I/O error: {0}")]
    Io(#[from] std::io::Error),
    /// The internal writer lock was poisoned by a panic in another thread.
    #[error("search index writer is unavailable")]
    Poisoned,
}

/// Where a message lives; the message itself does not carry its service and account.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MessageContext {
    /// Service of the conversation.
    pub service: ServiceKind,
    /// Account of the conversation.
    pub account: AccountId,
}

#[derive(Debug, Clone, Copy)]
struct Fields {
    message: Field,
    conversation: Field,
    service: Field,
    account: Field,
    contact: Field,
    timestamp: Field,
    has_attachments: Field,
    text: Field,
    text_ru: Field,
    text_en: Field,
}

fn service_key(service: ServiceKind) -> String {
    // The wire name of the service is stable (serde snake_case).
    serde_json::to_value(service)
        .ok()
        .and_then(|v| v.as_str().map(str::to_owned))
        .unwrap_or_default()
}

/// Plain text of a message that goes into the index.
pub fn searchable_text(body: &MessageBody) -> String {
    match body {
        MessageBody::Text { text } => text.clone(),
        MessageBody::Email {
            subject,
            text,
            attachments,
            ..
        } => {
            let mut out = String::new();
            for part in [subject.as_str(), text.as_str()] {
                if !part.is_empty() {
                    out.push_str(part);
                    out.push('\n');
                }
            }
            for a in attachments {
                out.push_str(&a.name);
                out.push('\n');
            }
            out
        }
        MessageBody::Image {
            attachment,
            caption,
        }
        | MessageBody::File {
            attachment,
            caption,
        }
        | MessageBody::Video {
            attachment,
            caption,
            ..
        }
        | MessageBody::Audio {
            attachment,
            caption,
        } => format!(
            "{} {}",
            caption.clone().unwrap_or_default(),
            attachment.name
        ),
        MessageBody::Voice { .. } => String::new(),
        MessageBody::Notice { text, .. } => text.clone(),
    }
}

fn has_attachments(body: &MessageBody) -> bool {
    match body {
        MessageBody::Email { attachments, .. } => !attachments.is_empty(),
        MessageBody::Image { .. }
        | MessageBody::File { .. }
        | MessageBody::Video { .. }
        | MessageBody::Audio { .. }
        | MessageBody::Voice { .. } => true,
        MessageBody::Text { .. } | MessageBody::Notice { .. } => false,
    }
}

/// Full-text index of messages.
pub struct SearchIndex {
    index: Index,
    reader: IndexReader,
    writer: Mutex<IndexWriter>,
    fields: Fields,
}

impl std::fmt::Debug for SearchIndex {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("SearchIndex").finish_non_exhaustive()
    }
}

impl SearchIndex {
    /// Creates an index that lives only in memory (tests, first start).
    pub fn in_ram() -> Result<Self, SearchError> {
        let (schema, fields) = build_schema();
        Self::finish(Index::create_in_ram(schema), fields)
    }

    /// Opens the index stored in `dir`, creating it when the directory is empty.
    pub fn open_in_dir(dir: &Path) -> Result<Self, SearchError> {
        std::fs::create_dir_all(dir)?;
        let (schema, fields) = build_schema();
        let index = Index::open_or_create(tantivy::directory::MmapDirectory::open(dir)?, schema)?;
        Self::finish(index, fields)
    }

    fn finish(index: Index, fields: Fields) -> Result<Self, SearchError> {
        let manager = index.tokenizers();
        for (name, lang) in [(RU, Language::Russian), (EN, Language::English)] {
            manager.register(
                name,
                TextAnalyzer::builder(SimpleTokenizer::default())
                    .filter(RemoveLongFilter::limit(60))
                    .filter(LowerCaser)
                    .filter(Stemmer::new(lang))
                    .build(),
            );
        }
        let reader = index
            .reader_builder()
            .reload_policy(ReloadPolicy::Manual)
            .try_into()?;
        let writer = index.writer(WRITER_HEAP)?;
        Ok(Self {
            index,
            reader,
            writer: Mutex::new(writer),
            fields,
        })
    }

    fn writer(&self) -> Result<std::sync::MutexGuard<'_, IndexWriter>, SearchError> {
        self.writer.lock().map_err(|_| SearchError::Poisoned)
    }

    /// Adds or replaces a message. Call [`commit`](Self::commit) to make it searchable.
    pub fn index_message(
        &self,
        message: &Message,
        ctx: &MessageContext,
    ) -> Result<(), SearchError> {
        let writer = self.writer()?;
        self.add(&writer, message, ctx);
        Ok(())
    }

    /// Adds or replaces many messages and commits once.
    pub fn index_messages<'a>(
        &self,
        messages: impl IntoIterator<Item = (&'a Message, &'a MessageContext)>,
    ) -> Result<(), SearchError> {
        {
            let writer = self.writer()?;
            for (message, ctx) in messages {
                self.add(&writer, message, ctx);
            }
        }
        self.commit()
    }

    fn add(&self, writer: &IndexWriter, message: &Message, ctx: &MessageContext) {
        let f = self.fields;
        writer.delete_term(Term::from_field_text(f.message, message.id.as_str()));
        let text = searchable_text(&message.body);
        let mut d = doc!(
            f.message => message.id.as_str(),
            f.conversation => message.conversation.as_str(),
            f.service => service_key(ctx.service),
            f.account => ctx.account.as_str(),
            f.timestamp => message.timestamp.0,
            f.has_attachments => u64::from(has_attachments(&message.body)),
            f.text => text.as_str(),
            f.text_ru => text.as_str(),
            f.text_en => text.as_str(),
        );
        if let Some(contact) = &message.sender.contact {
            d.add_text(f.contact, contact.as_str());
        }
        // Add errors only on a schema mismatch, which `build_schema` rules out.
        let _ = writer.add_document(d);
    }

    /// Removes a message from the index.
    pub fn remove_message(&self, id: &MessageId) -> Result<(), SearchError> {
        let writer = self.writer()?;
        writer.delete_term(Term::from_field_text(self.fields.message, id.as_str()));
        Ok(())
    }

    /// Removes every message of a conversation.
    pub fn remove_conversation(&self, id: &ConversationId) -> Result<(), SearchError> {
        let writer = self.writer()?;
        writer.delete_term(Term::from_field_text(self.fields.conversation, id.as_str()));
        Ok(())
    }

    /// Makes all pending changes durable and visible to [`search`](Self::search).
    pub fn commit(&self) -> Result<(), SearchError> {
        self.writer()?.commit()?;
        self.reader.reload()?;
        Ok(())
    }

    /// Number of searchable messages.
    pub fn len(&self) -> Result<usize, SearchError> {
        Ok(self.reader.searcher().search(&AllQuery, &Count)?)
    }

    /// Whether the index holds no messages.
    pub fn is_empty(&self) -> Result<bool, SearchError> {
        Ok(self.len()? == 0)
    }

    /// Runs a query. Without text, only the filters apply and the newest messages come first.
    pub fn search(&self, query: &SearchQuery) -> Result<Vec<SearchHit>, SearchError> {
        let f = self.fields;
        let searcher = self.reader.searcher();
        let mut parts: Vec<(Occur, Box<dyn Query>)> = Vec::new();

        let text = query.text.trim();
        let text_query: Option<Box<dyn Query>> = if text.is_empty() {
            None
        } else {
            let mut parser = QueryParser::for_index(&self.index, vec![f.text_ru, f.text_en]);
            parser.set_conjunction_by_default();
            let (q, _ignored_errors) = parser.parse_query_lenient(text);
            Some(q)
        };
        if let Some(q) = &text_query {
            parts.push((Occur::Must, q.box_clone()));
        }
        let term = |field: Field, value: &str| -> Box<dyn Query> {
            Box::new(TermQuery::new(
                Term::from_field_text(field, value),
                IndexRecordOption::Basic,
            ))
        };
        if let Some(c) = &query.from {
            parts.push((Occur::Must, term(f.contact, c.as_str())));
        }
        if let Some(s) = query.service {
            parts.push((Occur::Must, term(f.service, &service_key(s))));
        }
        if let Some(a) = &query.account {
            parts.push((Occur::Must, term(f.account, a.as_str())));
        }
        if let Some(c) = &query.conversation {
            parts.push((Occur::Must, term(f.conversation, c.as_str())));
        }
        if query.after.is_some() || query.before.is_some() {
            let lower = std::ops::Bound::Included(Term::from_field_i64(
                f.timestamp,
                query.after.map_or(i64::MIN, |t| t.0),
            ));
            let upper = match query.before {
                Some(t) => std::ops::Bound::Excluded(Term::from_field_i64(f.timestamp, t.0)),
                None => std::ops::Bound::Unbounded,
            };
            parts.push((
                Occur::Must,
                Box::new(RangeQuery::new(lower, upper)) as Box<dyn Query>,
            ));
        }
        if let Some(want) = query.has_attachments {
            parts.push((
                Occur::Must,
                Box::new(TermQuery::new(
                    Term::from_field_u64(f.has_attachments, u64::from(want)),
                    IndexRecordOption::Basic,
                )),
            ));
        }
        if parts.is_empty() {
            parts.push((Occur::Must, Box::new(AllQuery)));
        }
        let full = BooleanQuery::new(parts);

        let limit = query.limit.map_or(DEFAULT_LIMIT, |l| l as usize);
        let offset = query.offset.unwrap_or(0) as usize;
        let top = if text_query.is_some() {
            TopDocs::with_limit(limit.max(1)).and_offset(offset)
        } else {
            // No text: newest first.
            return self.newest_first(&searcher, &full, limit, offset);
        };
        let docs = searcher.search(&full, &top)?;

        let snippet_ru = match &text_query {
            Some(q) => Some(SnippetGenerator::create(&searcher, q.as_ref(), f.text_ru)?),
            None => None,
        };
        let snippet_en = match &text_query {
            Some(q) => Some(SnippetGenerator::create(&searcher, q.as_ref(), f.text_en)?),
            None => None,
        };
        let mut hits = Vec::with_capacity(docs.len());
        for (score, addr) in docs {
            let d: TantivyDocument = searcher.doc(addr)?;
            let mut hit = self.hit_from(&d, score);
            let stored = stored_text(&d, f.text);
            let mut snippet = String::new();
            for generator in [&snippet_ru, &snippet_en].into_iter().flatten() {
                let s = generator.snippet(&stored);
                if !s.is_empty() {
                    snippet = s.fragment().to_owned();
                    break;
                }
            }
            hit.snippet = if snippet.is_empty() {
                truncate(&stored)
            } else {
                snippet
            };
            hits.push(hit);
        }
        Ok(hits)
    }

    fn newest_first(
        &self,
        searcher: &tantivy::Searcher,
        query: &dyn Query,
        limit: usize,
        offset: usize,
    ) -> Result<Vec<SearchHit>, SearchError> {
        let top = TopDocs::with_limit(limit.max(1))
            .and_offset(offset)
            .order_by_fast_field::<i64>("timestamp", tantivy::Order::Desc);
        let docs = searcher.search(query, &top)?;
        let mut hits = Vec::with_capacity(docs.len());
        for (_ts, addr) in docs {
            let d: TantivyDocument = searcher.doc(addr)?;
            let mut hit = self.hit_from(&d, 0.0);
            hit.snippet = truncate(&stored_text(&d, self.fields.text));
            hits.push(hit);
        }
        Ok(hits)
    }

    fn hit_from(&self, d: &TantivyDocument, score: f32) -> SearchHit {
        let f = self.fields;
        let text = |field: Field| {
            d.get_first(field)
                .and_then(|v| v.as_str())
                .unwrap_or_default()
                .to_owned()
        };
        let service = serde_json::from_value(serde_json::Value::String(text(f.service)))
            .unwrap_or(ServiceKind::Email);
        SearchHit {
            conversation: ConversationId::new(text(f.conversation)),
            message: MessageId::new(text(f.message)),
            service,
            snippet: String::new(),
            timestamp: TimestampMs(
                d.get_first(f.timestamp)
                    .and_then(|v| v.as_i64())
                    .unwrap_or_default(),
            ),
            score,
        }
    }
}

fn stored_text(d: &TantivyDocument, field: Field) -> String {
    d.get_first(field)
        .and_then(|v| v.as_str())
        .unwrap_or_default()
        .to_owned()
}

fn truncate(text: &str) -> String {
    let flat = text.split_whitespace().collect::<Vec<_>>().join(" ");
    if flat.chars().count() <= SNIPPET_CHARS {
        flat
    } else {
        let cut: String = flat.chars().take(SNIPPET_CHARS).collect();
        format!("{cut}…")
    }
}

fn build_schema() -> (Schema, Fields) {
    let mut b = Schema::builder();
    let analyzed = |name: &str| {
        TextOptions::default().set_indexing_options(
            TextFieldIndexing::default()
                .set_tokenizer(name)
                .set_index_option(IndexRecordOption::WithFreqsAndPositions),
        )
    };
    let fields = Fields {
        message: b.add_text_field("message", STRING | STORED),
        conversation: b.add_text_field("conversation", STRING | STORED),
        service: b.add_text_field("service", STRING | STORED),
        account: b.add_text_field("account", STRING),
        contact: b.add_text_field("contact", STRING),
        timestamp: b.add_i64_field("timestamp", INDEXED | STORED | FAST),
        has_attachments: b.add_u64_field("has_attachments", INDEXED),
        text: b.add_text_field("text", STORED),
        text_ru: b.add_text_field("text_ru", analyzed(RU)),
        text_en: b.add_text_field("text_en", analyzed(EN)),
    };
    (b.build(), fields)
}

#[cfg(test)]
mod tests;
