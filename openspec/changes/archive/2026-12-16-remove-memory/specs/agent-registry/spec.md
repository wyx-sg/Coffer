## ADDED Requirements

### Requirement: Remove the retired session-start hook once

On the first start after upgrading, the daemon SHALL remove from every registered agent's own hook files each hook whose command runs the CLI's retired `memory session-start` subcommand, under any path to the CLI, before it serves any request. It SHALL find those files through the agent's descriptor, with no branch on the agent's type. It SHALL edit each file surgically: only Coffer's entry goes, a hook event or the `hooks` key is emptied only when Coffer's entry was the last thing in it, and every other hook the person or a plugin wrote stays as it was. A file that holds no such entry SHALL NOT be rewritten; a file that is rewritten SHALL be backed up first through the same writer as every other agent-native config write. The step SHALL be idempotent: once no entry is left it changes nothing, and a failure leaves the files as they were for the next start to try again. Coffer SHALL install no hook in any agent from this build on.

#### Scenario: the retired memory hook is removed beside the agent's own hooks

- **GIVEN** a registered Claude Code agent whose `settings.json` holds, under `SessionStart`, a hook the person wrote next to one running the CLI's retired `memory session-start`, plus a `Stop` hook, and a registered Codex agent whose `hooks.json` holds only the Coffer hook
- **WHEN** the daemon starts
- **THEN** Claude Code's `settings.json` holds the person's `SessionStart` and `Stop` hooks unchanged and no other hook
- **AND** Codex's `hooks.json` holds no hook
- **AND** a backup of each rewritten file exists
- **AND** starting the daemon again rewrites neither file

## MODIFIED Requirements

### Requirement: Show what Coffer manages for an agent in one row
The agent's Skills and MCP servers tabs MUST each hold two parts in the same order: what Coffer manages for the agent first, then what the agent has of its own. There is no owner column, no owner mark on a row, and no filter that switches between the two.

On **Skills** and **MCP servers**, Coffer's part MUST be one **From Coffer** row — how many skills, or servers, Coffer delivers to or serves this agent, their first names, and a link (**Open Skills ›**, **Open MCP servers ›**) to that kind's own page narrowed to this agent (`/skills?agent=<uid>`, `/mcp-servers?agent=<uid>`) — and Coffer's items MUST NOT be listed one by one on the agent's tab. The MCP servers tab carries a second **From Coffer** row for custom-tool groups, which the MCP servers row does not count, linking to `/custom-tools?agent=<uid>` (**Open Custom tools ›**). Those global lists MUST accept the `agent` query parameter and show only what reaches that agent. The agent's own part is a section titled "<Agent>'s own skills" or "<Agent>'s own MCP servers" with a one-line explanation and a search; its items are listed with one state word each — Unmanaged, Invalid SKILL.md, Foreign link, Duplicate, Bypasses Coffer — and at most one button, the fix for that row, with the rest in its ⋯ menu:

- **Skills** — **Adopt** an agent's own skill ([skill-manager](../skill-manager/spec.md) "Adopt an unmanaged skill into the master store"), which opens a form asking for the skill's **name in Coffer** and its **reach** (every agent by default, only chosen agents with at least one ticked, or off), and **Delete duplicate** on a skill folder that has the same name as a skill Coffer delivers to that agent, which deletes the agent's copy behind a confirmation. A row opens the unmanaged skill's own page, with its properties and its files in the shared file tree and viewer.
- **MCP servers** — **Adopt** a direct entry ("Adopt a direct MCP entry into Coffer"), and **Remove duplicate** on a direct entry that `matches_resource` a registered MCP server, which removes it from its source file ("Remove a direct MCP entry from its source file") because Coffer's gateway already serves it; any entry can be taken out of its file from its ⋯ menu. A config file that does not parse is named above the list, and its entries stay read-only.

The **Plugins** tab has only the agent's own part: Coffer installs no plugin. The **Hooks** tab lists the agent's hooks as they are, Coffer installs none.

