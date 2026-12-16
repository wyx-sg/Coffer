# Coffer v2 Black-Box Evals

Zero Python `from coffer...` imports — evaluates the compiled Rust `coffer` binary over its real Unix Domain Socket against the 285-tool catalog and 89 EN/ZH queries.

## Run

```bash
cargo build
python3 evals/rust_v2_eval.py
```

## Datasets

- `datasets/tool_search_catalog.jsonl` — 285 synthetic upstream tools
- `datasets/tool_search.jsonl` — 89 English & Chinese discovery queries
- `datasets/tool_routing.jsonl` — 30 end-to-end routing queries
