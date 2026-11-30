//! `test_rag.bind`: exact and near-exact matches first, then BM25 ⊕ dense recall (RRF), reranking and the
//! caller's threshold.

use std::collections::HashMap;

use super::store::{self, Entry};
use super::{
    BindReport, BindRequest, Candidate, Decision, MatchedBy, StepBinding, Thresholds, normalize, similarity,
    step_hash,
};
use crate::bm25::Bm25Params;
use crate::engine::{Engine, Result};
use crate::fusion::rrf;
use crate::lexical::{LexicalIndex, code_terms};
use crate::rank::cosine;

/// RRF's rank constant.
const RRF_K: f32 = 60.0;
/// How many fused candidates the cross-encoder scores; the rest keep their fused order behind them.
const RERANK_WINDOW: usize = 10;
/// The similarity of the normalized step to a helper's name, doc or step pattern that counts as a match.
const FUZZY_MATCH: f32 = 0.9;

/// The stored chunks a request searches, by id, and the lexical index over all of them.
struct Pool<'a> {
    entries: HashMap<&'a str, &'a Entry>,
    lexical: &'a LexicalIndex,
}

impl Engine {
    /// Binds every step of `req` to a helper of the indexed test namespaces.
    pub fn test_bind(&self, req: &BindRequest) -> Result<BindReport> {
        let dir = store::dir(self);
        let entries = store::load(&dir)?;
        let lexical = store::lexical(&dir)?;
        let pool = Pool {
            entries: entries
                .iter()
                .filter(|e| req.namespaces.contains(&e.chunk.namespace))
                .map(|e| (e.id.as_str(), e))
                .collect(),
            lexical: &lexical,
        };
        let dense = self.embedder.is_some() && entries.iter().any(|e| e.vector.is_some());
        let results = req
            .steps
            .iter()
            .map(|s| self.bind_step(&pool, &s.id, &s.text, req.top_k, req.thresholds))
            .collect::<Result<_>>()?;
        Ok(BindReport {
            results,
            embedder_used: self
                .embedder
                .as_ref()
                .filter(|_| dense)
                .map_or("none".into(), |e| e.model_id().to_string()),
            reranker_used: if self.reranker.is_some() {
                "cross-encoder"
            } else {
                "none"
            }
            .into(),
            degraded: !dense || self.reranker.is_none(),
        })
    }

    fn bind_step(
        &self,
        pool: &Pool,
        id: &str,
        text: &str,
        top_k: usize,
        t: Thresholds,
    ) -> Result<StepBinding> {
        let step = normalize(text);
        let binding = |candidates: Vec<Candidate>, confidence: f32, matched_by: MatchedBy| StepBinding {
            step_id: id.to_string(),
            normalized_hash: step_hash(text),
            decision: if !candidates.is_empty() && confidence >= t.reuse {
                Decision::Reuse
            } else {
                Decision::CreateNew
            },
            candidates,
            confidence,
            matched_by,
        };
        if let Some((entry, score)) = best_match(pool, &step) {
            let by = if score >= 1.0 {
                MatchedBy::Exact
            } else {
                MatchedBy::Fuzzy
            };
            return Ok(binding(vec![candidate(entry, score)], score, by));
        }
        let fused = self.recall(pool, &step, top_k)?;
        let mut candidates: Vec<Candidate> = fused
            .iter()
            .filter_map(|(id, score)| pool.entries.get(id.as_str()).map(|e| candidate(e, *score)))
            .collect();
        if candidates.is_empty() {
            return Ok(binding(candidates, 0.0, MatchedBy::None));
        }
        let top_text = pool
            .entries
            .get(fused[0].0.as_str())
            .map(|e| e.text())
            .unwrap_or_default();
        let (confidence, by) = self.rerank_candidates(&step, &top_text, &mut candidates)?;
        Ok(binding(candidates, confidence, by))
    }