#### Scenario: Coffer's part is one row and the agent's own items follow
- **GIVEN** an agent with one Coffer-managed skill and two of its own skill folders
- **WHEN** the user opens its Skills tab
- **THEN** one From Coffer row reads one skill from Coffer and links to `/skills?agent=<uid>`, and the agent's own section lists the two folders; the Coffer-managed skill is not listed
- **AND** the tab has no owner filter or owner mark

#### Scenario: adopting a skill asks for its name and reach
- **GIVEN** an unmanaged skill folder in the agent's skills directory
- **WHEN** the user chooses Adopt on its row
- **THEN** a form asks for the name in Coffer, prefilled with the skill's own, and the reach, defaulting to every agent
- **AND** confirming adopts it under that name with that reach, and an error stays inside the form

#### Scenario: a duplicate direct MCP entry can be removed
- **GIVEN** an agent whose config file carries a direct MCP entry that matches a registered MCP server
- **WHEN** the user chooses Remove duplicate on that row and confirms
- **THEN** the entry is removed from its source file, and the MCP servers tab counts the server once, as Coffer's

#### Scenario: the global lists narrow to one agent
- **GIVEN** a skill that reaches only Claude Code and another that reaches every agent
- **WHEN** the user opens `/skills?agent=<Codex uid>`
- **THEN** only the skill that reaches every agent is listed

#### Scenario: custom-tool groups have their own From Coffer row
- **GIVEN** an agent reached by one registered MCP server and one custom-tool group
- **WHEN** the user opens its MCP servers tab
- **THEN** the MCP servers row reads one server and links to `/mcp-servers?agent=<uid>`, and a second row reads one custom-tool group and links to `/custom-tools?agent=<uid>`

### Requirement: List an agent's native sessions through the agent
The system MUST expose a read-only listing of an agent's native sessions,
`GET /api/v1/agents/{uid}/sessions`, asked of the agent's own session interface
rather than read from its files where the agent has one (OpenCode, DeepSeek Harness and Cursor
have none that lists every folder's sessions, so their stores are read: "List the sessions an
agent keeps in its own store"); how each type is asked is its child spec's
([agent-registry/claude-code](claude-code/spec.md) "List Claude Code sessions through the Agent SDK",
[agent-registry/codex](codex/spec.md) "List Codex sessions through the app-server"). Each row carries
its `session_id`, a `title` (the title the agent itself shows for the session —
its custom title, else its summary, else its first prompt — secret-scrubbed),
`cwd`, `created_at` and `last_activity_at`. When the session is a channel
conversation's, the row also carries `conversation_id`, `running`, `needs_you` and the
conversation's channel binding, read from the conversation index and the turn
platform's in-memory state, so the Sessions tab and the Conversations page open the
same busy dialog for it ([chat](../chat/spec.md) "Ask before opening a session that is running").
The listing MUST support a case-insensitive substring search `q` over title and
working directory (for Codex, the search the app-server itself offers), and `limit`/`cursor` paging, newest activity first with `session_id` as the
tie-break, alongside the matched `total` ([resource-framework](../resource-framework/spec.md) "Page growing lists by an opaque cursor"),
because an agent accumulates thousands of sessions and the surface cannot load them all.

The listing carries no session text, Coffer stores none, and nothing is written:
it emits no audit event. Coffer does not distil sessions into anything.

#### Scenario: browse an agent's native sessions with title and search
- **GIVEN** a registered agent with several native sessions across more than one project
- **WHEN** the agent's sessions are listed with a search query and a `limit`
- **THEN** each row carries a title, `cwd`, `created_at` and `last_activity_at`; only sessions whose title or working directory matches the search are returned, newest activity first, paged by `limit` and the answer's `next_cursor` alongside the matched total
- **AND** the read emits no audit event and writes nothing

#### Scenario: a channel conversation's session carries its conversation
- **GIVEN** a session that a channel conversation points at, with a turn running on it
- **WHEN** the agent's sessions are listed
- **THEN** its row carries the `conversation_id`, `running` true, `needs_you` and the channel binding, while a session no conversation points at carries none of them

### Requirement: Define a curated config-file allowlist per type
Each supported agent type MUST define a curated allowlist of config files in its capability-manifest record, enumerated by that type's child spec, each entry carrying a stable `key`, a display name, a resolved absolute path, and a `format` (`json`, `toml`, `yaml` or `markdown`). A type's human-authored instructions file, when the product keeps one on disk (Cursor keeps its rules in the editor's settings), carries the key `instructions` — those files are instructions a person wrote, distinct from the notes an agent writes itself. The allowlist is what Coffer lists and the only files Coffer's own writers may touch; config files are not persisted in SQLite — the file on disk is the source of truth.

#### Scenario: key each type's instructions file as instructions
- **GIVEN** the capability manifest for every supported agent type
- **WHEN** the type's config-file allowlist is read
- **THEN** every entry carries a key, a display name, an absolute path and a format among `json`, `toml`, `yaml` and `markdown`
- **AND** at most one entry per type is keyed `instructions`, and it has format `markdown`

### Requirement: List every hook in the agent's native config
The system MUST list, read only, every command hook the agent will run. That covers the hooks in the agent's own hook-carrying files (the type's child spec names them) and those in each enabled plugin's hook file. Each is listed with its event, matcher, command, timeout, source (`user` or `plugin`, with the plugin's id) and the file that declares it. Project-level settings are not read, because Coffer does not know which repositories the agent is used in.

