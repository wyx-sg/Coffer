# `evals/` — Coffer's AI eval harness

The deterministic test suite proves the *plumbing* works. This harness measures
the **non-deterministic AI behaviour** that ordinary tests can't pin: how good
Coffer's tool search is, and whether a model picks the right tool. It is the
regression net for prompt/model/catalogue changes
([Eval Capture and Regression Gate](../docs/decisions/eval-capture-and-regression-gate.md)).

Designed to be **local and low-cost**: the tool-search suite needs no model at
all, and the routing suite talks to a **pluggable** model — a local LLM (Ollama)
by default, or any OpenAI-compatible endpoint. The local model is a cost choice,
not a limitation: point it at a stronger model whenever you need to.

## Layout

```
evals/
├── metrics.py             # pure ranking metrics: recall@k, MRR
├── tool_search_eval.py    # ranks the 285-tool catalogue with coffer__search_tools -> recall@5/MRR
├── tiering_budget_eval.py # deterministic 285-tool schema token budget & server coverage gate
├── chat_clients.py        # pluggable Ollama (/api/generate raw ChatML) & OpenAI-compatible clients
├── agent_loop.py          # framework-free multi-turn loop: search -> schema promotion -> JSON Schema validation
├── routing_eval.py        # multi-turn tool-use eval (tiered vs full 285-tool A/B); accuracy + pass^k
├── run.py                 # runner: scorecard + regression gate vs baselines
├── datasets/              # golden data (285-tool catalogue, 89 search queries, 30 multi-turn routing cases)
├── baselines/             # committed baseline scores (the regression floor)
└── tests/                 # unit tests for the harness itself
```

## Run it

```bash
make eval            # deterministic suites (tool_search + tiering_budget) + baseline gate
make eval-routing    # also the multi-turn routing suite (needs a model endpoint; Ollama by default)
```

Under the hood:

```bash
python -m evals.run                          # tool_search + tiering_budget (no model)
python -m evals.run --routing                # + multi-turn tiered routing
python -m evals.run --compare-full --samples 1  # A/B compare full 285-tool dump vs tiered top-50
python -m evals.run --update-baseline        # record current scores as the new floor
```

`run.py` exits non-zero if a suite scores below `baseline - tolerance`, so the
same command is the gate. Run it on demand (and after changing prompts, the tool
catalog, or the ranker), not on every CI push — the routing suite needs
a model and is intentionally out of the core `make verify`.

## The suites

There used to be a **Retrieval** suite here, scoring recall@k and MRR over
Coffer's FTS5 index. It went with the index: knowledge retrieval is now ripgrep
over markdown files ([Knowledge Is Plain Files](../docs/decisions/knowledge-is-plain-files.md)),
and scoring recall@k for ripgrep would measure ripgrep rather than anything
Coffer decides. The question that replaces it — does an agent reading the
catalogue open the right file? — needs a model, so it does not belong in a
deterministic gate.

**Tool search** (`tool_search_eval.py`) — measures the `coffer__search_tools`
ranker that lifts aggregation tool-overload (spec mcp-gateway /
[Tool Overload](../docs/decisions/tool-overload-tier-the-list-search-the-rest.md)). It runs the
`datasets/tool_search.jsonl` intent queries through the same pure BM25-lite
ranker the gateway uses and scores **recall@5** and **MRR** over an
upstream-shaped catalogue (`datasets/tool_search_catalog.jsonl` — 285 tools
with their input schemas, modelled on public MCP servers plus internal-style
services described in Chinese, `<server>__<tool>` names with near-duplicates
across servers, the kind of aggregated catalogue the live tool actually ranks)
— does the right upstream tool land in the top 5, and how high? The 89 queries
are English, Chinese and mixed, written blind to the ranker; the report gives
recall on the Chinese queries on its own, and the gate holds both recall@5 and
MRR. The ranker is pure, deterministic, and local (no model), so it runs in the
default `python -m evals.run` gate alongside `tiering_budget`.

**Tiering budget** (`tiering_budget_eval.py`) — deterministic gate over the
same 285-tool / 22-server catalogue (`datasets/tool_search_catalog.jsonl`). It
runs `select_tiered_tools(..., budget=50)` and checks:

- **Turn-1 schema token reduction**: `28,241 → 5,278` tokens (**-81.3%**)
- **Cold 2-turn cumulative schema tokens** (Turn 1 tiered + Turn 2 with
  `coffer__search_tools` top-5 promoted): `11,480` tokens (**-59.4%** vs a
  single-turn full 285-tool dump)
- **Server coverage**: `100%` (`22/22` servers represented, 2–3 tools/server on
  equal usage via cross-server round-robin tie-breaking)
- **Cold direct-search recall**: `1.0` (`15/15` cold routing targets appear in
  top-5 of `coffer__search_tools`)

