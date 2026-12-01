use super::*;
use crate::rpc::handle_line;
use loom_rag::embed::Backend;
use loom_rag::testutil::project;
use rstest::rstest;

const CONTRACT: &str = include_str!("../../../../proto/test_rag.json");
const EXTRACT: &str = include_str!("../../../../proto/test_extract.json");

fn call(s: &mut Server, method: &str, params: Value) -> Value {
    let line = json!({"jsonrpc": "2.0", "id": 1, "method": method, "params": params}).to_string();
    serde_json::from_str(&handle_line(s, &line).unwrap()).unwrap()
}

fn server() -> Server {
    let mut cfg = Config::default();
    cfg.embed.backend = Backend::None;
    Server::new(cfg)
}

/// The required keys of a schema object, sorted.
fn required(schema: &Value) -> Vec<String> {
    let mut keys: Vec<String> = schema["required"]
        .as_array()
        .unwrap()
        .iter()
        .map(|v| v.as_str().unwrap().to_string())
        .collect();
    keys.sort();
    keys
}

fn keys(v: &Value) -> Vec<String> {
    let mut keys: Vec<String> = v.as_object().unwrap().keys().cloned().collect();
    keys.sort();
    keys
}

/// A chunk exactly as dendrite-core's extract.tests sends it.
fn chunk() -> Value {
    json!({"symbol": "login_as_admin", "kind": "helper", "signature": "pub fn login_as_admin(page: &Page)",
        "doc": "Signs in with the admin account.", "import_path": "common", "file": "tests/common/mod.rs",
        "line_start": 3, "line_end": 9, "lang": "rust", "namespace": "test_helpers"})
}

#[test]
fn index_and_bind_answer_in_the_published_shape() {
    let dir = project();
    let root = dir.path().to_str().unwrap();
    let contract: Value = serde_json::from_str(CONTRACT).unwrap();
    let extract: Value = serde_json::from_str(EXTRACT).unwrap();
    assert_eq!(
        keys(&chunk()),
        required(&extract["$defs"]["test_chunk"]),
        "the vendored extract contract and the chunk agree"
    );
    let mut s = server();

    let r = call(
        &mut s,
        "test_rag.index",
        json!({"root": root, "chunks": [chunk()]}),
    );
    assert_eq!(
        keys(&r["result"]),
        required(&contract["methods"]["test_rag.index"]["result"])
    );
    assert_eq!(r["result"]["namespaces"]["test_helpers"], 1);

    let r = call(
        &mut s,
        "test_rag.bind",
        json!({"root": root, "steps": [{"id": "s1", "text": "Given signs in with the admin account"}]}),
    );
    let result = &r["result"];
    assert_eq!(
        keys(result),
        required(&contract["methods"]["test_rag.bind"]["result"])
    );
    let binding = &result["results"][0];
    assert_eq!(keys(binding), required(&contract["$defs"]["step_binding"]));
    assert_eq!(
        keys(&binding["candidates"][0]),
        required(&contract["$defs"]["candidate"])
    );
    assert_eq!(
        (binding["decision"].as_str(), binding["matched_by"].as_str()),
        (Some("REUSE"), Some("exact"))
    );
}

#[rstest]
#[case::index_without_chunks("test_rag.index", json!({"root": "."}))]
#[case::bind_without_steps("test_rag.bind", json!({"root": "."}))]
#[case::bad_namespace("test_rag.index", json!({"root": ".", "chunks": [{"symbol": "x"}]}))]
#[case::missing_root("test_rag.bind", json!({"root": "/no/such/dir", "steps": []}))]
fn rejects_bad_params(#[case] method: &str, #[case] params: Value) {
    assert_eq!(
        call(&mut server(), method, params)["error"]["code"],
        code::INVALID_PARAMS
    );
}

#[test]
fn unknown_test_rag_method() {
    assert_eq!(
        call(&mut server(), "test_rag.nope", json!({}))["error"]["code"],
        code::METHOD_NOT_FOUND
    );
}
