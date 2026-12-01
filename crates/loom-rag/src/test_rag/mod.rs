//! Test namespaces and step binding (DRAG-134; contract `proto/test_rag.json`).
//!
//! `test_rag.index` stores the test chunks dendrite-core extracts (`proto/test_extract.json`) in three
//! namespaces under `<index dir>/test_rag`: one Tantivy index (the code tokenizer splits camelCase and
//! snake_case) and the chunks with their vectors. `test_rag.bind` binds each test step to a helper: an exact
//! or near-exact match of the normalized step wins at once; otherwise BM25 and dense recall are fused with
//! RRF, the project's reranker orders the top candidates, and the caller's threshold decides between REUSE
//! and CREATE_NEW. Every layer degrades: no embedder means BM25 only, no reranker means the fused order.

mod bind;
mod normalize;
mod store;
#[cfg(test)]
mod tests;

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

pub use normalize::{normalize, similarity, step_hash};

/// A rag-rs test namespace.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Namespace {
    TestHelpers,
    TestSpecs,
    E2eFixtures,
}

/// One chunk of `extract.tests` (dendrite-core `proto/test_extract.json`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TestChunk {
    pub symbol: String,
    pub kind: String,
    pub signature: String,
    pub doc: String,
    pub import_path: String,
    pub file: String,
    pub line_start: usize,
    pub line_end: usize,
    pub lang: String,
    pub namespace: Namespace,
}

/// What `test_rag.index` stored.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct IndexReport {
    /// Chunks per namespace.
    pub namespaces: BTreeMap<Namespace, usize>,
    /// The embedder that produced vectors, or "none" (BM25 only).
    pub embedder_used: String,
}

/// A step to bind.
#[derive(Debug, Clone, Deserialize)]
pub struct Step {
    pub id: String,
    pub text: String,
    #[serde(default)]
    pub lang: Option<String>,
}

/// The calibrated cutoffs of the caller's fallback rung (DEN-957).
#[derive(Debug, Clone, Copy, PartialEq, Deserialize)]
pub struct Thresholds {
    /// The lowest confidence that still means REUSE.
    pub reuse: f32,
}

impl Default for Thresholds {
    /// Strict until DEN-957 calibrates it: a wrong reuse costs more than a new helper.
    fn default() -> Self {
        Thresholds { reuse: 0.8 }
    }
}

/// `test_rag.bind` parameters (besides the project root).
#[derive(Debug, Clone, Deserialize)]
pub struct BindRequest {
    pub steps: Vec<Step>,
    #[serde(default = "default_top_k")]
    pub top_k: usize,
    #[serde(default)]
    pub thresholds: Thresholds,
    /// Where to look; helpers and fixtures by default (specs serve as examples, not bindings).
    #[serde(default = "default_namespaces")]
    pub namespaces: Vec<Namespace>,
}

fn default_top_k() -> usize {
    25
}

fn default_namespaces() -> Vec<Namespace> {
    vec![Namespace::TestHelpers, Namespace::E2eFixtures]
}

/// A helper a step might reuse.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Candidate {
    pub symbol: String,
    pub kind: String,
    pub signature: String,
    pub import_path: String,
    pub file: String,
    pub line_start: usize,
    pub namespace: Namespace,
    pub score: f32,
}

/// REUSE an existing helper or CREATE_NEW one.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum Decision {
    Reuse,
    CreateNew,
}

/// Which layer decided.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum MatchedBy {
    Exact,
    Fuzzy,
    Reranked,
    Fused,
    None,
}

/// The binding of one step.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct StepBinding {
    pub step_id: String,
    pub normalized_hash: String,
    pub candidates: Vec<Candidate>,
    pub decision: Decision,
    pub confidence: f32,
    pub matched_by: MatchedBy,
}

/// What `test_rag.bind` answers.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct BindReport {
    pub results: Vec<StepBinding>,
    pub embedder_used: String,
    pub reranker_used: String,
    /// True when recall or reranking ran without a model.
    pub degraded: bool,
}