**Tool routing** (`routing_eval.py` + `agent_loop.py`) — a framework-free
multi-turn function-calling loop over the 285-tool catalogue and 30
argument-bearing English + Chinese cases (`datasets/tool_routing.jsonl`: 15
`warm` tools listed in the initial 50-tool slice, 15 `cold` unlisted tools). In
`tiered` mode, the model starts with the 50-tool slice plus
`coffer__search_tools`; calling `coffer__search_tools` promotes the returned
schemas into the next turn's tool list, and calling a target tool is graded on
both tool name and argument validity (`coffer.domain.mcp.json_schema.validate`),
with MCP-style `isError` feedback for in-loop self-correction (up to 4 turns).
Each case is sampled `k` times and reported as **accuracy**, **pass^k**,
**pass@k**, warm/cold accuracy, `cold_search_hop_rate`, `schema_valid_rate`,
mean prompt tokens, and mean latency.

The model is **pluggable** — local by default to keep it free, swappable to any
model on demand:

| env var | default | meaning |
| --- | --- | --- |
| `COFFER_EVAL_PROVIDER` | `ollama` | `ollama`, or `openai` for any OpenAI-compatible API |
| `COFFER_EVAL_MODEL` | `qwen2.5:7b` | model name |
| `COFFER_EVAL_BASE_URL` | provider default | endpoint base URL (LM Studio, vLLM, OpenAI, …) |
| `COFFER_EVAL_API_KEY` | — | bearer token for OpenAI-compatible endpoints |

Reference local A/B run (`python -m evals.run --compare-full --samples 1` on
Ollama `qwen2.5:7b`, `num_ctx=32768`, 30 cases):

| mode | accuracy | warm acc | cold acc | schema valid | mean prompt tokens | mean latency |
| --- | --- | --- | --- | --- | --- | --- |
| Full 285-tool dump | 1.000 | — | — | 1.000 | 33,988 | 12,347 ms |
| Coffer Tiered (50 + `search_tools`) | 0.700 | 1.000 | 0.400 | 1.000 | **6,706 (-80.3%)** | **6,523 ms (-47.2%)** |

Diagnostic note: on a small 7B model, warm tools hit **100% accuracy** with
**80.3% fewer prompt tokens** and **47.2% lower latency**, while all 9 tiered
misses were cold tools where `qwen2.5:7b` grabbed a near-miss warm tool instead
of issuing a `coffer__search_tools` hop (`cold_search_hop_rate = 6.7%`, even
though `cold_direct_search_recall = 100%`). Point `COFFER_EVAL_*` at a frontier
model to measure cold-hop compliance on stronger tool-use models.

## Capturing real usage (the flywheel)

Hand-authored cases are a floor, not the goal. The eval **flywheel**
([Eval Capture and Regression Gate](../docs/decisions/eval-capture-and-regression-gate.md)) grows the
dataset from how Coffer is actually used. Capture is **opt-in and off by
default** — set `COFFER_EVAL_CAPTURE` for the daemon (or any process that serves
the gateway) and it records the eval-relevant *shape* of real interactions:

```bash
export COFFER_EVAL_CAPTURE=1                       # -> ~/.coffer/eval-capture.jsonl
# or point it at an explicit path:
export COFFER_EVAL_CAPTURE=/tmp/coffer-capture.jsonl
```

Each `coffer__search_tools` call appends one JSONL line — the query the agent
asked and the ranked tool names that came back:

```json
{"kind": "tool_search", "query": "open the budget sheet", "results": ["sheets__open", "sheets__read"]}
```

Only this shape is recorded — never tool arguments or result content (the
invocation log keeps those, redacted and bounded, under
[mcp-gateway](../openspec/specs/mcp-gateway/spec.md) "Record invocations with
redacted, bounded content"; capture never does, and
[secrets](../openspec/specs/secret/spec.md) "Hold plaintext only in memory at
the moment of use" holds for both). Capture writes
nothing unless the env var is set, so it is safe to leave wired in.

**Curate captured traces into golden cases:**

```bash
make eval-curate                 # label captures from the default sink
make eval-curate ARGS=--dry-run  # preview the cases without writing
python -m evals.curate --input /tmp/coffer-capture.jsonl
```

`curate` reads the sink, drops any query already covered by
`datasets/tool_search.jsonl` (and collapses in-batch duplicates), and for each
new query shows the tools that came back so you can mark which were actually
relevant (`1,3` / `all` / `none` / `skip`). Confirmed cases are appended to the
dataset tagged `"source": "captured"`. Then `make eval` scores against the grown
dataset — the dataset ratchets up from real usage instead of staying hand-authored.

## Extending

- **Add cases:** append lines to the relevant `datasets/*.jsonl`, then
  `make eval` (or `--update-baseline` to re-record the floor).
- **A stronger judge / more suites:** the `run.py` scorecard + baseline pattern
  generalises — add a suite that returns the same `{suite, primary, n, cases}`
  shape and it slots into the gate.
