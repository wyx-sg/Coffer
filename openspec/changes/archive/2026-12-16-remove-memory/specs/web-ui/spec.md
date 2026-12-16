## RENAMED Requirements
- FROM: `### Requirement: Keep the sidebar to its fifteen entries`
- TO: `### Requirement: Keep the sidebar to its fourteen entries`

## MODIFIED Requirements

### Requirement: Keep the sidebar to its fourteen entries
The sidebar's entries MUST be exactly these, at these routes: one ungrouped entry
and five groups — fourteen today, and no fifteenth without a spec change.
Settings is not an entry: it is a modal opened from the sidebar footer (see
"Open Settings as a modal from the sidebar footer"). Usage is not an entry:
it is a tab of Model providers (see provider-switching "Show metered usage on a
Usage tab of Model providers"). Custom
tools and CLIs are specified by "Manage custom tool groups on their own page" and "Show
every CLI a skill requires on the CLIs page". An
entry whose experimental feature is switched off (spec
[experimental-features](../experimental-features/spec.md) "Close every surface of a switched-off feature")
MUST be left out, and MUST appear on the next render after the feature is
switched on. Knowledge belongs to `knowledge` and
Scheduled tasks to `scheduled_tasks`; every other entry, Model providers, Sync, Conversations and Channels included, is
owned by no feature and is always there:

```
  Overview         /                  — the landing page
 AGENTS
  Agents           /agents            — the consumers (Bot icon)
  Model providers  /model-providers   — the endpoints agents' models are served from, and what requests through Coffer cost (tabs Providers | Usage)
 RUN
  Conversations    /conversations     — every agent's sessions, wherever they started, each opened in the agent's own terminal
  Channels         /channels          — the IM bots agents answer on
  Scheduled tasks  /scheduled-tasks   — prompts Coffer sends an agent on a schedule, each run a conversation of its own
 CAPABILITIES
  MCP servers      /mcp-servers       — the aggregated upstream servers
  Custom tools     /custom-tools      — HTTP APIs Coffer serves to agents as tools, in groups
  Skills           /skills            — what Coffer delivers to agents
  CLIs             /clis              — the command-line tools skills require
 CONTEXT
  Knowledge        /knowledge         — the collections under ~/.coffer/vault/knowledge/
 SYSTEM
  Secrets          /secrets           — every stored secret and what uses it
  Activity         /activity          — what changed, what was called, what broke
  Sync             /sync              — converging this vault with a git remote
```

#### Scenario: cold-start renders authenticated content
- **GIVEN** the user has never opened Coffer (localStorage is empty, no daemon.json in user HOME yet)
- **AND** every experimental feature is switched on
- **AND** `coffer daemon start` is running (so daemon.json exists in user HOME)
- **WHEN** they navigate to `http://localhost:5173/` in a real browser
- **THEN** the index renders the Overview page at `/`, with the sidebar and main content area, within 2 seconds
- **AND** the main content shows the Overview page (no generic error card)
- **AND** the sidebar lists exactly Coffer's operational surfaces — Overview; Agents, Model providers; Conversations, Channels, Scheduled tasks; MCP servers, Custom tools, Skills, CLIs; Knowledge; Secrets, Activity, Sync — with Overview under no heading and the rest grouped under "Agents", "Run", "Capabilities", "Context" and "System" headings, with no other entry
- **AND** no navigation entry is Settings; a labelled Settings row sits at the bottom of the sidebar

#### Scenario: a switched-off feature leaves the sidebar
- **GIVEN** a sidebar entry owned by a registered experimental feature that is switched off
- **WHEN** the app shell is rendered
- **THEN** the sidebar leaves that entry out and lists every other entry under its heading
- **AND** with every feature switched on, the sidebar lists all fourteen entries
- **AND** with every feature switched off, it lists only Overview, Agents, Model providers, Conversations, Channels, MCP servers, Custom tools, Skills, CLIs, Secrets, Activity and Sync

### Requirement: Give each listed resource kind one sidebar entry
Every resource kind with a list UI MUST have exactly one sidebar entry — today five
kinds (`mcp_server`, `skill`, `knowledge`, `provider`, `channel`), five
entries — filed by what the user comes to do with it rather than under one
Resources heading, because "resource" is the framework's storage word, not a
word a user navigates by:

- **Model providers** is filed under Agents, not Capabilities or Settings: a
  `provider` is `{protocol, base_url, secret_ref}`, the endpoint and key an
  agent's model is served from, and the connection and model are chosen per
  agent in that agent's Change model dialog (spec
  [provider-switching](../provider-switching/spec.md) "Offer every connection operation over REST and in the web UI").
