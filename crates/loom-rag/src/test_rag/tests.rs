use std::sync::atomic::Ordering;

use rstest::{fixture, rstest};

use super::*;
use crate::embed;
use crate::engine::Config;
use crate::engine::Engine;
use crate::rerank::Reranker;
use crate::testutil::HashEmbedder;

fn chunk(symbol: &str, signature: &str, doc: &str, namespace: Namespace) -> TestChunk {
    TestChunk {
        symbol: symbol.into(),
        kind: "helper".into(),
        signature: signature.into(),
        doc: doc.into(),
        import_path: "common".into(),
        file: format!("tests/common/{symbol}.rs"),
        line_start: 3,
        line_end: 9,
        lang: "rust".into(),
        namespace,
    }
}

fn helpers() -> Vec<TestChunk> {
    vec![
        chunk(
            "login_as_admin",
            "pub fn login_as_admin(page: &Page)",
            "Signs in with the admin account.",
            Namespace::TestHelpers,
        ),
        chunk(
            "a_user_named",
            "#[given(\"a user named {name}\")] fn a_user_named(name: String)",
            "",
            Namespace::TestHelpers,
        ),
        chunk(
            "seed_orders_table",
            "pub fn seed_orders_table(db: &Db, rows: usize)",
            "Inserts order rows into the database.",
            Namespace::TestHelpers,
        ),
        chunk("LoginPage", "export class LoginPage", "", Namespace::E2eFixtures),
        chunk("logs in", "test(\"logs in\")", "", Namespace::TestSpecs),
    ]
}

/// Scores a document by how many of the query's words it contains, as a probability.
struct WordReranker;

impl Reranker for WordReranker {
    fn rerank(&self, query: &str, documents: &[String]) -> embed::Result<Vec<f32>> {
        let words: Vec<&str> = query.split_whitespace().collect();
        Ok(documents
            .iter()
            .map(|d| {
                words.iter().filter(|w| d.to_lowercase().contains(*w)).count() as f32 / words.len() as f32
            })
            .collect())
    }
}

#[fixture]
fn dir() -> tempfile::TempDir {
    tempfile::tempdir().unwrap()
}

fn engine(dir: &tempfile::TempDir, embedder: bool, reranker: bool) -> Engine {
    let e: Option<Box<dyn embed::Embedder>> = if embedder {
        Some(Box::new(HashEmbedder::new()))
    } else {
        None
    };
    let mut engine = Engine::open_with_embedder(dir.path(), Config::default(), e).unwrap();
    if reranker {
        engine.reranker = Some(Box::new(WordReranker));
    }
    engine.test_index(helpers()).unwrap();
    engine
}

fn bind(engine: &Engine, text: &str, reuse: f32) -> BindReport {
    let req = BindRequest {
        steps: vec![Step {
            id: "s1".into(),
            text: text.into(),
            lang: None,
        }],
        top_k: 25,
        thresholds: Thresholds { reuse },
        namespaces: vec![Namespace::TestHelpers, Namespace::E2eFixtures],
    };
    engine.test_bind(&req).unwrap()
}

#[rstest]
#[case::step_pattern(
    "Given a user named {name}",
    "a_user_named",
    MatchedBy::Exact,
    Decision::Reuse
)]
#[case::helper_name("When login as admin", "login_as_admin", MatchedBy::Exact, Decision::Reuse)]
#[case::doc(
    "then signs in with the admin account",
    "login_as_admin",
    MatchedBy::Exact,
    Decision::Reuse
)]
#[case::near_doc(
    "signs in with the admin acount",
    "login_as_admin",
    MatchedBy::Fuzzy,
    Decision::Reuse
)]
#[case::reranked(
    "fill the orders table with rows",
    "seed_orders_table",
    MatchedBy::Reranked,
    Decision::Reuse
)]
#[case::weak_match(
    "open the reports page",
    "login_as_admin",
    MatchedBy::Reranked,
    Decision::CreateNew
)]
fn binds_with_every_layer(
    dir: tempfile::TempDir,
    #[case] text: &str,
    #[case] symbol: &str,
    #[case] by: MatchedBy,
    #[case] decision: Decision,
) {
    let report = bind(&engine(&dir, true, true), text, 0.4);
    let r = &report.results[0];
    assert_eq!(
        (r.candidates[0].symbol.as_str(), r.matched_by, r.decision),
        (symbol, by, decision),
        "{r:?}"
    );
    assert_eq!(r.normalized_hash, step_hash(text));
    assert_eq!(
        (
            report.embedder_used.as_str(),
            report.reranker_used.as_str(),
            report.degraded
        ),
        ("hash-64", "cross-encoder", false)
    );
}

