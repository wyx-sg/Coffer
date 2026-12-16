## ADDED Requirements

### Requirement: Move the memory hub into a knowledge collection once
At a daemon start, when the vault's `memory/` folder holds any file, the system MUST create a collection Coffer keeps from the `blank` template, named `memory`, or `memory-2`, `memory-3` and so on when that name is taken, and move every file under `memory/projects/<project>/` to `<collection>/projects/<project>/` with its name and content unchanged. The creation and the move MUST land as one vault commit, after which the vault's `memory/` folder MUST be gone. When the folder holds no file, the system MUST remove it and create no collection. The step MUST run before the knowledge sweep's first round and MUST do nothing once the folder is gone.

#### Scenario: the memory hub becomes a collection
- **GIVEN** a vault whose `memory/projects/github.com-acme-payments/` holds `testing.md`, and no collection named `memory`
- **WHEN** the daemon starts
- **THEN** a `memory` collection exists holding `README.md` and `projects/github.com-acme-payments/testing.md` with the same text, the vault's `memory/` folder is gone, and the vault's history gained one commit for both
- **AND** the next start changes nothing

#### Scenario: a taken name moves the hub to the next free one
- **GIVEN** a collection named `memory` and a memory hub holding one file
- **WHEN** the daemon starts
- **THEN** the file lands in a new collection `memory-2`, and the existing `memory` collection is unchanged

#### Scenario: an empty memory hub is removed without a collection
- **GIVEN** a vault whose `memory/projects/` holds only empty folders
- **WHEN** the daemon starts
- **THEN** the vault's `memory/` folder is gone and no collection was created

## MODIFIED Requirements

### Requirement: Create collections only deliberately
A **collection** is one `knowledge` Resource, of one of two sorts: a collection Coffer keeps, which is a top-level subdirectory of the knowledge root, or a linked folder, which is a folder the person keeps elsewhere on this machine (see "Link a folder the person keeps themselves"). Either MUST be created deliberately — through the web UI's **New collection…** or **Link an external folder…**, or the `coffer knowledge create` and `coffer knowledge link` commands over the same routes — and MUST NOT be provisioned by a read, a write, a file an agent wrote, or an agent's working directory. The one collection the system creates itself is the one that carries the files of a memory hub it moves (see "Move the memory hub into a knowledge collection once"). Creating a collection Coffer keeps creates its directory and nothing inside it but the files of the template it starts from (see "Start a collection from a template"); linking a folder creates nothing in the folder.

#### Scenario: an unknown collection is an error, never auto-created
- **GIVEN** a knowledge root with no `typo` collection in it
- **WHEN** the web UI's read route is asked for the collection `typo`
- **THEN** it answers 404 and no `typo` directory exists afterwards: a read never provisions a collection

### Requirement: Deliver the catalogue through the coffer-guide skill
The catalogue MUST be carried by Coffer's own skill, `coffer-guide`, which MUST be an ordinary registered `skill` Resource — one master folder, `~/.coffer/derived/skills/coffer-guide/`, one resource, delivered by the predicate and the links every imported skill uses ([skill-manager](../skill-manager/spec.md) "Regenerate Coffer's builtin skill from the build", [skill-manager](../skill-manager/spec.md) "Deliver a skill only where it is enabled and in scope", [skill-manager](../skill-manager/spec.md) "Deliver a skill as a directory link"). This layer contributes the **text** and nothing else: it renders, and the skill kind writes, registers and delivers.

This layer MUST NOT push anything into a session and MUST NOT write into any agent's own memory files: knowledge is pulled, and Coffer installs no hook that hands a session anything at start. Coffer's own skill is indistinguishable from an imported one everywhere the skill kind touches it — listed, scoped, enabled, delivered, verified for drift and repaired by the same code — and the only thing that sets it apart is that its master folder is Coffer's to rewrite and its deletion is refused.

#### Scenario: Coffer's own skill is an ordinary skill resource
- **GIVEN** a daemon starting with a collection holding documents
- **WHEN** the boot refresh runs
- **THEN** there is one `coffer-guide` master folder under `~/.coffer/derived/skills/` and one `skill:coffer-guide` resource carrying the `builtin` source, and the skills listing shows it beside the user's imported skills
- **AND** this layer has written nothing into any agent's own skill directory itself, and nothing into any agent's memory files

### Requirement: Keep the handshake instructions to what a skill cannot carry
The MCP gateway's own `initialize` instructions MUST stay within their character cap and MUST carry only what a skill cannot: what Coffer is, the name of its one built-in tool (`coffer__search_tools`) so it is recognisable in a tool list, one line, while the knowledge feature is on, saying that Coffer's knowledge is Markdown read with the agent's own file tools, one line saying that Coffer's own logs are read with `coffer log`, the tiering sentence when tools are actually hidden this session, and a pointer to the `coffer-guide` skill for everything else. It MUST NOT restate the manual, MUST NOT name a retrieval tool, and MUST NOT carry the catalogue — the catalogue is in the skill body, which costs a session nothing until a model opens it. A built-in tool whose experimental feature is switched off is not in the tool list, and the instructions MUST NOT name it either ([experimental-features](../experimental-features/spec.md) "Withdraw what a switched-off feature put in front of agents").

