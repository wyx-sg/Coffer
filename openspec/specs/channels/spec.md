# Channels

## Requirements

### Requirement: Native Telegram outbound polling
Coffer SHALL maintain machine-local channel config with persistent polling offsets, backoff, configurable `api_base_url`, `getMe` privacy diagnostics, scoped `setMyCommands`, HTML/Rich chunking and details folding, album coalescing, whitelisted reactions and 48h message deletion.

### Requirement: Generic external channel bridge protocol
Coffer SHALL expose a generic `ExternalChannelBridge` stdin/stdout NDJSON plugin protocol so custom IM adapters run locally with zero Keychain entitlements and a whitelisted environment, without adding proprietary dependencies to the core.

### Requirement: Isolated SeaTalk channel integration
SeaTalk SHALL live in an optional isolated module with a zero-Keychain `coffer-seatalk-bridge` WebSocket subprocess loading an operator-supplied SDK, supporting serialized per-chat events, 3900-byte UTF-8 splitting, card updates and thread/quoted lookups.

### Requirement: Persistent thread-bound conversations and native resume
Coffer SHALL bind each `(channel, chat, thread)` to a conversation in `runs.db`, auto-resume `claude --resume` and `codex exec resume`, roll over idle direct chats, and mirror sessions to `remote_sessions` with place details for `coffer resume`.

### Requirement: Owner pairing and untrusted group gating
Pairing codes SHALL be 8 characters, single-use, 1h TTL and destroyed after 10 failures. Empty senders are rejected; only paired owners run commands, click buttons or confirm writes. Groups require mention and non-owners are read-only when `others_can_ask` is on.

### Requirement: Reserved slash commands and parallel threads
Coffer SHALL support `/new`, `/stop`, `/status`, `/help`, `/model`, `/dir`, `/resume`, `/del`, `/thread` and `/close`. Unknown slash words pass through; parallel DM threads use monotonic ordinals and closed threads never fall back into the main chat.

### Requirement: Inbound burst coalescing and held queue
Inbound messages SHALL coalesce per conversation using separate text and forward/file windows. Running sessions queue FIFO up to 10 messages; `/stop` cancels the turn and moves pending messages into a held queue with Continue and Discard buttons.

### Requirement: Interactive cards and MAC-authenticated approval callbacks
Cards SHALL paginate, update in place and fall back on expiry. Callbacks verify owner identity; approval buttons carry a short daemon-derived MAC and resolve through `ApprovalNotifier` and `ApprovalService::resolve_from_channel`, rejecting forged or replayed taps.

### Requirement: Built-in channel tools and group KB privacy isolation
Coffer SHALL provide `coffer__channel_notify` (and `coffer channel notify`) plus turn-scoped `coffer__channel_read_thread` (and `coffer channel read-thread`) authenticated by `COFFER_CHANNEL_TURN_TOKEN`. Group turns hard-exclude knowledge collections marked private or `allow_group_chat: false`.

### Requirement: Reply style, auto-rewrite and media delivery
Coffer SHALL inject editable reply styles, rewrite replies over 20 non-empty lines or 1500 characters at most once when idle, and send local files only via absolute `MEDIA:` paths. Voice transcription runs only when explicitly configured; otherwise audio passes through.

### Requirement: Channel health states and attention diagnostics
Channels SHALL distinguish stopped, starting, connecting, connected, SDK missing, secret pending/refused, credential rejected, kicked (60s backoff) and network error (exponential backoff), surfacing attention diagnostics through `coffer status` and channel status.
