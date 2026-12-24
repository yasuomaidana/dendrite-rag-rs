# Changelog

All notable changes to this project will be documented in this file.

The format is based on [Keep a Changelog](https://keepachangelog.com/en/1.1.0/),
and this project adheres to [Semantic Versioning](https://semver.org/spec/v2.0.0.html).

## [Unreleased]

## [0.3.0] - 2026-12-24

### Added
- `test_rag.index` and `test_rag.bind` (protocol 1.17.0, contract `proto/test_rag.json`, with the vendored `proto/test_extract.json` of dendrite-core): test namespaces (`test_helpers`, `test_specs`, `e2e_fixtures`) under `<index dir>/test_rag`, and step-to-helper binding. A step is normalized (lowercase, no leading Gherkin keyword, no trailing punctuation) and hashed with BLAKE3; an exact or near-exact (Levenshtein >= 0.9) match with a helper's name, doc or step pattern wins, otherwise BM25 and the project embedder are fused with RRF (k=60), the project reranker scores the top 10, and the caller's threshold decides REUSE or CREATE_NEW. Without an embedder or reranker the answer is marked `degraded`. No new model runtime: the existing candle and gateway backends serve it (DRAG-134).

### Changed
- Every unknown embedder backend name is rejected with the same ``unknown backend `<name>` `` error; no name has a message of its own any more (DRAG-129).
- CI: a pull request that changes only documentation skips the build, lint, test, coverage and quality steps (`scripts/ci-scope.sh`); the jobs still start and report.

## [0.2.0] - 2026-11-23

### Changed
- Uses embedag 0.2.0 (`[DRAG-131]`).
- Database access goes through Diesel: the PostgreSQL tier (`postgres` feature) and the SQLite ledger (`sqlite` feature) use the Diesel DSL and embedded migrations instead of `postgres` and `rusqlite`. Hand-written SQL (BM25 in SQL, the recursive commit walk and pgvector compaction of `push`, PRAGMAs) lives only in the `raw` modules, and `tests/db_access.rs` fails the build if SQL or another database crate appears anywhere else. Schemas, stored data and behaviour are unchanged; databases created before this change open as they are.
- Protocol 1.13.0: the optional `files_unreadable` field of the `index` result is a documented minor addition (`[DRAG-98]`).
- The complexity gate measures Java, Kotlin and Svelte as well: one `Lang::core` mapping to `dendrite-core`'s languages replaces the private one in `quality::complexity`, which had left Java out (DRAG-91).

### Added
- `symbols.hashes` (protocol 1.14.0): a formatting-stable hash for every definition, computed from the definition's tokens (whitespace, layout and comments do not change it; an edit, a rename or a signature change does). It reads the files, so it needs no index. The Dendrite mesh uses the hash as the key of semantic symbol leases (DRAG-124).
- Kotlin and Svelte join Rust, TypeScript, Python, Java, C and C++ as indexed languages (DRAG-91): grammar, tag query and import query for Kotlin, in the same table as the others; a Svelte component is chunked by its parts, each `<script>` as the language it names (TypeScript for `lang="ts"`, else JavaScript) with the byte offsets and lines of the file, the markup and style as text. The scripts are found by `dendrite-core`'s `embedded::regions`, so the definition is shared. Kotlin and Java imports resolve to each other's files; a wildcard import keeps its star whichever way the grammar spells it.
- CI: `.github/workflows/complexity.yml` cross-checks function complexity with clippy `cognitive_complexity`, `lizard` and `ruff` C901; the Rust and Python steps are report only while DRAG-78 is open (DRAG-82, DRAG-84).

## [0.1.0] - 2026-11-02

### Added
- **Workspace Architecture & Extraction**: Scaffolded the `dendrite-rag-rs` Cargo workspace extracting hybrid retrieval, storage, and evaluation from Dendrite (`[DEN-974]`, `[DRAG-1]`).
- **Core Retrieval Engine (`loom-rag`)**:
  - Tree-sitter syntax-aware chunking (cAST) across Go, Rust, Python, TypeScript, TSX, Java, C, and C++ (`[DRAG-4]`).
  - Code-aware Okapi BM25 full-text search via Tantivy with `CodeTokenizer` splitting on camelCase, snake_case, and digits (`[DRAG-4]`).
  - Pluggable vector embeddings supporting Candle (Metal/CUDA/CPU), OxiLLaMa GGUF runtime, Model2Vec, Ollama, Hugging Face TEI, and OpenAI gateways (`[DRAG-18]`, `[DRAG-21]`).
  - Int8 quantized flat vector scan with exact float rescoring, and optional HNSW graph indexing behind feature `hnsw` (`[DRAG-37]`, `[DRAG-41]`).
  - Typed symbol graph with call, import, and type edges, plus Leiden community clustering (`[DRAG-4]`, `[DRAG-31]`).
  - Weighted Reciprocal Rank Fusion (RRF, `k = 60.0`) fusing lexical, dense, and symbol rankings (`[DRAG-4]`, `[DRAG-26]`).
  - Token-budgeted context packing with duplicate text folding, graph neighbor expansion, and outline map format (`[DRAG-4]`, `[DRAG-51]`).
  - Local-first embedded storage using redb by default, with opt-in SQLite ledger behind feature `sqlite` (`[DRAG-49]`).
  - PostgreSQL 16 + pgvector shared tier behind feature `postgres` (`[DRAG-33]`), with write-ahead edge synchronization (`[DRAG-34]`) and delta push with compaction (`[DRAG-35]`).
  - Incremental change detection via BLAKE3 Merkle tree diffing (`embedag-core`) (`[DRAG-4]`).
  - Git history commit message and diff search (`[DRAG-1]`).
  - Code quality analysis module (`loom_rag::quality`) supporting line counting, clones, complexity, structure, and rstest checks.
- **Sidecar Daemon & CLI (`dendrite-rag`)**:
  - JSON-RPC 2.0 stdio server (`dendrite-rag serve`) and developer CLI commands (`[DRAG-1]`).
  - Project configuration via `.dendrite/rag.toml` and hierarchical `DENDRITE_RAG_*` environment overrides (`[DRAG-1]`).
  - Protocol evolutions through 1.11.0: `graph.*` methods, `rank` document ranking, multi-corpus search, stage timings, `docs_share` budget allocation, `abstained` flag, token budgets, and `quality.*` RPC methods (`[DRAG-56]`, `[DRAG-60]`).
  - Multi-tier `ask` question-answering workflow with prompt generation, local model drafting, hybrid refinement, and ledger answer caching (`[DEND-203]`, `[DRAG-4]`, `[DRAG-38]`).
  - Idle engine closing and lock wait handling (`[DEN-348]`).
  - Configurable answer token cap (`[DEN-349]`).
- **Quality Gates Binary (`loom-gate`)**:
  - CLI binary evaluating source trees against `.github/dendrite/directives.toml`.
  - Subcommands: `loc` (production lines of code), `clones` (syntax duplication), `complexity` (McCabe/SonarSource limits), `structure` (directory modularity), and `rstest` (Rust test conventions).
  - Deterministic exit codes (0 = pass, 1 = fail, 2 = usage error) and output formats (`text`, `json`, `github`).
- **Evaluation Suite (`loom-eval`)**:
  - Evaluation harness measuring Hit@k, MRR@10, nDCG@10, and token economics (recall@1k/2.5k/4k) against baselines (`grep-agent`, `bm25-file`, `naive-chunks`).
  - Paired bootstrap hypothesis testing (`loom-eval compare`) with 95% confidence intervals.
  - SWE-bench Verified file localization runner (`loom-eval swebench`) with Stratified-120 subset and leakage classes (`[DRAG-54]`, `[DRAG-55]`).
  - Rerank abstention probe (`loom-eval abstain-probe`) and cold/warm repeat timing (`loom-eval repeat`).
- **Quality gates**: `loom-gate` with `loc`, `clones`, `rstest`, `complexity` (cyclomatic and cognitive, measured by dendrite-core-rs) and `structure` (modules per directory, lines per directory, name-prefix groups, and a `docs` rule requiring a README and a CHANGELOG for every crate and project), served as `quality.*` methods in protocol 1.12.0 (`[DRAG-75]`, `[DRAG-76]`, `[DRAG-81]`).

### Changed
- **Memory Footprint Optimization**: Committed cold indexing in 512-file batches and streamed the ledger into the code graph, reducing peak footprint at 49k chunks from 556 MB to ~180-200 MB (`[DRAG-44]`).
- **Lexical BM25 Tuning**: Made BM25 `k1`, `b`, and Tsallis `q`-log IDF configurable across Tantivy, PostgreSQL, and document ranking (`[DRAG-47]`).
- **Test Parameterization**: Parameterized repetitive test cases across the workspace with `rstest = "0.28.0"` (`[DRAG-63]`).
- **Documentation**: Audited crate READMEs and documentation against source implementations (`[DRAG-53]`, `[DRAG-59]`).

### Fixed
- **Retrieval Regression Removal**: Reverted unmeasured experimental retrieval changes (ALL_CAPS constants, adaptive fusion weights, and corpus auto routing) that caused regressions in golden benchmark evaluations (`[DRAG-61]`).
- **Test Length Limits**: Split SQLite storage engine tests into a separate test file to conform to 500-line limit (`[DRAG-49]`).