    /// BM25 and dense top-k fused with RRF.
    fn recall(&self, pool: &Pool, step: &str, top_k: usize) -> Result<Vec<(String, f32)>> {
        let in_pool = |hits: Vec<(String, f32)>| -> Vec<(String, f32)> {
            hits.into_iter()
                .filter(|(id, _)| pool.entries.contains_key(id.as_str()))
                .take(top_k)
                .collect()
        };
        let lexical = in_pool(pool.lexical.search(step, top_k * 4, &Bm25Params::default())?);
        let dense = in_pool(self.dense_recall(pool, step)?);
        let mut fused = rrf(&[(1.0, &lexical), (1.0, &dense)], RRF_K);
        fused.truncate(top_k);
        Ok(fused)
    }

    /// Entries by cosine similarity to the step, best first; empty without an embedder.
    fn dense_recall(&self, pool: &Pool, step: &str) -> Result<Vec<(String, f32)>> {
        let Some(embedder) = &self.embedder else {
            return Ok(Vec::new());
        };
        let query = embedder.embed_query(step)?;
        let mut scored: Vec<(String, f32)> = pool
            .entries
            .values()
            .filter_map(|e| e.vector.as_ref().map(|v| (e.id.clone(), cosine(&query, v))))
            .collect();
        scored.sort_by(|a, b| b.1.total_cmp(&a.1).then_with(|| a.0.cmp(&b.0)));
        Ok(scored)
    }

    /// Orders the candidates by the reranker's probability; without one, the fused order stands and the
    /// confidence is the top candidate's (`top_text`) lexical overlap with the step.
    fn rerank_candidates(
        &self,
        step: &str,
        top_text: &str,
        candidates: &mut [Candidate],
    ) -> Result<(f32, MatchedBy)> {
        let Some(reranker) = &self.reranker else {
            return Ok((overlap(step, top_text), MatchedBy::Fused));
        };
        let window = candidates.len().min(RERANK_WINDOW);
        let docs: Vec<String> = candidates[..window]
            .iter()
            .map(|c| format!("{}\n{}", c.signature, c.import_path))
            .collect();
        let scores = reranker.rerank(step, &docs)?;
        for (c, s) in candidates.iter_mut().zip(scores) {
            c.score = reranker.probability(s);
        }
        candidates[..window].sort_by(|a, b| b.score.total_cmp(&a.score));
        Ok((candidates[0].score, MatchedBy::Reranked))
    }
}

/// The entry whose name, doc or step pattern is closest to the step, when it is close enough.
fn best_match<'a>(pool: &Pool<'a>, step: &str) -> Option<(&'a Entry, f32)> {
    let mut best: Option<(&Entry, f32)> = None;
    for e in pool.entries.values() {
        let score = keys(e).iter().map(|k| similarity(step, k)).fold(0.0, f32::max);
        if score >= FUZZY_MATCH && best.is_none_or(|(b, s)| score > s || (score == s && e.id < b.id)) {
            best = Some((e, score));
        }
    }
    best
}

/// What a step may equal: the helper's name as words, its doc, and the quoted pattern of a step definition.
fn keys(e: &Entry) -> Vec<String> {
    // code_terms emits the whole identifier, then its parts when it has several.
    let terms = code_terms(&e.chunk.symbol);
    let words = if terms.len() > 1 { &terms[1..] } else { &terms[..] };
    let mut keys = vec![words.join(" ")];
    if !e.chunk.doc.is_empty() {
        keys.push(normalize(&e.chunk.doc));
    }
    if let Some(pattern) = e.chunk.signature.split('"').nth(1) {
        keys.push(normalize(pattern));
    }
    keys
}

/// The share of the step's code terms that `text` contains.
fn overlap(step: &str, text: &str) -> f32 {
    let wanted = code_terms(step);
    if wanted.is_empty() {
        return 0.0;
    }
    let have: Vec<String> = code_terms(text);
    wanted.iter().filter(|t| have.contains(t)).count() as f32 / wanted.len() as f32
}

fn candidate(e: &Entry, score: f32) -> Candidate {
    let c = &e.chunk;
    Candidate {
        symbol: c.symbol.clone(),
        kind: c.kind.clone(),
        signature: c.signature.clone(),
        import_path: c.import_path.clone(),
        file: c.file.clone(),
        line_start: c.line_start,
        namespace: c.namespace,
        score,
    }
}