- **Channels** is filed under Run, beside Conversations and not merged into it:
  Conversations is where a person finds every session of every agent — a channel's among
  them — and opens or starts one in the terminal, while a channel is an IM bot set up once
  and revisited rarely. The conversations a channel carries are listed on the Conversations
  page with its badge (spec [chat](../chat/spec.md) "Show every agent's sessions on the
  Conversations page"), reached from the channel's Overview by one link; the Channels page
  holds setup, status and settings only.
- **MCP servers** and **Skills** are filed under Capabilities; **Knowledge** under
  Context.
- **Custom tools** are `mcp_server` resources of the HTTP API transport, one per
  group of tools. They share the gateway's machinery with every
  other server but get their own entry under Capabilities, so a user looking for
  "make my own tool" finds it; the MCP servers entry lists the other servers and
  the Custom tools entry these, so each resource still appears under exactly one
  entry.

**CLIs** is not a resource kind: it lists the commands skills require, with their
presence and version (see "Show every CLI a skill requires on the
CLIs page"), and sits under Capabilities beside Skills.

Agents are stored as resources of kind `agent` but are the consumers of the
others, so the Agents entry heads the Agents group and no agent is listed on a
Capabilities or Context page. **Secrets** is not a resource kind — it is the
secret store every kind cites into — and sits under System (see "Manage
stored secrets on the Secrets page").

#### Scenario: each listed resource kind has one sidebar entry
- **GIVEN** the app shell is rendered with every experimental feature switched on
- **WHEN** the entries for resource kinds are read
- **THEN** MCP servers, Custom tools, Skills, Knowledge, Model providers and Channels each appear exactly once, under Capabilities, Capabilities, Capabilities, Context, Agents and Run respectively
- **AND** the MCP servers and Custom tools entries open `/mcp-servers` and `/custom-tools`, and a custom-tool group is not listed on the MCP servers page
- **AND** no heading reads "Resources"

### Requirement: Call a surface by one name everywhere
A surface MUST carry one name in every place it is named — sidebar, page header,
welcome panel, command palette and dialogs — because a surface the user reaches
two ways must not have two names. The names are these, in English and 中文, and
nothing else:

| English | 中文 |
| --- | --- |
| Overview | 总览 |
| Agents (group and entry) | 智能体 |
| Model providers | 模型提供商 |
| Run (group) | 运行 |
| Conversations | 对话 |
| Channels | 消息渠道 |
| Capabilities (group) | 能力 |
| MCP servers | MCP 服务器 |
| Custom tools | 自定义工具 |
| Skills | 技能 |
| CLIs | 命令行工具 |
| Context (group) | 上下文 |
| Knowledge | 知识 |
| System (group) | 系统 |
| Secrets | 密钥 |
| Activity | 活动 |
| Usage (a tab of Model providers) | 用量 |
| Sync | 同步 |
| Settings | 设置 |

In Chinese an agent MUST be called **智能体** everywhere the UI names one —
headings, page titles, buttons, dialogs and prose — never "Agent" or 代理.

#### Scenario: a surface carries one name in the sidebar and on its page
- **GIVEN** the UI in English and then in 中文
- **WHEN** each sidebar entry's label is compared with the title its page shows
- **THEN** the two are the same words for every surface in both languages
- **AND** in 中文 the group headings read 智能体, 运行, 能力, 上下文 and 系统, and no zh string names an agent as "Agent"

### Requirement: Use one shared table for every list surface
Every list surface that is a table — agents, the rounds
on Sync's Status tab — MUST use one shared table. It is searchable, filterable
and paginated where its list needs that, and it behaves the same everywhere:

- the filter row is the search first (`/` focuses it), then the pills, then
  **Clear filters** while anything is set, and shows no result counts;
- only number and time columns sort, in three states (one direction, the other,
  then the page's own order);
- a list that is bounded in memory shows whole, and past 100 rows grows 100 at a time as its
  end scrolls into view, with no button to press and no page-size setting; a list that can
  outgrow that pages by cursor and loads on scroll;
- a time reads relative while recent ("3 h ago") and as a date ("Aug 12") after;
- rows are selected with the header checkbox, a bar over the table reads "N of M
  selected" with the actions that apply, it holds no select-all of its own, and
  **Esc** clears the selection;
- a row's detail that opens beside the list opens in the one right-hand drawer,
  640 wide over a dimmed page, resized by dragging its left edge and widened as
  far as it goes by its **Maximize** button until **Restore** or a drag, closed
  by **Esc**, a click outside or its ✕, with focus returning to the row.

The rules above have their exceptions: Sync's rounds table, whose quiet rounds
fold into one row, has no search or filter. A row click MUST open that item's
detail page, or for a sync round, its drawer. The Model providers, Channels, MCP
servers, Custom tools, Skills and CLIs pages are lists beside a reading pane
instead: a filterable list of rows, each a link that opens its item in the pane
at the item's own address, so a row click opens the item there; the same holds
for the rows of an agent's Skills, MCP servers and Plugins tabs, where the row
opens the dialog or page its name opens. A click anywhere on such a row MUST do
what a click on its name does, except when it lands on a control inside the row
(a button, link, switch, checkbox, menu item or input), carries a modifier key,
or ends a text selection; the name stays a real link or button, so keyboard
focus, Cmd/Ctrl-click and middle-click keep working. Knowledge is
its collection tree beside the pane in the same way, opening in the drawer. Activity's tabs share one
record list of their own, each row opening its record (see "Filter each
Activity tab and expand any row"). Sync's Remote tab is not a list surface: it
is the remote's settings, and the machine registry on its Machines tab is a
small plain table.

#### Scenario: a selection bar counts the rows and Esc clears it
- **GIVEN** a list with several rows
- **WHEN** the user ticks two rows, and then presses Esc
- **THEN** a bar reads "2 of N selected" with the actions that apply and holds no select-all, and Esc leaves no row selected and no bar

#### Scenario: a click anywhere on a list row opens its detail
- **GIVEN** the Skills library, the MCP servers list or an agent's Plugins tab showing at least one row
- **WHEN** the user clicks the row's empty space or a plain text cell, and then, on another row, clicks its switch or ⋯ menu
- **THEN** the first click opens that item's detail page or dialog, and the second only toggles or opens the menu without opening a detail

#### Scenario: a row click opens the item's detail page
- **GIVEN** a list surface showing at least one row
- **WHEN** the user clicks the row, or presses Enter on it
- **THEN** the app navigates to that item's detail page

#### Scenario: a drawer maximizes and restores
- **GIVEN** a record open in the shared drawer
- **WHEN** the user chooses Maximize, and then Restore
- **THEN** the drawer first takes the page's width but for a strip on the left, then returns to its dragged width

### Requirement: Let the user choose an external editor
The General tab MUST also expose a **preferred external editor**: the
application Coffer uses when the user opens a managed file, or its containing
folder, from a read-only file viewer or file list — a knowledge document, a
skill file, an agent's config file, a conflicting sync file's copy.
These open in that editor because Coffer edits none of them itself. The default
is the operating system's
default application; the user MAY override it by picking an editor the daemon
detected as installed (enumerated via `GET /api/v1/fs/editors`,
[daemon](../daemon/spec.md) "Open and reveal existing absolute paths"; a browser cannot list installed applications) or by entering
a custom application or launch command. Like the other display preferences the
value is persisted in `localStorage` and never sent to the daemon, except
transiently as the target when opening a file.

#### Scenario: general tab persists the preferred editor
- **GIVEN** the user opens the General settings tab
- **WHEN** they set a preferred external editor (by picking a detected editor or entering a custom launch command)
- **THEN** reloading the page shows the same preferred-editor value
- **AND** clearing the override restores the operating-system default

### Requirement: Group the sidebar by what the user comes to do
The sidebar MUST be grouped by what the user comes to Coffer to do, so that each
heading names one intent and a new entry has one obvious home. There are five
groups, under headings in this order:

- **AGENTS** — set up the agents and the models they run on: Agents, then Model
  providers. Agents come first because they are the subject of the product; a
  provider is the endpoint and key each agent's model is served from.
- **RUN** — see and start what agents are working on, and set up the IM bots that put them
  to work: Conversations, then Channels.
- **CAPABILITIES** — give agents things they can do: MCP servers, Custom tools,
  Skills, then CLIs.
- **CONTEXT** — give agents things they know: Knowledge.
- **SYSTEM** — look after Coffer and what every other part shares: Secrets,
  Activity, then Sync.

Settings sits in no group: it is machine-level configuration visited rarely, so
it opens as a modal from the sidebar footer rather than taking an entry (see
"Open Settings as a modal from the sidebar footer").

**Overview**, the landing page, MUST sit above the five groups under no heading:
it summarises all of them, so filing it under one would misname it.

A new entry MUST join the group that names what the user comes to it for, and no
group may grow past five entries; growth that is more of an existing thing — one
more agent, channel or custom tool — is a row inside that thing's page, not an
entry. A group whose every entry is left out (see "Keep the sidebar to its
fourteen entries") MUST leave its heading out too, so no heading stands over
nothing. The decision and the options it was weighed against are in
[The Sidebar Is Grouped by What the Person Comes to Do](../../../docs/decisions/sidebar-grouped-by-what-the-person-comes-to-do.md).

#### Scenario: the sidebar groups entries by what the user comes to do
- **GIVEN** the app shell is rendered with every experimental feature switched on
- **WHEN** the sidebar lists its entries
- **THEN** Overview comes first, under no heading, and the rest sit under five headings in the order Agents, Run, Capabilities, Context, System
- **AND** Agents holds Agents then Model providers, Run holds Conversations, Channels then Scheduled tasks, Capabilities holds MCP servers, Custom tools, Skills and CLIs, Context holds Knowledge, and System holds Secrets, Activity and Sync

#### Scenario: a group with every entry switched off leaves the sidebar
- **GIVEN** a group whose every entry is owned by a registered experimental feature that is switched off
- **WHEN** the app shell is rendered
- **THEN** the sidebar shows no heading for that group, and the other headings and their entries are unchanged

### Requirement: Open Settings as a modal from the sidebar footer
Settings MUST NOT be a navigation entry: it is not one of the sidebar's fourteen
entries and belongs to no group. It MUST open as a large modal over the current
page from three places: a labelled **Settings** row — a gear icon and the word
Settings, not an icon-only button — at the bottom of the sidebar; the ⌘,
shortcut on macOS and Ctrl+, elsewhere, from any page; and the command palette's
Settings tabs. On the collapsed icon rail the row MUST shrink to the gear icon
with a tooltip reading Settings and its shortcut. The row MUST show as active only while the
modal is open, and never mark the page underneath as not current. The row shows
no daemon state — no status dot, no words, no corner dot on the rail — and, like
the shortcut, always opens General; the daemon's state is told by the
reconnecting bar and the offline page. Settings is machine-level
configuration a user visits rarely, so it takes no place in the sidebar
beside the pages used every day, the convention of desktop applications' own
preferences windows.

The modal MUST stay addressable by route: each tab is `/settings/<tab>`
(General, Security, Data, Daemon, Features, About — see "Organise Settings into six
tabs"), and while it is open the address bar and history carry that route,
so a deep link, a reload, a link from another page (such as a link
to `/settings/daemon`) or the palette opens the modal on that tab.
Opening it from a page MUST keep that page rendered underneath, unchanged.
Closing it — the close control, Escape, or a click outside it — MUST return to
the page underneath at that page's own route. A deep link opened with no page
underneath, as on a fresh load of `/settings/daemon`, MUST render the modal over
Overview, and closing it lands on `/`. Browser Back from an open modal MUST
close it and return to the page underneath.

#### Scenario: the Settings row opens Settings over the current page
- **GIVEN** the user on `/mcp-servers`
- **WHEN** they click the labelled Settings row at the bottom of the sidebar
- **THEN** the Settings modal opens on General, the URL reads `/settings/general`, and the MCP servers list stays rendered underneath
- **AND** the Settings row shows as active while the modal is open and not after it closes, and the fourteen navigation entries do not include Settings

#### Scenario: the collapsed rail keeps Settings as a gear with a tooltip
- **GIVEN** the sidebar collapsed to its icon rail
- **WHEN** the user points at the gear icon and clicks it
- **THEN** the gear carries no word and no daemon state, a tooltip reads Settings and its shortcut, and the click opens the Settings modal on General

#### Scenario: the keyboard shortcut opens Settings
- **GIVEN** the app open on any page, with focus outside a text field
- **WHEN** the user presses ⌘, on macOS or Ctrl+, elsewhere
- **THEN** the Settings modal opens on General over that page

#### Scenario: closing Settings returns to the page underneath
- **GIVEN** the Settings modal opened from `/activity` and switched to its Data tab
- **WHEN** the user presses Escape, and again after reopening it and pressing browser Back
- **THEN** each time the modal closes and the app is on `/activity`, with the Activity page as it was

#### Scenario: a deep link opens a Settings tab
- **GIVEN** a fresh load of `/settings/daemon`
- **WHEN** the route resolves
- **THEN** the Settings modal opens on its Daemon tab over the Overview page
- **AND** closing it lands on `/`

#### Scenario: the palette opens a Settings tab over the current page
- **GIVEN** the user on `/agents`
- **WHEN** they open the palette, type "data" and press Enter
- **THEN** the Settings modal opens on its Data tab at `/settings/data`, with the Agents page underneath

### Requirement: Show what needs the user and each area's health on Overview
Overview MUST answer "is everything OK, and what needs me?" at a glance, from
the capabilities' own reads and never a route of its own. **Needs you** comes
first: one row per item of the attention list ([resource-framework](../resource-framework/spec.md)
"Report what needs a person across every kind"), most severe first and then
oldest, each with its resource and kind, the reason in a sentence, since when
where that is known, and exactly one action that opens the page — or the tab —
where the item is dealt with. The name and the action MUST land on the item
itself, never on a list the person has to search: its detail page with its row
selected in the list (and scrolled into view), a skill-store folder no skill
claims open under the Skills page's **Not in your library**, a missing secret
open on Secrets, a stopped sync round on its own review page (conflicts,
a first join's differing files). Only an item that names no
single thing (all missing secrets on this Mac, a check that failed) opens its
area's page. The action reads what it does for that kind and
reason, not the bare verb — a channel's check is **Reconnect channel**, sync's
review **Review sync** — behind a
small icon for its verb (a key for a secret, an eye for a review, a plug for connecting,
a wrench for repairing, a refresh for checking or testing again), and the reason
may wrap to two lines before it is cut, its whole text on hover. An action that is a non-GET call into Coffer's
own state needing no preview — testing an MCP server again, probing a command
again — MUST run in place instead: the button turns into a disabled
"Retrying…" or "Checking…", the reason gains an accent line ("Starting
postgres… it leaves this list once it answers."), and that lasts until the
attention list has been read again after the call; a row still listed then
returns to its button, and a failed call returns it at once with the error as
a toast. Every other action — connecting an agent or repairing its config
(writes into the agent's own files, previewed on their page), adding a secret,
turning approval on, and every read-only review — keeps opening its page. Every row MUST also
carry the hand-off split button, Hand off to <Agent> ▾ with Copy prompt behind it, and a ⋯ menu
holding Ignore — the daemon's prompt as given (every item carries one, the
kind's own where it has one); the list scrolls inside a frame of about six
rows, under its title, which shows how many items it holds. An attention source that failed MUST be named
above the rows in one muted status line, saying that what it would report is missing. Rows MUST clear
themselves as problems resolve: the page follows the daemon's event stream and
rereads the list when an `attention` change arrives. **Health** follows: one
tile per sidebar area whose feature is switched on — Agents, MCP servers,
Skills, Knowledge, Model providers, Channels, Sync, Custom tools, CLIs,
Secrets and Usage, in that order (Conversations show in Recent activity) —
each with a status word drawn from that area's attention items (Secrets, which
has no attention source, words its own list: a secret missing on this machine is
a warning, one nothing uses is plain subtle text with no dot; Usage shows its
period, "Last 24 h", and no health), a count from its own list and a one-line
summary, opening the area's page — Usage, which is a tab of Model providers, opening that tab; an area with no backend has no tile. Agents
and Channels count "1 of 2" with the unit "connected" — for Agents only the
items about connecting count — and Channels names the reconnecting one ("SeaTalk
reconnecting since 13:41"), otherwise the names joined with " · ". Knowledge's
line reads "4 collections · edited today 13:30", Sync's number is when its last round ended ("4 min ago", "last round")
over "1 behind · 0 ahead", and Usage counts the tokens of the last 24 hours in
one decimal ("2.1M"). A CLI tile words its problem by reason when every item
shares one ("1 missing") and generically
("2 need attention") otherwise. Each tile loads and fails
on its own: a failed tile says what failed, shows the failed request in mono
("GET /api/v1/overview · knowledge · 503 · trace 01JA2M7X4Q"), and offers Retry
and a link to its page while the rest of the page keeps working. **Recent activity** lists the last few changes
with a link to Activity, leaving out changes to a resource whose experimental
feature is switched off. With nothing needing the user the list is a calm "all
good" card rather than an empty space, with one sentence on what is fine — the
agents connected, the servers answering and, while sync is on and has nothing
held, the vault in sync — each clause only for an area with something to report. With no agent registered the page is
the first-run panel alone: the supported agents with their config folders and
whether each was found on this machine, the found ones ticked, and **Review
and connect** opening the connection review for the ticked ones (every file
change shown before Coffer writes it); with none found it says so and its first
step is **Scan again**, each agent not found carrying an **Install** link to its
official install page; both offer adding an agent by hand, and the first step
for what agents share follows.

#### Scenario: overview lists what needs the user, most severe first
- **GIVEN** two failing MCP servers, one failing for five hours and one for two, a skill whose link drifted an hour ago, and an agent the user has not connected
- **WHEN** the user opens Overview
- **THEN** Needs you lists the older failing server first, then the other, then the skill, then the agent, each with its reason, since when where that is known, and one action opening the page or tab where it is dealt with

#### Scenario: a needs-you row opens with its item selected
- **GIVEN** a folder in Coffer's skill store that no skill claims, a skill whose secret is not set, and a sync round stopped on conflicts
- **WHEN** the user follows each row's action from Needs you
- **THEN** the folder opens selected under Not in your library, the secret opens on Secrets, and the conflicts open on their review page

#### Scenario: health tiles carry the numbers and lines of Overview's board
- **GIVEN** two agents where one is not connected, a reconnecting channel, a knowledge collection edited a minute ago, a sync round that ended 4 minutes ago with one commit behind, a command that is missing, and a secret nothing uses
- **WHEN** the user opens Overview
- **THEN** Agents reads "1 of 2 connected" and "1 to connect", Channels "0 of 1" with "SeaTalk reconnecting since" a time, Knowledge "1 collection · edited" a time, Sync "4 min ago", "last round" and "1 behind · 0 ahead", CLIs "1 missing", Secrets "1 unused", and Usage "2.1M" with "Last 24 h"

#### Scenario: a row's action that runs in place shows it is in progress
- **GIVEN** a failing MCP server in Needs you whose action is to test it again, and an agent row whose action is to connect it
- **WHEN** the user clicks the server's action
- **THEN** the server's button reads "Retrying…" and is disabled, its reason carries "Starting <name>… it leaves this list once it answers.", and the test is called once
- **AND** once the list is read again with the server still listed, its button returns to normal, while the agent row's action stayed a link to its page throughout

#### Scenario: a needs-you row offers the item's hand-off in its menu
- **GIVEN** an attention item carrying a hand-off prompt, and a managed agent available
- **WHEN** the user opens the split button's menu and chooses Copy prompt, then presses Hand off to <Agent>
- **THEN** the daemon's prompt is copied as given, and Hand off to <Agent> starts the hand-off agent in the preferred terminal with the prompt sent
- **AND** with no managed agent available the row offers a Copy prompt button only, and every row's ⋯ menu ends with Ignore

#### Scenario: overview shows a calm card when nothing needs the user
- **GIVEN** an attention list with no items and no failed source, two connected agents, two enabled MCP servers and sync on with nothing held
- **WHEN** the user opens Overview
- **THEN** Needs you shows "Nothing needs you" with when it was checked and the sentence "Both agents are connected, 2 servers are answering and your vault is in sync. Anything that needs you shows up here.", and the health tiles show their areas as fine

#### Scenario: a needs-you row's action reads what it does for its kind
- **GIVEN** an attention item on a channel whose verb is check, and one on sync whose verb is review
- **WHEN** the user opens Overview
- **THEN** the channel's action reads Reconnect channel and carries an icon, and sync's reads Review sync

#### Scenario: overview welcomes a first run with the agents to connect
- **GIVEN** a vault with no agent registered
- **WHEN** the user opens Overview
- **THEN** the page offers to connect the supported agents, naming which were found on this machine, followed by the first step for what they share
- **AND** with no supported agent found it says none was found and offers Scan again in place of connecting

#### Scenario: one area failing to load leaves the rest of overview working
- **GIVEN** the skills read fails while every other read answers
- **WHEN** the user opens Overview
- **THEN** the Skills tile says it could not load, with the failed request in mono, Retry and a link to Skills, and every other tile and the Needs you list render

#### Scenario: overview hides an area whose backend or feature is off
- **GIVEN** an area owned by a registered experimental feature that is switched off
- **WHEN** the user opens Overview
- **THEN** there is no tile for that area, while Custom tools, CLIs, Secrets and Usage each have one

#### Scenario: a resolved problem leaves overview on its own
- **GIVEN** Overview open with one item in Needs you
- **WHEN** the problem is resolved and the daemon announces an `attention` change
- **THEN** the page rereads the attention list and the row disappears without a reload

### Requirement: Match a list's search on names only
A search box over a list of named things — MCP servers and their tools, resources
and prompts, skills, channels, model providers, custom tool groups, secrets and
what uses a secret, an agent's skills, plugins and MCP servers,
and a picker's options — MUST match the item's name (its title too, where it has
one) and nothing else: not its description, endpoint, host, path, kind or the
names of what it contains. A hook has no name, so the agent's own hooks match on
their command. Searches over records — Activity, conversations, a document's
text — are not lists of named things and keep matching their text.

#### Scenario: a search does not match descriptions
- **GIVEN** a server whose tools' descriptions all contain "does" and whose names do not
- **WHEN** the user searches its Tools tab for "does"
- **THEN** no tool is listed

### Requirement: Group the Data tab by what kind of data it is
The Data tab MUST show what Coffer stores in three blocks, one per kind of data
([Storage Is Five Classes by Nature](../../../docs/decisions/storage-is-five-classes-by-nature.md)),
and no other — in particular no "This Mac only" block, since what is true of this
machine only is a setting shown on the tab it belongs to:

- **Vault** — the git repository at `~/.coffer/vault/` holding the user's
  configuration, skills, knowledge and encrypted secrets, a repository whether
  or not it syncs ([vault-storage](../vault-storage/spec.md) "Keep the vault a
  git repository whether or not it syncs"): its size (with its history), how
  many versions it holds, when and by whom it last changed, whether it syncs to
  a remote or is this machine's only copy, and **Open folder**, whose tooltip
  names the folder (no separate location row).
- **Local content** — what is not synced and the user must back up themselves:
  channel attachments and media only, with their size and **Open
  folder**, and one short line saying how they are kept: "Include this folder in
  your own backups." under keep forever, or that attachments are deleted
  automatically after N days. Its **Attachments** row is the retention of those
  files, a Keep forever switch and a number of days (30 by default) that auto-saves like
  every History row, and shortening it asks first, counting the files the shorter
  window deletes.
- **History** — the retention of each record kind — changes, tool calls,
  **Skill working files** (the logs, journals and temporary files skill scripts write under `~/.coffer/skill-data`, 30 days by default, a row whose confirmation counts files) and **Config backups** (the copies Coffer keeps of an agent's config file before it rewrites it, under `~/.coffer/config-backups`, 30 days by default, with the newest copy of each file always kept; a row whose confirmation counts files) — Keep forever or a number of days, cleaned up by the retention
  worker's schedule (at daemon start and every six hours), and, under the tool
  calls row, a **Record tool call content** switch (on by default; [mcp-gateway](../mcp-gateway/spec.md)
  "Switch call content recording per machine") whose help says that arguments and
  results are kept with secrets masked and that turning it off keeps metadata only, with a
  **Clear expired now** action behind a confirmation, which reports what it
  removed; the last cleanup reads "Last cleared today at 12:00 — 1,284 rows" ("30 Sep at 12:00" for another day); a saved value survives a reload. Shortening a
  window (or turning Keep forever off) MUST ask first, and the confirmation
  MUST say how many records the shorter window deletes at the next cleanup and
  how many the table holds now and would hold after, counted by the daemon
  without deleting anything. **Clear expired now** also removes attachments past their window and reports them, and skill working files and config backups past theirs, as files. A refused save MUST say so above the blocks with
  **Try again**, name the window still in place, and mark the row "Not saved".
There is no cache block and no action that clears a cache: what Coffer rebuilds on its own
under `~/.coffer/derived/` is not shown. Edits auto-save, like every settings surface: there is no Save button.

#### Scenario: retention period persists across reload
- **GIVEN** the user opens the Data settings tab
- **WHEN** they turn off "Keep forever" for a record kind in History, set a specific number of retention days, and commit the field (blur or Enter), which auto-saves
- **THEN** reloading the page shows the same retention-days value that was saved

#### Scenario: the data tab shows three blocks and no this-mac block
- **GIVEN** a vault with versions and channel media on disk
- **WHEN** the user opens `/settings/data`
- **THEN** it shows Vault (size, versions, Open folder), Local content (attachments and media, size, Open folder, not synced, and the Attachments retention row) and History (retention for changes, tool calls, skill working files and config backups, the Record tool call content switch, and Clear expired now)
- **AND** it shows no Rebuildable cache block, no Clear cache action and no This Mac only block

#### Scenario: the attachments retention is set where the attachments are listed
- **GIVEN** attachments kept for 30 days
- **WHEN** the user opens `/settings/data`
- **THEN** Local content has an Attachments row at 30 days and says attachments are deleted automatically after 30 days, and History has no Attachments row
- **AND** after the user turns Keep forever on, the line reads "Include this folder in your own backups." and the choice is saved

#### Scenario: skill working files are kept for a chosen window
- **GIVEN** the `skill_data` policy at 30 days
- **WHEN** the user opens `/settings/data`
- **THEN** History has a Skill working files row at 30 days, after Tool calls
- **AND** shortening it asks first and the confirmation counts files, not records

#### Scenario: shortening a retention window counts what it deletes
- **GIVEN** Tool calls kept for 30 days, some of them older than 7 days
- **WHEN** the user sets the tool calls window to 7 days
- **THEN** a confirmation asks "Keep tool calls for 7 days?", says how many calls older than 7 days the next cleanup deletes, and shows the count now and after
- **AND** nothing is deleted or saved until the user confirms

#### Scenario: clear expired now removes what retention has passed
- **GIVEN** changes kept for 7 days and changes older than that
- **WHEN** the user chooses Clear expired now and confirms
- **THEN** the older changes are removed and the rest remain, as the scheduled cleanup would have done
- **AND** the page reports how many records it removed, by record kind

#### Scenario: config backups are kept for a chosen window
- **GIVEN** the `config_backups` policy at 30 days
- **WHEN** the user opens `/settings/data`
- **THEN** History has a Config backups row at 30 days, after Skill working files, whose help text says the newest backup of each file is always kept
- **AND** shortening it asks first and the confirmation counts files, not records

#### Scenario: tool call content recording is switched on the Data tab
- **GIVEN** recording on, its default
- **WHEN** the user turns Record tool call content off on `/settings/data` and reloads
- **THEN** the switch reads off, and calls made from then on open with "Content was not recorded for this call"

### Requirement: Draw Mermaid diagrams in every Markdown preview
Every place the UI renders Markdown — a knowledge file, a skill's file, an agent's file, and conversation and channel text — MUST draw a fenced
block whose language is `mermaid` as its diagram, for every diagram type the
bundled Mermaid draws, in the palette of the current light or dark theme.
Mermaid MUST be loaded only when a page holds such a block, and MUST run with
its strict security level, so a diagram never runs code, opens a link by
itself or renders HTML labels. A block that cannot be drawn MUST show its
source as a code block, with one line saying the diagram could not be drawn.
Nothing is sent anywhere to draw a diagram. Other fenced blocks are unchanged.

#### Scenario: a mermaid block shows as its diagram
- **GIVEN** a Markdown file holding a ```` ```mermaid ```` flowchart
- **WHEN** it is shown in Preview
- **THEN** the diagram is drawn in place of the block, and Mermaid was set up with its strict security level

#### Scenario: a diagram that cannot be drawn shows its source
- **GIVEN** a ```` ```mermaid ```` block with a syntax error
- **WHEN** it is shown in Preview
- **THEN** its source shows as a code block under a line saying the diagram could not be drawn

#### Scenario: conversation text draws diagrams and keeps Copy on code
- **GIVEN** an agent reply holding a ```` ```mermaid ```` block and a shell block
- **WHEN** the reply is shown
- **THEN** the diagram is drawn, and only the shell block carries a Copy button
