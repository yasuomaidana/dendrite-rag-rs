//! Method routing of `dendrite-rag serve`: `dispatch` picks a method family and every method has a
//! small handler of its own.

use super::*;

type Reply = Result<Value, RpcError>;

fn unknown(method: &str) -> RpcError {
    RpcError::new(code::METHOD_NOT_FOUND, format!("unknown method {method}"))
}

/// A method whose params name a project and whose answer is `{ key: result }` of one engine call.
macro_rules! keyed_rpc {
    ($name:ident, $params:ty, $key:literal, indexed: $indexed:literal, |$p:ident, $e:ident| $call:expr) => {
        fn $name(&mut self, params: Value) -> Reply {
            let $p: $params = rpc::params(params)?;
            self.keyed_call(($key, &$p.root, $indexed), |$e| $call)
        }
    };
}

impl Server {
    pub(super) fn dispatch(&mut self, method: &str, params: Value) -> Reply {
        match method {
            "health" | "embedders" | "settings" => self.meta_method(method, params),
            "index" | "sync" | "pull" | "push" | "status" | "purge" => self.index_method(method, params),
            "search" | "context" | "chunks.get" | "rank" | "grep" | "ask" | "brief" => {
                self.retrieval_method(method, params)
            }
            "symbols.definitions"
            | "symbols.references"
            | "symbols.hashes"
            | "history.index"
            | "history.search" => self.symbol_method(method, params),
            m if m.starts_with("graph.") => self.graph_method(m, params),
            m if m.starts_with("quality.") => quality_method(m, params),
            m if m.starts_with("test_rag.") => self.test_rag_method(m, params),
            _ => Err(unknown(method)),
        }
    }

    fn meta_method(&mut self, method: &str, params: Value) -> Reply {
        match method {
            "health" => Ok(rpc::health()),
            "embedders" => Ok(json!({ "backends": loom_rag::embed::backends() })),
            "settings" => self.rpc_settings(params),
            _ => Err(unknown(method)),
        }
    }

    fn index_method(&mut self, method: &str, params: Value) -> Reply {
        match method {
            "index" => self.rpc_index(params),
            "sync" => self.rpc_sync(params),
            #[cfg(feature = "postgres")]
            "push" => self.rpc_push(params),
            "pull" => self.rpc_pull(params),
            "status" => self.rpc_status(params),
            "purge" => self.rpc_purge(params),
            _ => Err(unknown(method)),
        }
    }

    fn retrieval_method(&mut self, method: &str, params: Value) -> Reply {
        match method {
            "search" => self.rpc_search(params),
            "context" => self.rpc_context(params),
            "chunks.get" => self.rpc_chunks(params),
            "rank" => self.rpc_rank(params),
            "grep" => self.rpc_grep(params),
            "ask" => self.rpc_ask(params),
            "brief" => self.rpc_brief(params),
            _ => Err(unknown(method)),
        }
    }

    fn symbol_method(&mut self, method: &str, params: Value) -> Reply {
        match method {
            "symbols.definitions" | "symbols.references" => self.rpc_symbols(method, params),
            "symbols.hashes" => self.rpc_symbol_hashes(params),
            "history.index" => self.rpc_history_index(params),
            "history.search" => self.rpc_history_search(params),
            _ => Err(unknown(method)),
        }
    }

    fn graph_method(&mut self, method: &str, params: Value) -> Reply {
        match method {
            "graph.communities" => self.rpc_communities(params),
            "graph.god_nodes" => self.rpc_god_nodes(params),
            "graph.path" => self.rpc_graph_path(params),
            "graph.explain" => self.rpc_explain(params),
            _ => Err(unknown(method)),
        }
    }

    /// The test namespaces (DRAG-134): they need no code index of the project, only its engine.
    fn test_rag_method(&mut self, method: &str, params: Value) -> Reply {
        match method {
            "test_rag.index" => {
                let p: TestIndexParams = rpc::params(params)?;
                to_value(self.engine(&p.root)?.test_index(p.chunks).map_err(engine_error)?)
            }
            "test_rag.bind" => {
                let p: TestBindParams = rpc::params(params)?;
                to_value(
                    self.engine(&p.root)?
                        .test_bind(&p.request)
                        .map_err(engine_error)?,
                )
            }
            _ => Err(unknown(method)),
        }
    }

