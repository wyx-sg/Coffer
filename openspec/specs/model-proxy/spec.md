# Model Proxy

## Requirements

### Requirement: Zero-copy byte-passthrough streaming proxy
`coffer-proxy` SHALL listen on `127.0.0.1:38471` and forward Anthropic, OpenAI, and Gemini HTTP/SSE streams byte-for-byte without protocol translation, preserving extended thinking signatures and prompt caching semantics.

### Requirement: Daemon-owned lifecycle and anonymous key injection
`coffer-proxy` SHALL run with zero Keychain entitlements as a direct child of the daemon, receiving decrypted provider API keys solely over an inherited anonymous `socketpair()` file descriptor. When the `socketpair()` closes or the parent exits, `coffer-proxy` SHALL terminate immediately.

### Requirement: Proxy request isolation and raw telemetry
`coffer-proxy` SHALL require a local bearer token, validate `Host` strictly, reject any request carrying an `Origin` header, and record raw token counts (`input`, `output`, `cache_read`, `cache_write`), TTFT, and latency to SQLite without maintaining currency price tables.

### Requirement: Non-invasive host provider projection
Coffer SHALL project bound providers into `claude` (`settings.json` helper/tiers/modelPicker/NO_PROXY), `codex` (`config.toml` + model catalog) and `opencode` (`opencode.json` + 0600 token file) using the actual proxy listen address, atomic fingerprint writes with 409 stale detection, ownership guards and lossless reverse projection; Antigravity/Cursor return `provider_projection_unsupported`.

### Requirement: Token-free provider health probing
Provider probes SHALL call model-list endpoints with `no_proxy()` and skip unbound secrets as `pending_approval`. Health SHALL be `reachable`, `key_rejected`, or `unreachable`, persisted in `runs.db` V3, refreshed on demand/startup/30m/save debounce, and passively updated only on 2xx, 401/403 or connect errors.