#[rstest]
#[case::bm25_only(false, false, "fill the orders table with rows", MatchedBy::Fused, true)]
#[case::dense_without_reranker(true, false, "fill the orders table with rows", MatchedBy::Fused, true)]
#[case::reranker_without_dense(false, true, "fill the orders table with rows", MatchedBy::Reranked, true)]
fn degrades_without_models(
    dir: tempfile::TempDir,
    #[case] embedder: bool,
    #[case] reranker: bool,
    #[case] text: &str,
    #[case] by: MatchedBy,
    #[case] degraded: bool,
) {
    let report = bind(&engine(&dir, embedder, reranker), text, 0.6);
    let r = &report.results[0];
    assert_eq!(
        (r.candidates[0].symbol.as_str(), r.matched_by, report.degraded),
        ("seed_orders_table", by, degraded),
        "{r:?}"
    );
}

#[rstest]
fn nothing_found_is_create_new(dir: tempfile::TempDir) {
    let r = &bind(&engine(&dir, false, false), "zzz qqq", 0.0).results[0];
    assert_eq!(
        (r.candidates.len(), r.decision, r.matched_by, r.confidence),
        (0, Decision::CreateNew, MatchedBy::None, 0.0)
    );
}

#[rstest]
fn specs_are_searched_only_when_asked(dir: tempfile::TempDir) {
    let e = engine(&dir, false, false);
    let mut req = BindRequest {
        steps: vec![Step {
            id: "s".into(),
            text: "logs in".into(),
            lang: Some("ts".into()),
        }],
        top_k: 5,
        thresholds: Thresholds::default(),
        namespaces: vec![Namespace::TestSpecs],
    };
    assert_eq!(
        e.test_bind(&req).unwrap().results[0].candidates[0].namespace,
        Namespace::TestSpecs
    );
    req.namespaces = vec![Namespace::TestHelpers];
    assert!(
        e.test_bind(&req).unwrap().results[0]
            .candidates
            .iter()
            .all(|c| c.namespace == Namespace::TestHelpers)
    );
}

#[rstest]
fn reindexing_replaces_only_the_namespaces_given(dir: tempfile::TempDir) {
    let e = engine(&dir, true, false);
    let report = e
        .test_index(vec![chunk(
            "only_spec",
            "test(\"only\")",
            "",
            Namespace::TestSpecs,
        )])
        .unwrap();
    let want: std::collections::BTreeMap<_, _> = [
        (Namespace::TestHelpers, 3),
        (Namespace::TestSpecs, 1),
        (Namespace::E2eFixtures, 1),
    ]
    .into();
    assert_eq!(
        (report.namespaces, report.embedder_used.as_str()),
        (want, "hash-64")
    );
}

#[rstest]
fn a_failing_embedder_leaves_bm25(dir: tempfile::TempDir) {
    let failing = HashEmbedder::new();
    failing.fail.store(true, Ordering::SeqCst);
    let e = Engine::open_with_embedder(dir.path(), Config::default(), Some(Box::new(failing))).unwrap();
    assert_eq!(e.test_index(helpers()).unwrap().embedder_used, "none");
}

#[rstest]
fn an_empty_index_binds_nothing(dir: tempfile::TempDir) {
    let e = Engine::open_with_embedder(dir.path(), Config::default(), None).unwrap();
    let r = &bind(&e, "anything", 0.5).results[0];
    assert_eq!(r.decision, Decision::CreateNew);
}

#[rstest]
fn a_corrupt_store_is_an_error(dir: tempfile::TempDir) {
    let e = engine(&dir, false, false);
    std::fs::write(dir.path().join(".loom/test_rag/chunks.json"), "{").unwrap();
    assert!(
        e.test_bind(&BindRequest {
            steps: vec![],
            top_k: 1,
            thresholds: Thresholds::default(),
            namespaces: vec![]
        })
        .is_err()
    );
}

#[rstest]
#[case::keyword("  Given the user  LOGS in", "the user logs in")]
#[case::and("And clicks", "clicks")]
#[case::no_keyword("Opens the page", "opens the page")]
#[case::punctuation("Then it is saved.", "it is saved")]
#[case::keyword_only("then", "")]
fn normalizes(#[case] text: &str, #[case] want: &str) {
    assert_eq!(normalize(text), want);
}

#[rstest]
#[case::equal("abc", "abc", 1.0)]
#[case::empty("", "", 1.0)]
#[case::one_edit("kitten", "sitten", 1.0 - 1.0 / 6.0)]
#[case::disjoint("abc", "xyz", 0.0)]
#[case::one_empty("abc", "", 0.0)]
fn similarities(#[case] a: &str, #[case] b: &str, #[case] want: f32) {
    assert!((similarity(a, b) - want).abs() < 1e-6, "{a} ~ {b}");
}

#[test]
fn defaults() {
    let req: BindRequest = serde_json::from_str(r#"{"steps":[{"id":"1","text":"x"}]}"#).unwrap();
    assert_eq!(
        (req.top_k, req.thresholds, req.namespaces),
        (
            25,
            Thresholds { reuse: 0.8 },
            vec![Namespace::TestHelpers, Namespace::E2eFixtures]
        )
    );
}
