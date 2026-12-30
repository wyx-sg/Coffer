# External Channel Bridge Protocol (NDJSON)

> Source of truth: `crates/axrel-infra/src/channel_bridge.rs`, `crates/axrel-domain/src/channel/envelopes.rs`.

Axrel's `ExternalChannelBridge` lets you connect any local chat or IM system to the Axrel channel engine using a lightweight subprocess speaking newline-delimited JSON (**NDJSON**) over `stdin` and `stdout` — with zero Keychain entitlements and zero proprietary dependencies in Axrel core.

## 1. Process Spawn & Sandbox Contract

When a channel with `channel_type = "external_bridge"` (configured via `axrel channel add <name> --type external_bridge --bridge-command <cmd>` or `local/channels.toml` with `bridge_command` and optional `bridge_args`) starts, Axrel verifies its `CHANNEL_BRIDGE_EXEC_BINDING` destination approval and spawns the subprocess with:

- **Standard streams**: `stdin = piped`, `stdout = piped` (4 MiB per-line cap), `stderr = null` (do not rely on `stderr` for protocol messages).
- **Termination**: `kill_on_drop(true)` — when the channel stops or the daemon exits, Axrel kills and reaps the subprocess.
- **Whitelisted environment (`env_clear()`)**: Only two environment variables are passed:
  - `PATH=/usr/bin:/bin:/usr/sbin:/sbin`
  - `LANG=en_US.UTF-8`
- **Privilege boundary**: The bridge subprocess carries zero Keychain entitlements and never receives Axrel's master key or `PresenceGrant` authority.

If `bridge_command` is missing, the channel enters `Rejected` health state immediately and does not retry.

## 2. Wire Protocol (NDJSON)

Each message is a single UTF-8 JSON object terminated by `\n` (flush after every write).

### 2.1 Inbound Events (Bridge `stdout` → Axrel)

Write one JSON object per line to `stdout`:

```json
{"sender_id":"u_alice","chat_id":"dm_alice","chat_kind":"direct","thread_id":"thr_1","text":"Check the latest build"}
```

| Field | Type | Required | Behavior |
|---|---|---|---|
| `text` | `string` | Yes | Message body; lines without a string `text` are ignored |
| `sender_id` | `string` | Yes | Non-empty sender identifier; whitespace-only or missing `sender_id` is dropped |
| `chat_id` | `string` | No | Conversation container ID; defaults to `thread_id` if non-empty, otherwise `sender_id` |
| `chat_kind` | `string` | No | `"direct"` or `"group"`. If omitted, inferred as `"direct"` when `chat_id == sender_id` and `"group"` when `chat_id != sender_id` |
| `group_id` | `string` | No | Optional group identifier when `chat_kind` is `"group"` |
| `addressed` | `boolean` | No | Whether the bot was explicitly addressed/mentioned; defaults to `true` for `"direct"` and `false` for `"group"` |
| `sender_display` | `string` | No | Optional human-readable sender display name |
| `thread_id` | `string` | No | Optional thread identifier (defaults to `""`) |

Notes:
- Malformed JSON lines are silently skipped.
- When `chat_kind` is omitted and `chat_id != sender_id`, Axrel treats the message as a group message with `addressed = false` (so channels with `require_mention = true` will ignore unaddressed messages unless `"chat_kind": "direct"` or `"addressed": true` is sent).
- Standard Axrel owner pairing applies: an unpaired `sender_id` must claim an 8-character single-use pairing code before executing commands or turns.

### 2.2 Outbound Replies (Axrel → Bridge `stdin`)

Axrel writes one JSON object per line to the bridge's `stdin` and flushes immediately:

```json
{"channel":"my-bridge","thread_id":"thr_1","text":"Build #42 passed."}
```

| Field | Type | Description |
|---|---|---|
| `channel` | `string` | Configured channel `name` from `ChannelConfig` |
| `thread_id` | `string` | Target `thread_id` if non-empty, otherwise `chat_id` |
| `text` | `string` | Markdown reply text to deliver to the target conversation |

## 3. Capabilities & Unsupported Operations

`ExternalBridgeAdapter` exposes basic text messaging (`AdapterCapabilities::default()`):

- **Supported**: Inbound text messages, outbound Markdown replies (`send_text`), paired-owner session management, `/new`, `/stop`, `/status`, `/help`, `/dir`, `/resume`, etc.
- **No-op**: `send_typing` and `set_reaction` succeed without emitting frames.
- **Unsupported (return adapter error)**: `update_card`, `delete_message`, `create_topic`, `send_media`, and `fetch_thread`.
- **Approvals**: Never resolved over external bridges; destructive tool calls and new secret bindings always require Touch ID in `Axrel.app`.

## 4. Lifecycle & Restart Backoff

1. Before spawning, channel health transitions to `Connecting`.
2. Once spawned with `stdin`/`stdout` attached, health transitions to `Connected`.
3. When `stdout` reaches EOF or the child exits, Axrel kills/waits the process, sets health to `NetworkError`, and restarts using exponential backoff (`axrel_domain::channel::backoff_seconds`).
4. If the bridge remained connected past the stability threshold (`stable_resets_backoff`), the backoff counter resets to `0`.

## 5. Minimal Example Bridge (Python 3)

```python
#!/usr/bin/env python3
"""Minimal ExternalChannelBridge echo/test plugin (zero external deps)."""
import json
import sys
import threading


def read_outbound() -> None:
    for line in sys.stdin:
        line = line.strip()
        if not line:
            continue
        msg = json.loads(line)
        # Deliver msg["text"] to msg["thread_id"] on your IM platform here.
        _ = msg


threading.Thread(target=read_outbound, daemon=True).start()

# Example: emit one inbound event and keep stdout open.
event = {
    "sender_id": "owner-1",
    "chat_id": "chat-1",
    "chat_kind": "direct",
    "thread_id": "",
    "text": "/status",
}
sys.stdout.write(json.dumps(event) + "\n")
sys.stdout.flush()
threading.Event().wait()
```
