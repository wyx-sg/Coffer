# Tool Gateway

## Requirements

### Requirement: Aggregate upstream MCP servers and declarative HTTP tools
The daemon SHALL aggregate configured stdio/Streamable-HTTP MCP servers (JSON or SSE responses, `Mcp-Session-Id`, in-memory `secret://` headers) and TOML HTTP tool groups into one `{namespace}:{name}` catalog (accepting `namespace__name` aliases) with independent per-server discovery caches and one `enabled` toggle per resource.

### Requirement: Two-hop CLI-first tool discovery and execution
`coffer tool search <query>` SHALL rank HTTP and MCP tools using ToolSearch BM25F-lite (CJK bigram tokenization, field weights, schema parameter indexing, exact-name boost, bilingual synonyms, phrase cues) targeting `Recall@3 >= 85%` and return top matches; `coffer tool call` SHALL validate required arguments, support `--dry-run` for HTTP and MCP, and inject secrets in memory.

### Requirement: Stateful upstream MCP session leases
The gateway SHALL isolate stateful upstream MCP subprocesses per `COFFER_TOOL_SESSION` token (issued by `coffer session start`) and reclaim idle upstream processes after a configurable TTL (default 10 minutes).

### Requirement: Per-operation risk gating and anti-rug-pull policy
Every tool SHALL be classified as `read`, `write` (default for unmarked MCP tools), or `destructive`. Risk overrides SHALL live in `~/.coffer/local/policy/` sealed by HMAC (fail-closed to `destructive`). `write` never retries automatically; `destructive` requires parameter-bound (`args_sha256`) human approval. Upstream annotation downgrades SHALL be blocked until human approval.

### Requirement: Explicit write failure semantics
Every tool invocation response SHALL include `request_state` (`not_sent`, `sent_unknown`, or `completed`). Automatic retry SHALL occur only when `risk == read` and `request_state == not_sent`. Stdio pipe errors after write SHALL report `sent_unknown`.

### Requirement: Optional thin MCP compatibility bridge
`coffer mcp-shim` SHALL expose a thin stdio MCP interface over UDS with exactly `coffer__search_tools`, `coffer__call_tool`, and `coffer__kb_search`, delegating discovery, risk gating, invocation, and knowledge search to the same daemon gateway and forwarding `COFFER_TOOL_SESSION`/turn/`--agent` headers.

### Requirement: Presence-grant redemption for destructive tools
A destructive tool call SHALL enqueue a digest-bound `DestructiveToolCall` approval (reusing pending digests) and return `403 approval_required`. Execution SHALL require an approved `--approval-id` matching the call digest, not expired, atomically consumed once to prevent replay, and audited. Policy-downgrade approvals SHALL preserve the sealed observed-risk baseline.

### Requirement: MCP prompts, resources, and per-tool policy controls
The daemon SHALL list/invoke upstream MCP prompts and read resources, and store per-tool enable switches, risk overrides, and per-tool agent reach (`tool_reach`, without a global Scope/Reach matrix) in the sealed policy store. Disabled or disallowed tools SHALL be hidden from search and refused on call; risk upgrades apply immediately while downgrades require `policy_downgrade` approval.
