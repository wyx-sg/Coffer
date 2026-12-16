## MODIFIED Requirements

### Requirement: Declare the experimental features in one registry
Coffer MUST declare its experimental features in one registry, and every
surface MUST take the list from it. The registry names exactly two features,
in this order:

| Key | What it closes | REST prefixes | Kinds |
| --- | --- | --- | --- |
| `knowledge` | Knowledge | `/api/v1/knowledge` | `knowledge` |
| `scheduled_tasks` | Scheduled tasks | `/api/v1/scheduled-tasks` | `scheduled_task` |

Everything else is always on: the shell, the Overview, Agents, the MCP gateway
and its custom tools, Skills, Secrets, Activity, Settings, Conversations,
Channels, vault sync, Model providers (with its Usage tab) and the local model
proxy, the agent list and model catalogue routes (`/api/v1/agent-providers`),
the internal engine's settings, the vault's own routes and an agent's own
transcripts. A capability outside the registry is
always on.

A feature MUST join the registry by adding one entry that names its route
prefixes and the kinds it owns, and by tagging its other surfaces — built-in
tools, agent directories, attention sources, sidebar entries and background
passes — with its key. A feature MUST leave the registry by deleting its entry
and every gate and tag that names it, and by adding one entry to the table of
graduated features or the table of retired features (see "Move a graduated
feature's configuration and clean up a retired one's"). A stored setting for a
key the registry does not name and no table lists MUST be ignored by every read
— logged, never listed — and MUST NOT fail anything. A `features` object a
person already holds is kept as it is.

#### Scenario: the registry names the three experimental features
- **GIVEN** a running daemon
- **WHEN** `GET /api/v1/daemon/features` is requested
- **THEN** the route lists exactly `knowledge` and `scheduled_tasks`, in that order, each with its state and what decided it
- **AND** the daemon status `features` map names the same two keys

#### Scenario: a stored setting for a feature the registry does not name is ignored
- **GIVEN** a daemon config whose `features` object holds a key the registry does not name
- **WHEN** the daemon starts and the features and the daemon status are read
- **THEN** the daemon starts, neither the features listing nor the status `features` map names the key, and no request fails because of it

#### Scenario: a gate that still names a feature that left the registry fails loudly
- **GIVEN** a feature whose entry was deleted from the registry, a stored setting for it beside another stored key, and a tool tagged with it
- **WHEN** the features are read, the deleted feature's state is asked for and the tagged tool is registered
- **THEN** its routes and kind are no longer gated, its stored setting is logged and not listed, and the other key is kept
- **AND** asking for the deleted feature's state raises `FeatureUnknown` and registering the tagged tool raises `FeatureUnknown`, so a gate left behind is caught rather than silently open

### Requirement: Keep dependencies between features soft
No feature MUST hard-depend on another. Every link from one feature to another
MUST degrade when the other is off and MUST NOT fail: a surface that would
embed data of a switched-off feature MUST leave that section out.

#### Scenario: memory off leaves knowledge and channels working
- **GIVEN** `scheduled_tasks` off and `knowledge` on
- **WHEN** knowledge is used and a channel turn runs
- **THEN** knowledge works as before and the channel turn answers

#### Scenario: knowledge off leaves memory and channels working
- **GIVEN** `knowledge` off and `scheduled_tasks` on
- **WHEN** a scheduled task fires and a channel turn runs
- **THEN** the scheduled task and the channel turn work as before


### Requirement: Show the Features tab in every build
Settings MUST carry a **Features** tab (`/settings/features`) in every build,
after General, Security, Data and Daemon, and before About. The tab MUST list every
registered feature, in registry order, with its name, an **Experimental** mark,
a one-line description, a switch showing its current state, and what decided
that state — a pin in `COFFER_FEATURES`, this machine's own setting, or the
default. A pinned feature's switch MUST be disabled. A switch MUST move at once
and settle on what the daemon answers; a failed write MUST put it back and show
the error beside it. Settings → General MUST carry no experimental-features
card.

#### Scenario: settings carry the Features tab
- **GIVEN** a running daemon
- **WHEN** the user opens Settings → Features
- **THEN** the tab lists `knowledge` and `scheduled_tasks` with name, Experimental mark, description, state and what decided it
- **AND** the Settings tab list is General, Security, Data, Daemon, Features and About

#### Scenario: the features tab switches a feature
- **GIVEN** the daemon reports a registered feature `f` off and unpinned
- **WHEN** the user turns its switch on
- **THEN** one request switches `f` on and its sidebar entry appears without a reload

#### Scenario: a pinned feature's switch is disabled
- **GIVEN** a registered feature held on or off by `COFFER_FEATURES`
- **WHEN** the user opens Settings → Features
- **THEN** its switch is disabled and the row says the pin decided its state

### Requirement: Mark an experimental feature's sidebar entry
While an experimental feature is switched on, its web sidebar entry MUST say the
feature is experimental in the tooltip of the collapsed rail ("Knowledge ·
Experimental"). The expanded row carries no tag beside its label — the
Experimental tag stays on the feature's page title and in Settings › Features —
and an entry no registered feature owns MUST NOT say it at all. The entries owned
by a feature are Knowledge (`knowledge`) and Scheduled tasks
(`scheduled_tasks`).

#### Scenario: a collapsed rail's tooltip says a feature's entry is experimental
- **GIVEN** a sidebar entry owned by a registered feature that is switched on
- **WHEN** the sidebar renders expanded, and again collapsed with the entry's tooltip open
- **THEN** the expanded row carries no experimental tag, and the collapsed row's tooltip names the entry followed by "Experimental"
- **AND** an entry no feature owns never says it

## REMOVED Requirements

### Requirement: Close the memory feature's surfaces
**Reason**: The memory layer is removed, so the `memory` feature, its routes and its Memory page no longer exist.
**Migration**: None; nothing replaces the feature. Knowledge keeps its own surfaces under "Close the knowledge feature's surfaces".
