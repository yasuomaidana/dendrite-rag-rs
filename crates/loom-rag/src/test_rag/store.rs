//! Where the test namespaces live: `<index dir>/test_rag/chunks.json` and a Tantivy index beside it.

use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use super::{IndexReport, TestChunk};
use crate::chunk::Chunk;
use crate::engine::{Engine, Result};
use crate::lang::Lang;
use crate::lexical::LexicalIndex;

/// A stored chunk: its id, the chunk and its vector when an embedder ran.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub(crate) struct Entry {
    pub id: String,
    pub chunk: TestChunk,
    pub vector: Option<Vec<f32>>,
}

impl Entry {
    fn new(chunk: TestChunk) -> Self {
        let key = format!("{}\0{}\0{}", chunk.file, chunk.symbol, chunk.line_start);
        Entry {
            id: blake3::hash(key.as_bytes()).to_hex()[..32].to_string(),
            chunk,
            vector: None,
        }
    }

    /// What BM25, the embedder and the reranker read: signature, doc and import path.
    pub fn text(&self) -> String {
        let c = &self.chunk;
        format!("{}\n{}\n{}", c.signature, c.doc, c.import_path)
    }
}

pub(crate) fn dir(engine: &Engine) -> PathBuf {
    engine.dir.join("test_rag")
}

/// The stored chunks; none when nothing was indexed yet.
pub(crate) fn load(dir: &Path) -> Result<Vec<Entry>> {
    match std::fs::read(dir.join("chunks.json")) {
        Ok(bytes) => Ok(serde_json::from_slice(&bytes).map_err(anyhow::Error::from)?),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(Vec::new()),
        Err(e) => Err(e.into()),
    }
}

pub(crate) fn lexical(dir: &Path) -> Result<LexicalIndex> {
    Ok(LexicalIndex::open(&dir.join("lexical"))?)
}

impl Engine {
    /// `test_rag.index`: replaces the namespaces `chunks` cover with `chunks`; other namespaces stay.
    pub fn test_index(&self, chunks: Vec<TestChunk>) -> Result<IndexReport> {
        let dir = dir(self);
        let replaced: Vec<_> = chunks.iter().map(|c| c.namespace).collect();
        let mut entries: Vec<Entry> = load(&dir)?
            .into_iter()
            .filter(|e| !replaced.contains(&e.chunk.namespace))
            .collect();
        let mut fresh: Vec<Entry> = chunks.into_iter().map(Entry::new).collect();
        let embedder_used = self.embed_entries(&mut fresh);
        entries.extend(fresh);
        let index = lexical(&dir)?;
        let mut writer = index.writer()?;
        writer.clear()?;
        for e in &entries {
            writer.add(&lexical_chunk(e))?;
        }
        writer.commit()?;
        std::fs::write(
            dir.join("chunks.json"),
            serde_json::to_vec(&entries).expect("plain data"),
        )?;
        let mut namespaces = std::collections::BTreeMap::new();
        for e in &entries {
            *namespaces.entry(e.chunk.namespace).or_insert(0) += 1;
        }
        Ok(IndexReport {
            namespaces,
            embedder_used,
        })
    }

    /// Embeds the entries with the project's embedder; returns its model, or "none" when there is none or it
    /// failed (the entries then stay BM25-only).
    fn embed_entries(&self, entries: &mut [Entry]) -> String {
        let Some(embedder) = &self.embedder else {
            return "none".into();
        };
        let texts: Vec<String> = entries.iter().map(Entry::text).collect();
        match embedder.embed_documents(&texts) {
            Ok(vectors) => {
                for (e, v) in entries.iter_mut().zip(vectors) {
                    e.vector = Some(v);
                }
                embedder.model_id().to_string()
            }
            Err(_) => "none".into(),
        }
    }
}

/// The entry as a lexical document: the symbol is boosted like a code symbol.
fn lexical_chunk(e: &Entry) -> Chunk {
    let content = e.text();
    Chunk {
        id: e.id.clone(),
        content_hash: e.id.clone(),
        path: e.chunk.file.clone(),
        lang: Lang::Text,
        start_byte: 0,
        end_byte: content.len(),
        start_line: e.chunk.line_start,
        end_line: e.chunk.line_end,
        scope: Vec::new(),
        symbols: vec![e.chunk.symbol.clone()],
        refs: Vec::new(),
        calls: Vec::new(),
        method_calls: Vec::new(),
        content,
        context: None,
    }
}
