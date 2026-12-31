# ADR-0014: Zero-Copy Loopback LLM Proxy Without Protocol Translation or Price Tables

- **Status**: Accepted
- **Date**: 2027-01-01

## Context

Local coding agents (**Claude Code**, **OpenAI Codex**, **OpenCode**) need upstream LLM provider credentials (Anthropic, OpenAI, Gemini) without holding raw API keys in plaintext host config files, while Axrel needs reliable token/cache/TTFT telemetry across providers. Three architectural questions arise:

1. How should Axrel intercept agent LLM traffic safely without breaking streaming, thinking blocks, prompt caching, or new provider-specific headers?
2. Should Axrel act as a universal protocol-translating gateway (e.g., translating OpenAI API requests into Anthropic/Gemini formats)?
3. Should Axrel compute USD cost estimates from a bundled model pricing table?

## Decision

Run `axrel-proxy` (`crates/axrel-proxy`, ~3.2 MiB zero-Keychain binary) as a **strict loopback byte-passthrough streaming proxy** (`127.0.0.1:38471`, `38472` in debug builds):

1. **Byte-passthrough SSE streaming (no protocol translation)**: Requests and SSE response streams are forwarded unmodified per provider kind (`anthropic`, `openai`, `gemini`). `axrel-proxy` injects only the decrypted upstream API key from memory (pushed over the daemon's anonymous `socketpair()`, [ADR-0003](./0003-macos-privilege-split-and-proxy-socketpair.md)) and strips hop-by-hop, client auth, and Axrel internal headers.
2. **Loopback hardening**: Every incoming request must present a strict loopback `Host` header, carry **no** `Origin` header (blocking browser cross-origin/CSRF abuse), and present a constant-time verified local bearer token. Outbound HTTP uses `no_proxy()` and disables redirects (`redirect::Policy::none()`) to prevent SSRF/redirect key leakage.
3. **Raw usage telemetry only (no bundled price tables)**: `axrel-proxy` parses streaming SSE usage chunks out-of-band on a bounded byte copy to record raw `input_tokens`, `output_tokens`, `cache_read_tokens`, `cache_write_tokens`, `ttft_ms`, and `latency_ms` into `runs.db`. Axrel intentionally omits USD cost estimation and bundled model pricing tables.

## Alternatives Considered

- **Universal protocol-translating gateway (LiteLLM / OpenRouter-style translation)**: Rejected because translating between Anthropic, OpenAI Responses, and Gemini wire formats silently drops or mangles provider-specific features (extended thinking signatures, prompt-cache breakpoints, beta headers, tool-use deltas) and creates an endless maintenance treadmill whenever upstream APIs evolve.
- **System-wide `HTTPS_PROXY` + local MITM root CA**: Rejected because installing a trusted root CA weakens workstation TLS security, interferes with unrelated developer tools, and requires invasive environment manipulation that violates Principle #4 (Non-Invasive Agent Ownership).
- **Bundled model price tables for USD cost dashboards**: Rejected because LLM pricing changes frequently across models, tiers, batch modes, and enterprise discounts; stale hardcoded prices mislead users and add ongoing data maintenance outside Axrel's core control-plane scope.

## Consequences

- **Positive**: Native provider features (prompt caching, thinking blocks, new endpoints, streaming tool calls) work on day one with sub-millisecond overhead; zero root-CA installation; telemetry reports exact upstream token/cache counts truthfully.
- **Negative / Trade-off**: Each coding agent must speak a wire protocol compatible with the projected provider's `kind` (`anthropic`, `openai`, or `gemini`); users wanting billing totals consult their provider's invoice rather than an estimated USD counter inside Axrel.
- **Revisit Trigger**: Revisit protocol adaptation only if a supported host officially adopts an open standard wire adapter that preserves thinking/cache fidelity without lossy translation.