    /// `{ key: result }` of `call` on the project's engine; `indexed` demands that the project has been indexed.
    fn keyed_call<T: serde::Serialize>(
        &mut self,
        (key, root, indexed): (&str, &str, bool),
        call: impl FnOnce(&mut Engine) -> Result<T, RpcError>,
    ) -> Reply {
        let engine = if indexed {
            self.indexed(root)?
        } else {
            self.engine(root)?
        };
        keyed(key, call(engine))
    }

    fn rpc_settings(&mut self, params: Value) -> Reply {
        let p: RootParams = rpc::params(params)?;
        let root = Path::new(&p.root);
        let file = crate::settings::Settings::path(root);
        let settings = crate::settings::Settings::load(root)
            .map_err(|e| RpcError::engine("config", format!("{e:#}")))?;
        Ok(json!({
            "file": file,
            "file_exists": file.is_file(),
            "settings": settings,
        }))
    }

    fn rpc_index(&mut self, params: Value) -> Reply {
        let p: IndexParams = rpc::params(params)?;
        let budget = p.embed_budget_ms.map(Duration::from_millis);
        to_value(
            self.engine(&p.root)?
                .index_focused_budgeted(p.full, budget, p.embed_budget_tokens, p.focus.as_deref())
                .map_err(engine_error)?,
        )
    }

    #[cfg(feature = "postgres")]
    fn rpc_push(&mut self, params: Value) -> Reply {
        let p: PushParams = rpc::params(params)?;
        to_value(self.indexed(&p.root)?.push(p.dry_run).map_err(engine_error)?)
    }

    fn rpc_pull(&mut self, params: Value) -> Reply {
        let p: RootParams = rpc::params(params)?;
        to_value(self.indexed(&p.root)?.pull().map_err(engine_error)?)
    }

    fn rpc_status(&mut self, params: Value) -> Reply {
        let p: RootParams = rpc::params(params)?;
        to_value(self.engine(&p.root)?.status().map_err(engine_error)?)
    }

    fn rpc_purge(&mut self, params: Value) -> Reply {
        let p: RootParams = rpc::params(params)?;
        self.engine(&p.root)?;
        let path = Path::new(&p.root)
            .canonicalize()
            .map_err(|e| RpcError::invalid_params(e.to_string()))?;
        let engine = self.engines.remove(&path).expect("opened above");
        engine.purge().map_err(engine_error)?;
        Ok(json!({ "removed": true }))
    }

    fn rpc_search(&mut self, params: Value) -> Reply {
        let p: SearchParams = rpc::params(params)?;
        let opts = SearchOpts {
            top_k: p.top_k,
            mode: p.mode,
            corpus: p.corpus,
            paths: p.paths,
            min_score: p.min_score,
            offset: p.offset,
            weights: None,
        };
        let mut timings = Timings::default();
        let hits = self
            .indexed(&p.root)?
            .search_timed(&p.query, &opts, &mut timings)
            .map_err(engine_error)?;
        Ok(json!({ "hits": hits, "timings": timings }))
    }

    fn rpc_context(&mut self, params: Value) -> Reply {
        let p: ContextParams = rpc::params(params)?;
        check_docs_share(p.docs_share)?;
        let engine = self.indexed(&p.root)?;
        let root = engine.root().to_path_buf();
        let share = self
            .asks
            .get(&root)
            .cloned()
            .unwrap_or_default()
            .docs_share(p.docs_share);
        let engine = self.engines.get(&root).expect("opened above");
        to_value(
            engine
                .context_shared(&p.query, p.token_budget, p.corpus, p.detail, share)
                .map_err(engine_error)?,
        )
    }

    fn rpc_ask(&mut self, params: Value) -> Reply {
        let p: AskParams = rpc::params(params)?;
        check_docs_share(p.request.docs_share)?;
        let gateway = loom_rag::llm::Client::new(None, None, String::new());
        let engine = self.indexed(&p.root)?;
        let root = engine.root().to_path_buf();
        let settings = self.asks.get(&root).cloned().unwrap_or_default();
        let engine = self.engines.get(&root).expect("opened above");
        to_value(crate::ask::ask(engine, &settings, &p.request, &gateway).map_err(engine_error)?)
    }

