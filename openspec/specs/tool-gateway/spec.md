# Tool Gateway

## Requirements

### Requirement: Aggregate upstream MCP servers and declarative HTTP tools
The daemon SHALL aggregate configured stdio/Streamable-HTTP MCP servers and declarative TOML Custom HTTP tool groups (supporting named environments such as `test` and `live`) behind one unified tool catalog with a single global `enabled` toggle per resource.

### Requirement: Two-hop CLI-first tool discovery and execution
`coffer tool search <query>` SHALL rank tools using CJK-aware BM25 and return the top 3 matches with compact `inputSchema` by default (`--brief` omits schemas). `coffer tool call <name> --stdin` SHALL read JSON arguments from stdin, validate against the schema, inject bound secrets in memory, and support `--dry-run`.

### Requirement: Stateful upstream MCP session leases
The gateway SHALL isolate stateful upstream MCP subprocesses per `COFFER_TOOL_SESSION` token (issued by `coffer session start`) and reclaim idle upstream processes after a configurable TTL (default 10 minutes).

### Requirement: Per-operation risk gating and anti-rug-pull policy
Every tool SHALL be classified as `read`, `write` (default for unmarked MCP tools), or `destructive`. Risk overrides SHALL live in `~/.coffer/local/policy/` sealed by HMAC (fail-closed to `destructive`). `write` never retries automatically; `destructive` requires parameter-bound (`args_sha256`) human approval. Upstream annotation downgrades SHALL be blocked until human approval.

### Requirement: Explicit write failure semantics
Every tool invocation response SHALL include `request_state` (`not_sent`, `sent_unknown`, or `completed`). Automatic retry SHALL occur only when `risk == read` and `request_state == not_sent`. Stdio pipe errors after write SHALL report `sent_unknown`.

### Requirement: Optional thin MCP compatibility bridge
`coffer mcp-shim` SHALL expose a thin stdio MCP interface over UDS for clients without shell execution, delegating discovery, risk gating, and invocation to the same daemon gateway.
