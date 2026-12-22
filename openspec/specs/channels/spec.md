# Channels

## Requirements

### Requirement: Native Telegram outbound polling
Coffer SHALL maintain machine-local Telegram channel config with persistent polling offsets in `runs.db`, exponential backoff, configurable `api_base_url`, and `getMe` privacy diagnostics.

### Requirement: Telegram formatting, chunking, and message controls
Telegram delivery SHALL support scoped `setMyCommands`, HTML/Rich chunking with details folding, album coalescing, whitelisted reactions, and 48-hour message deletion.

### Requirement: Generic external channel bridge protocol
Coffer SHALL expose a generic `ExternalChannelBridge` stdin/stdout NDJSON plugin protocol so custom IM adapters run locally as subprocesses with zero Keychain entitlements and a whitelisted environment (`PATH`, `LANG`), adding zero proprietary dependencies to Coffer core.

### Requirement: Isolated SeaTalk channel integration
SeaTalk SHALL live in an optional isolated crate (`coffer-channel-seatalk`, feature `seatalk`) with a zero-Keychain `coffer-seatalk-bridge` WebSocket subprocess loading an operator-supplied SDK, supporting serialized per-chat events, 3900-byte UTF-8 splitting, card updates, and thread/quoted lookups.

### Requirement: Persistent thread-bound conversations and native resume
Coffer SHALL bind each `(channel, chat, thread)` to a conversation in `runs.db`, auto-resume `claude --resume` and `codex exec resume`, roll over idle direct chats, and mirror sessions to `remote_sessions` with place details for `coffer resume`.

### Requirement: Owner pairing and untrusted group gating
Pairing codes SHALL be 8 characters, single-use, 1h TTL, and destroyed after 10 failures. Empty senders SHALL be rejected; only paired owners run commands, click buttons, or trigger writes. Group chats require mention, and non-owners remain read-only when `others_can_ask` is enabled.

### Requirement: Reserved slash commands and parallel threads
Coffer SHALL support `/new`, `/stop`, `/status`, `/help`, `/model`, `/dir`, `/resume`, `/del`, `/thread`, and `/close`. Unknown slash words pass through to the agent; parallel DM threads use monotonic ordinals, and closed threads never fall back into the main chat.

### Requirement: Inbound burst coalescing and held queue
Inbound messages SHALL coalesce per conversation using separate text and forward/file windows. Running sessions queue FIFO up to 10 messages; `/stop` cancels the active turn and moves pending messages into a held queue with Continue and Discard buttons.

### Requirement: Interactive cards and strict local presence boundary
Interactive cards SHALL paginate, update in place, and fall back on expiry. Callbacks SHALL verify paired-owner identity and handle only conversation controls (`model:` selection and `held:go:`/`held:drop:` queue controls). Chat channels SHALL never approve or resolve hardware-presence approvals, which remain strictly in `Coffer.app`.

### Requirement: Built-in channel tools and group KB privacy isolation
Coffer SHALL provide `coffer__channel_notify` (`coffer channel notify`) and turn-scoped `coffer__channel_read_thread` (`coffer channel read-thread`) authenticated by `COFFER_CHANNEL_TURN_TOKEN`. Group turns SHALL hard-exclude knowledge collections marked private or `allow_group_chat: false`.

### Requirement: Reply style, auto-rewrite, and media delivery
Coffer SHALL inject editable reply styles, rewrite replies over 20 non-empty lines or 1500 characters at most once when idle, and send local files only via absolute `MEDIA:` paths. Voice transcription runs only when explicitly configured; otherwise audio passes through.

### Requirement: Channel health states and attention diagnostics
Channels SHALL distinguish `stopped`, `starting`, `connecting`, `connected`, SDK missing, secret pending/refused, credential rejected, kicked (60s backoff), and network error (exponential backoff), surfacing attention diagnostics through `coffer status` and channel status endpoints.