The listing MUST be served by `GET /api/v1/agents/{uid}/hooks` as the hooks (`items`) and the files that did not parse (`parse_errors`), and MUST write nothing and record no audit event. A file that does not parse MUST be reported as a parse error beside the hooks the other files yield. Every hook is the agent's own: no hook is marked as Coffer's and the listing carries no health, trust or last fire.

Each listed hook MUST also carry where it sits in its file — `group_index` and `hook_index`, the positions in `hooks.<event>[group_index].hooks[hook_index]` — so a person can find the entry, and the REST listing reports them.

On the agent's Hooks tab the agent's hooks are one table of Event, Command, Matcher and File, with a search over the command and an **Event** filter that lists each event with its count; the table says how many of how many are shown once either narrows it. A file that does not parse is named above the table. A row opens a read-only details dialog with the command in full, the event and when it runs, the matcher, the type, the timeout, the file and the entry's position in it (`hooks.<event>[group].hooks[hook]`), with **Copy command** and **Open in editor**; nothing in the dialog writes, because a hook is changed in its own file, in the person's own editor. A file name opens that file in the preferred editor (see "Open config files in an external editor or reveal them").

#### Scenario: list an agent's hooks
- **GIVEN** a registered Claude Code agent whose `settings.json` carries a `PreToolUse` hook, whose `settings.local.json` carries a `Stop` hook, and which has one enabled and one disabled plugin with a hook file each
- **WHEN** the user lists the agent's hooks
- **THEN** the `PreToolUse` hook, the `Stop` hook and the enabled plugin's hook are listed with their sources and files, and the disabled plugin's hook is not
- **AND** nothing is written or audited

#### Scenario: list the hooks with their position in the file
- **GIVEN** a Claude Code `settings.json` whose `PreToolUse` event holds two groups, the second with two hooks
- **WHEN** the user lists the agent's hooks
- **THEN** the second hook of the second group reports `group_index` 1 and `hook_index` 1, and the first group's hook reports 0 and 0

#### Scenario: the Hooks tab lists the agent's own hooks
- **GIVEN** a Claude Code agent whose settings files and an enabled plugin carry hooks of its own
- **WHEN** the user opens the agent's Hooks tab
- **THEN** the tab is one table with a row per hook, with no block for a hook of Coffer's
- **AND** choosing a row opens a read-only dialog with the command, event, matcher, type, timeout, file and position, and searching or filtering by event narrows the table and says how many of how many show