#### Scenario: name only the search tool in the handshake and point at the skill
- **GIVEN** a real daemon driven over its `/mcp` endpoint by the MCP SDK
- **WHEN** the client initializes, both with upstream tools hidden and with none hidden
- **THEN** the `instructions` text is within its character cap, names `coffer__search_tools`, names none of `coffer__write`, `coffer__recall` and `coffer__diagnose`, and points at the `coffer-guide` skill for the rest
- **AND** it names no retrieval tool and carries no collection catalogue

### Requirement: Merge the manual and the catalogue in the skill body
The skill's **body** MUST be one merged manual: Coffer's own — its one built-in tool, `coffer__search_tools`, and when to reach for it; the tiering contract that makes an unlisted upstream tool still callable; the knowledge root; that Coffer's own logs are read with `coffer log` and located with `coffer path logs`; that a skill's scripts keep their logs, operation journals and temp files under `~/.coffer/skill-data/<skill-name>/` (found with `coffer path skill-data`), never in the skill's own folder or elsewhere in `~/.coffer`, and that files there are deleted after the Skill working files retention window, so durable data does not belong there; that `coffer cli list` lists the command-line tools Coffer manages, what each is for and whether it is ready on this machine; that no Coffer tool waits on a human approval; and what does not belong in knowledge — **followed by** the catalogue: the path of the knowledge root, and, for each collection, its description, the folder its files live in, its rules file — to be read before writing there and followed over anything the guide would have the agent do by default — or, with none, that it is written the way its existing files are, and its entry file when it names one (see "Let each collection declare its own rules"). The catalogue MUST list no file by name. A collection that names an entry file MUST be listed by its Markdown file count only, since its entry page is how it is read; one that names none MUST give that count broken down by its top-level folders, its README left out, and say to search the folder, since an agent finds a file there with the search tools it already has. The catalogue is therefore as long as the collections' layouts, not their contents, and has no budget to exceed. The reasoning is [The Guide Catalogue Counts Files, It Does Not List Them](../../../docs/decisions/the-guide-catalogue-counts-files.md). A linked folder's section MUST say the same of it, give its path with the home folder written as `~`, and say that it is a folder the developer keeps with their own tools, which Coffer only shares, so it is not to be tidied or uploaded into; the catalogue MUST say that a linked folder is read at its own path, not under the knowledge root. It MUST instruct the agent to read those files with its own tools and to write what it learns that is durable into the collection by its rules, and to tidy and check a collection when asked (see "Teach writing and tidying in the guide"); a change to a file is carried by the sweep into the vault's history (see "Treat a direct file edit as a complete change"). One skill, not a set: a frontmatter description is resident in every session whether the skill is opened or not, while a body is paid for only when a model reaches for it, so a second skill would spend the resident budget again to describe something most sessions never open.

#### Scenario: the skill body carries the catalogue and the absolute root
- **GIVEN** a collection naming no entry file, holding two pages under `pages/`, a source in `sources/`, and its `AGENTS.md`
- **WHEN** the skill is rendered
- **THEN** its body names `AGENTS.md` as the collection's rules, gives its 4 Markdown files as 2 in `pages/`, 1 in `sources/` and 1 at the root, names no file, title or description, and carries the path of the knowledge root, and it instructs the agent to search the folder and read the files with its own tools
- **AND** the frontmatter `description` names the collection's subject, taken from the collection's own `README.md`, so a model matching on it has something to match

#### Scenario: a collection with a start page is listed by its start page
- **GIVEN** a collection whose README declares `rules: schema.md` and `entry: index.md`, holding twelve Markdown files
- **WHEN** the catalogue is rendered
- **THEN** the collection's section names `schema.md` as its rules and `index.md` as where to start reading, and gives its 12 Markdown files as a count
- **AND** it lists none of the files by name

#### Scenario: the catalogue grows with a collection's folders, not its files
- **GIVEN** a collection naming no entry file whose `pages/` holds two files, and the same collection holding two thousand
- **WHEN** the catalogue is rendered for each
- **THEN** the second names no file and differs from the first only in the counts it gives

#### Scenario: name one tool, the knowledge root and the log reader in the manual
- **GIVEN** a vault with one collection
- **WHEN** the skill is rendered
- **THEN** its manual names exactly one built-in tool, `coffer__search_tools`, and names none of `coffer__write`, `coffer__recall` and `coffer__diagnose`
- **AND** it names the knowledge root, tells the agent to write durable knowledge into a collection itself, by its rules, and names `coffer log` and `coffer path logs` as the way to read Coffer's own logs, and `coffer cli list` as the way to learn which command-line tools Coffer manages

#### Scenario: the manual says where a skill's scripts keep their files
- **GIVEN** a vault with one collection
- **WHEN** the skill is rendered, with or without the knowledge feature on
- **THEN** its manual says a skill's scripts write their logs, operation journals and temp files under `~/.coffer/skill-data/<skill-name>/`, found with `coffer path skill-data`
- **AND** it says never to write them inside the skill's own folder, that files there are deleted after the Skill working files retention window, and that durable data does not belong there
