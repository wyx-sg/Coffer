# Model Proxy

## Requirements

### Requirement: Zero-copy byte-passthrough streaming proxy
`coffer-proxy` SHALL listen on `127.0.0.1:38471` and forward Anthropic, OpenAI, and Gemini HTTP/SSE streams byte-for-byte without protocol translation, preserving extended thinking signatures and prompt caching semantics.

### Requirement: Daemon-owned lifecycle and anonymous key injection
`coffer-proxy` SHALL run with zero Keychain entitlements as a direct child of the daemon, receiving decrypted provider API keys solely over an inherited anonymous `socketpair()` file descriptor. When the `socketpair()` closes or the parent exits, `coffer-proxy` SHALL terminate immediately.

### Requirement: Proxy request isolation and raw telemetry
`coffer-proxy` SHALL require a local bearer token, validate `Host` strictly, reject any request carrying an `Origin` header, and record raw token counts (`input`, `output`, `cache_read`, `cache_write`), TTFT, and latency to SQLite without maintaining currency price tables.