    fn rpc_brief(&mut self, params: Value) -> Reply {
        let p: BriefParams = rpc::params(params)?;
        if p.request.question.trim().is_empty() {
            return Err(RpcError::invalid_params("question must not be empty"));
        }
        let gateway = loom_rag::llm::Client::new(None, None, String::new());
        let engine = self.indexed(&p.root)?;
        let root = engine.root().to_path_buf();
        let ask = self.asks.get(&root).cloned().unwrap_or_default();
        let settings = self.briefs.get(&root).cloned().unwrap_or_default();
        let engine = self.engines.get(&root).expect("opened above");
        to_value(crate::brief::brief(engine, &ask, &settings, &p.request, &gateway).map_err(engine_error)?)
    }

    fn rpc_symbols(&mut self, method: &str, params: Value) -> Reply {
        let p: SymbolParams = rpc::params(params)?;
        let engine = self.indexed(&p.root)?;
        let hits = if method == "symbols.definitions" {
            engine.definitions(&p.name)
        } else {
            engine.references(&p.name)
        }
        .map_err(engine_error)?;
        Ok(json!({ "hits": hits }))
    }

    fn rpc_symbol_hashes(&mut self, params: Value) -> Reply {
        let p: SymbolHashParams = rpc::params(params)?;
        self.keyed_call(("hashes", &p.root, false), |e| {
            e.symbol_hashes(&p.paths).map_err(engine_error)
        })
    }

    fn rpc_history_index(&mut self, params: Value) -> Reply {
        let p: HistoryIndexParams = rpc::params(params)?;
        to_value(
            self.engine(&p.root)?
                .index_history(p.max_commits)
                .map_err(history_error)?,
        )
    }

    fn rpc_history_search(&mut self, params: Value) -> Reply {
        let p: HistorySearchParams = rpc::params(params)?;
        let hits = self
            .engine(&p.root)?
            .search_history(&p.query, p.top_k)
            .map_err(history_error)?;
        Ok(json!({ "hits": hits }))
    }

    fn rpc_graph_path(&mut self, params: Value) -> Reply {
        let p: PathParams = rpc::params(params)?;
        to_value(
            self.indexed(&p.root)?
                .graph_path(&p.from, &p.to, &p.kinds, p.max_hops)
                .map_err(engine_error)?,
        )
    }

    keyed_rpc!(rpc_sync, RootParams, "pending", indexed: false, |p, e| e.sync().map_err(engine_error));
    keyed_rpc!(rpc_chunks, ChunksParams, "hits", indexed: true, |p, e| e.chunks(&p.ids).map_err(engine_error));
    keyed_rpc!(rpc_rank, RankParams, "ranked", indexed: false, |p, e| {
        e.rank(&p.documents, &p.query, p.top_k).map_err(engine_error)
    });
    keyed_rpc!(rpc_grep, GrepParams, "matches", indexed: false, |p, e| {
        e.grep(&p.pattern, &p.paths, p.max_results).map_err(grep_error)
    });
    keyed_rpc!(rpc_communities, GraphListParams, "communities", indexed: true, |p, e| {
        e.graph_communities(p.limit, p.min_size).map_err(engine_error)
    });
    keyed_rpc!(rpc_god_nodes, GraphListParams, "nodes", indexed: true, |p, e| {
        e.graph_god_nodes(p.min_in_degree, p.limit).map_err(engine_error)
    });
    keyed_rpc!(rpc_explain, ExplainParams, "matches", indexed: true, |p, e| {
        e.graph_explain(&p.target).map_err(engine_error)
    });
}

/// `grep` reports a bad pattern as invalid params and every other failure as an engine error.
fn grep_error(e: Error) -> RpcError {
    match e {
        Error::Other(e) => RpcError::invalid_params(e.to_string()),
        e => engine_error(e),
    }
}

fn quality_method(method: &str, params: Value) -> Reply {
    match method {
        "quality.loc" => quality::loc(params),
        "quality.clones" => quality::clones(params),
        "quality.complexity" => quality::complexity(params),
        "quality.structure" => quality::structure(params),
        "quality.rstest" => quality::rstest(params),
        _ => Err(unknown(method)),
    }
}
