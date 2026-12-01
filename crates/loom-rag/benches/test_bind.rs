//! `test_rag.bind` latency (DRAG-134 AC-3): 10 steps, top_k 25, over 600 helper chunks, with the candle
//! cross-encoder (`BAAI/bge-reranker-base`) when built with `candle`:
//!
//!     cargo bench -p loom-rag --features testutil,candle --bench test_bind
//!
//! Without `candle` it measures the degraded path (no reranker). Results: `eval/RESULTS.md` § Test binding.

use std::hint::black_box;

use criterion::{Criterion, criterion_group, criterion_main};
use loom_rag::engine::{Config, Engine};
use loom_rag::rerank::RerankBackend;
use loom_rag::test_rag::{BindRequest, Namespace, Step, TestChunk, Thresholds};
use loom_rag::testutil::HashEmbedder;

const HELPERS: usize = 600;
const VERBS: [&str; 6] = ["create", "delete", "login", "seed", "open", "submit"];
const NOUNS: [&str; 10] = [
    "user", "order", "invoice", "page", "form", "table", "admin", "report", "cart", "token",
];

fn helpers() -> Vec<TestChunk> {
    (0..HELPERS)
        .map(|i| {
            let (verb, noun) = (VERBS[i % VERBS.len()], NOUNS[(i / VERBS.len()) % NOUNS.len()]);
            let symbol = format!("{verb}_{noun}_{i}");
            TestChunk {
                signature: format!("pub fn {symbol}(ctx: &Ctx)"),
                doc: format!("{verb} a {noun} for test case {i}"),
                kind: "helper".into(),
                import_path: "common".into(),
                file: format!("tests/common/h{}.rs", i / 20),
                line_start: 1 + i % 20 * 10,
                line_end: 9 + i % 20 * 10,
                lang: "rust".into(),
                namespace: Namespace::TestHelpers,
                symbol,
            }
        })
        .collect()
}

fn steps() -> Vec<Step> {
    (0..10)
        .map(|i| Step {
            id: format!("s{i}"),
            text: format!(
                "when the tester wants to {} several {} records quickly",
                VERBS[i % 6],
                NOUNS[i]
            ),
            lang: None,
        })
        .collect()
}

fn bind(c: &mut Criterion) {
    let dir = tempfile::tempdir().expect("tempdir");
    let mut cfg = Config::default();
    if RerankBackend::Candle.compiled() {
        cfg.rerank.backend = RerankBackend::Candle;
    }
    let engine =
        Engine::open_with_embedder(dir.path(), cfg, Some(Box::new(HashEmbedder::new()))).expect("open");
    engine.test_index(helpers()).expect("index");
    let req = BindRequest {
        steps: steps(),
        top_k: 25,
        thresholds: Thresholds::default(),
        namespaces: vec![Namespace::TestHelpers],
    };
    let name = if RerankBackend::Candle.compiled() {
        "bind_10_steps_top25_candle_rerank"
    } else {
        "bind_10_steps_top25_no_rerank"
    };
    c.bench_function(name, |b| {
        b.iter(|| black_box(engine.test_bind(&req).expect("bind")))
    });
}

criterion_group! {
    name = benches;
    config = Criterion::default().sample_size(10);
    targets = bind
}
criterion_main!(benches);
