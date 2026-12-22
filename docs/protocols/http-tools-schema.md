# Declarative HTTP Tools Schema (`vault/http-tools/*.toml`)

> Source of truth: `crates/coffer-domain/src/http_tool.rs`, `crates/coffer-domain/src/http_render.rs`, `crates/coffer-app/src/http_tool_policy.rs`, `crates/coffer-infra/src/http_tools.rs`.

Coffer loads every `*.toml` file under `~/.coffer/vault/http-tools/` as a named HTTP tool group. Tools are exposed in the unified gateway catalog as `{group.name}:{tool.name}` (also callable via `{group.name}__{tool.name}`).

## 1. Top-Level Structure

| Section | Required | Description |
|---|---|---|
| `[group]` | Yes | Group metadata (`name`, `enabled`, `default_env`, `timeout_seconds`, fallback `base_url`/`auth`) |
| `[env.<name>]` | Optional (recommended) | Named environments such as `test` and `live` |
| `[[tool]]` | Yes (0 or more) | Individual HTTP tool definitions belonging to the group |

### `[group]` Fields

| Field | Type | Default | Notes |
|---|---|---|---|
| `name` | `string` | — | Required namespace prefix (e.g. `"jira"` -> `jira:get_issue`) |
| `enabled` | `bool` | `true` | Disabled groups are skipped at catalog load |
| `default_env` | `string` | First `[env.*]` key (sorted) or `"default"` | Active environment when no override is saved in `local/tool-envs.json` |
| `base_url` | `string` | `None` | Fallback base URL used only if no `[env.*]` tables exist |
| `auth` | `table` | `None` | Fallback auth used only with `group.base_url` |
| `timeout_seconds` | `u64` | `30` | Request timeout, clamped to `1..=300` seconds |

### `[env.<name>]` Fields

| Field | Type | Default | Notes |
|---|---|---|---|
| `base_url` | `string` | — | Required base URL; canonical origin binds secrets (`http:<group>:<env>@<origin>`) |
| `auth` | `table` | `None` | Either `{ type = "bearer", secret = "secret://<name>" }` or `{ type = "header", header = "<Header>", secret = "secret://<name>" }` |
| `require_confirm` | `bool` | `false` | When `true`, upgrades `write` tools in this environment to `destructive` (`read` stays `read`) |
| `headers` | `table<string, string>` | `{}` | Static or templated headers applied to every tool in this env (`Host` is forbidden) |
| `secret_headers` | `table<string, string>` | `{}` | Map of `<HeaderName> = "secret://<name>"`, injected strictly in memory |
| `auth_prefixes` | `table<string, string>` | `{}` | Optional prefix per `secret_headers` key (e.g. `Authorization = "Token"` -> `"Token <secret>"`) |
| `variables` | `table<string, string>` | `{}` | Environment variables referenced as `{env:NAME}`. Key: `[A-Za-z_][A-Za-z0-9_]{0,63}`. Value: `<= 2000` chars, no `{`, `}`, `\r`, `\n` |

### `[[tool]]` Fields

| Field | Type | Default | Notes |
|---|---|---|---|
| `name` | `string` | — | Required tool name within the group |
| `method` | `string` | — | Uppercase HTTP method: `GET`, `HEAD`, `POST`, `PUT`, `PATCH`, `DELETE` |
| `path` | `string` | — | URL path and optional `?query` template appended to `base_url` |
| `description` | `string` | `""` | Indexed by BM25F-lite tool search |
| `risk` | `string` | Method default | Optional override: `read`, `write`, or `destructive` |
| `input_schema` | `table` (JSON Schema) | `None` | Validated before rendering; property names, descriptions, and enums are indexed by tool search |
| `headers` | `table<string, string>` | `{}` | Per-tool headers (case-insensitively overrides `env.headers`; `Host` is forbidden) |
| `body_template` | `string` | `None` | JSON request body template |

## 2. Template Rendering Rules (`{param}` and `{env:NAME}`)

- **Placeholder syntax**:
  - Argument hole: `{name}` where `name` matches `[A-Za-z_][A-Za-z0-9_.-]*`.
  - Environment variable: `{env:NAME}` where `NAME` matches `[A-Za-z_][A-Za-z0-9_]{0,63}` (must exist in `[env.<active>.variables]`, else fails with missing env variable).
- **Path rendering** (before `?`):
  - `{env:NAME}` is substituted first and percent-encoded with `/` preserved.
  - Every `{param}` in the path is **required** (missing or `null` returns an error listing missing params) and percent-encoded (including `/`).
  - Any path segment equal to `.` or `..` (after trimming) is rejected to prevent path traversal.
- **Query rendering** (after `?`):
  - Split on `&`; each `key=value` expands `{env:NAME}` first.
  - If `value` is a standalone `{param}` and the argument is absent or `null`, the query pair is omitted. If the argument is a JSON array, it emits repeated `key=item` pairs.
  - Otherwise, if any `{param}` in `value` is absent or `null`, the pair is omitted. Keys and values are percent-encoded.
- **Header rendering**:
  - `{env:NAME}` is expanded, then `{param}` holes are filled without percent-encoding. If any `{param}` is absent or `null`, that header is omitted cleanly.
  - Setting a `Host` header in `[env.*.headers]` or `[[tool]].headers` is rejected (`InvalidHeader`).
- **Body rendering (`body_template`)**:
  - `body_template` is scanned with JSON string state tracking:
    - Inside a JSON string (`"..."`): `{env:NAME}` and scalar `{param}` are JSON-string-escaped; absent/`null` `{param}` renders as `""`.
    - Outside a JSON string: `{env:NAME}` is spliced verbatim; `{param}` is serialized as JSON (`null` when absent).
  - The rendered output must parse as valid JSON (`InvalidBodyTemplate` otherwise).
  - When `body_template` is **omitted** on `POST`, `PUT`, or `PATCH`, all top-level arguments **not** consumed by `path` or `tool.headers` holes are serialized as a JSON object body (omitted if empty).
  - If a request body is present and no `Content-Type` header is set, Coffer adds `Content-Type: application/json`.

## 3. Risk Classification & Execution Security

1. **Base risk**: `tool.risk` if specified, otherwise the HTTP method default:
   - `GET`, `HEAD` -> `read`
   - `POST`, `PUT`, `PATCH` -> `write`
   - `DELETE` -> `destructive`
2. **Environment confirmation upgrade**: If `[env.<active>].require_confirm = true` and base risk is `write` or `destructive`, effective risk becomes `destructive`. (`read` remains `read`.)
3. **Sealed policy evaluation**: `local/policy/tools.sealed.json` may apply explicit overrides (`coffer tools risk`). If the sealed policy file is tampered, evaluation fails closed to `destructive`.
4. **Secret destination binding**: Every secret referenced in `env.auth` and `env.secret_headers` must hold an approved sealed binding for `http:<group>:<env>@<canonical_origin>`. Unbound calls enqueue a `SecretDestinationBinding` approval and return `403 approval_required`.
5. **Transport hardening**: Requests execute with `no_proxy()` and `redirect::Policy::none()`. Secret values (`>= 8` bytes) are masked from response bodies and transport error messages via `StreamMasker`.
6. **Dry-run preview (`--dry-run`)**: Renders the URL, headers, and JSON body without touching the network, replacing auth and secret headers with `[REDACTED secret://<name>]`.

## 4. Complete Example

```toml
[group]
name = "jira"
default_env = "test"
timeout_seconds = 30

[env.test]
base_url = "https://jira-staging.example.com"
auth = { type = "bearer", secret = "secret://jira-staging-token" }
variables = { project_key = "DEV" }

[env.live]
base_url = "https://jira.example.com"
require_confirm = true
secret_headers = { Authorization = "secret://jira-live-token" }
auth_prefixes = { Authorization = "Bearer" }
headers = { Accept = "application/json" }
variables = { project_key = "PROD" }

[[tool]]
name = "get_issue"
method = "GET"
path = "/rest/api/2/issue/{key}?fields={fields}"
description = "Fetch a Jira issue by key"
input_schema = { type = "object", properties = { key = { type = "string", description = "Issue key, e.g. PROD-402" }, fields = { type = "array", items = { type = "string" } } }, required = ["key"] }

[[tool]]
name = "create_issue"
method = "POST"
path = "/rest/api/2/issue"
description = "Create a Jira issue in the active environment project"
body_template = '{"fields":{"project":{"key":"{env:project_key}"},"summary":"{summary}","labels":{labels}}}'
input_schema = { type = "object", properties = { summary = { type = "string" }, labels = { type = "array", items = { type = "string" } } }, required = ["summary"] }

[[tool]]
name = "delete_issue"
method = "DELETE"
path = "/rest/api/2/issue/{key}"
description = "Permanently delete a Jira issue"
input_schema = { type = "object", properties = { key = { type = "string" } }, required = ["key"] }
```
