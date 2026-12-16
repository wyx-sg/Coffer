## MODIFIED Requirements

### Requirement: Audit every lifecycle change
The system MUST record an audit entry for every lifecycle change to any resource or
capability, including the actor — the originating surface (CLI / API / UI), `system` for the
daemon's own work, `sync` for a change applied from the sync remote, `human` for an edit a person or an agent made to
a vault file on disk that Coffer found and committed, a domain actor a kind names itself, such as `user`,
`channel`, an agent's name, or `agent` for a knowledge write whose session reported no agent. Every lifecycle change made
through any surface — REST, CLI, or a kind's own command — MUST appear in the audit log
with the originating actor, and no surface can mutate a resource without one. Entries
MUST be readable through the REST route, the Activity page and `coffer log audit`, filterable by kind, resource, event type and
time, and MUST carry both the resource's stable identity and the label it carried at
that moment, so a trail survives a rename while each row keeps saying what the resource
was called then. Filtering one resource's history MUST key on that identity and not on
the label: a label cannot tell a renamed resource from a deleted one whose name was
later taken, and rendering two objects' histories as one is a worse answer than a short
one. The event-type vocabulary is shared: this spec defines the resource and retention
events and every kind contributes its own, so one record answers "what happened" for the
whole vault rather than each kind growing a private log.

An entry's `details` MUST say what changed, not only that something did: a value that
changed carries its value before and after (a name, a scope, a switch, a retention period,
a provider), an action over several things names them or counts them (the agents, files,
skills or pages it touched), and an action with a cause the caller knows names it. A text
edit to a vault file Coffer writes or commits — a knowledge page, a skill
file — carries a unified diff of the edit, cut at 8 KB (UTF-8) with `diff_truncated: true`
and its size before the cut (`diff_bytes`). `details` MUST NOT hold a secret value: a
secret is named by its reference, and a resource's configuration passes its kind's
redactor first. Every audited event is also written to `daemon.log` as one `coffer.<event>`
line carrying the actor, the resource and the entry's `details`, cut at 2 KB with
`details_truncated: true`.

#### Scenario: audit lifecycle changes
- **GIVEN** the user performs any add / enable / disable / update / delete on a server or capability,
- **WHEN** they open the Activity page's audit tab or run `coffer log audit`,
- **THEN** they see one row per change with actor, timestamp, and a payload describing what changed.

#### Scenario: a rename and a knowledge edit say what changed
- **GIVEN** a skill renamed from `notes` to `journal`, and a knowledge page whose one line was edited
- **WHEN** the audit log is read
- **THEN** the rename's details carry `notes` before and `journal` after
- **AND** the edit's details carry a unified diff with the line removed and the line added

#### Scenario: the daemon log line carries the event's details
- **GIVEN** a retention period changed from 30 to 7 days
- **WHEN** `daemon.log` is read
- **THEN** its `coffer.retention_updated` line carries the actor, the table and both periods

### Requirement: Offer every management operation on the command line
Every management operation a person can do on a web UI page or in the desktop
app MUST have a `coffer` command, so an agent can do it as well: creating,
reading, changing and deleting resources, switching them on and off, their
reach, connecting agents, model providers, MCP servers, custom tools, channels,
managed CLIs, skills, knowledge management, secrets and approvals,
activity, sync and settings. A command MUST call the same REST route the page
calls, so the daemon's validation, audit and lifecycle are the same whoever
acts; it MUST NOT reimplement a route or reach the vault's files, `runs.db` or
ciphertext directly. Exempt are only plain file contents a spec declares
directly readable or editable — knowledge documents, a skill's
files, an agent's own config and native-memory files — which an agent reads and
edits with its own tools, and acts whose whole meaning is the window a person
sits at (a native folder picker, opening a file in an editor, terminal or
Finder). Registering, binding, reach, delivery and history restore stay
commands even where what they manage is a file. A command that needs a
person's presence (approving, revealing, writing a key backup) MUST hand that
step to the desktop app's own presence check.

Every such command MUST be recorded in one registry in the CLI package with
the UI operation it stands for and the route(s) it calls; the few commands that
stand for no UI operation (a program runs them, they work while the daemon is
down, or a hand-off names them) are recorded with that reason instead. A test
MUST compare the registry with every route the web UI calls and every command
the desktop shell exposes, and fail on a route or shell command with no command
and no recorded exemption; MUST run every declared command against a recording
transport and assert it calls the route it records; and MUST assert every leaf
of the live command tree is either recorded or has a reason, and every group's
`--help` renders. The coverage table — UI operation, route, command, acceptance
test — is generated from the registry into the CLI reference, in English and
Chinese.

Every command MUST share one contract: `--json` prints the daemon's answer on
standard output and a failure as `{"error": {"code", "message", "details"},
"exit_code"}` on standard error; a body is read from `--data '<json>'`,
`--data @file` or `--data -` (standard input), with repeatable `--set
key=value` merged over it; nothing prompts unless standard input is a terminal
and the command asks for a secret; the daemon's error codes pass through
unchanged; and the exit codes are 0 ok, 2 usage, 3 daemon unreachable, 4 not
found, 5 conflict, 6 invalid input, 7 upstream test failed, 8 secret, 9 approval
pending (with the approval ids and the command that approves them), 10 git
needed, 11 presence not confirmed, 12 desktop app unavailable and 13 a wait
ran out, with 1 for any other failure (a switched-off feature among them). An
operation that runs on after its request returns offers a status command and a
way to wait for its result.

The contract MUST hold on every path, not only the daemon's answer: a name the
command resolves to nothing, a refusal read by an older hand-written reader, and
a daemon that cannot be started each print the same `--json` error envelope. A
file or standard input that cannot be read or is not UTF-8 text exits 6 with
`CLI_INVALID_INPUT` before anything is sent or started. An answer that waits on
approvals exits 9 whether it names them as a list (`pending_approvals`,
`approval_ids`), as `pending_approval_id`, or as an `approval_id` beside a
`pending` state. A test command whose answer reports `ok: false` prints the
whole answer and exits 7. `coffer --verbose` adds the request behind a daemon's
refusal (method, path, status; never a header) to the text or the envelope.
Every management command MUST be reachable from the visible help; only a
command a program runs (`proxy token`) is hidden. The rule is policy over every spec
and is stated as such in [`.agents/openspec.md`](../../../.agents/openspec.md);
this requirement is where it becomes testable, because the assertion runs over
the entire command tree across every spec and so has no narrower home.

#### Scenario: the command line covers every web UI and desktop operation
- **GIVEN** the routes the web UI calls through its typed client and the desktop shell's commands
- **WHEN** they are compared with the CLI's registry
- **THEN** every route has a command or a recorded exemption naming a plain file or the window, and every desktop command has a command or a reason
- **AND** an exemption for a route the web UI no longer calls fails the comparison

#### Scenario: a route the web UI calls without a command fails the test
- **GIVEN** a route the web UI starts calling that no command records
- **WHEN** the comparison runs
- **THEN** it fails naming the route

#### Scenario: every command is a UI operation or has a recorded reason
- **GIVEN** the CLI's live command tree
- **WHEN** it is read beside the registry and the recorded reasons
- **THEN** every leaf is either a recorded UI operation or carries `program`, `offline`, `hand-off` or `no-ui` with a one-line why, never both
- **AND** every group's `--help` renders

#### Scenario: each declared command calls the route it records
- **GIVEN** every command declared over one route
- **WHEN** each is run against a transport that records its requests
- **THEN** each sends the method and route it records, with its body from `--data` and `--set`

#### Scenario: a command takes JSON from a file or stdin and fails with a stable code
- **GIVEN** a command that takes a body
- **WHEN** it is run with `--data -` on standard input, with `--data @file`, with JSON that does not parse, and against a daemon answering 404 with `--json`
- **THEN** the first two send the body read, the third exits 6 with the code `CLI_INVALID_INPUT`, and the last exits 4 printing the daemon's error envelope and the exit code as JSON on standard error

#### Scenario: every failure path keeps the JSON error contract
- **GIVEN** a command run with `--json`
- **WHEN** a name it resolves matches nothing, an older reader's route refuses, a `--data @file` is not UTF-8, or a test's answer says `ok: false`
- **THEN** the first three print one `{"error", "exit_code"}` object on standard error and exit 4, 6 and 6 with nothing sent for the file, and the last prints the answer and exits 7

#### Scenario: a single pending approval exits 9
- **GIVEN** a change whose answer names one approval as `pending_approval_id`, or as `approval_id` beside a `pending` state
- **WHEN** the command that made it ends
- **THEN** it exits 9 printing the id and `next: ask the developer to answer it in the Coffer app (Secrets page)`

#### Scenario: management commands are visible in help
- **GIVEN** the CLI's live command tree
- **WHEN** each registry command is looked up from the root help
- **THEN** no management command sits under a hidden group or is hidden itself, and the only hidden leaf is the program-run `proxy token`

#### Scenario: a plain file is read with the reader's own tools
- **GIVEN** a plain file that its owning spec declares directly readable or editable
- **WHEN** a person or an agent needs it
- **THEN** it is read and edited with their own tools at the path the web UI, the spec or the hand-off prompt names, and no command reads or writes its content
- **AND** `coffer path logs` and `coffer path skill-data` still say where the log files and a skill's working files are

#### Scenario: a kept command surfaces the daemon's errors
- **GIVEN** any failure surfaced by the management API,
- **WHEN** it reaches a command that calls the daemon,
- **THEN** the user sees an actionable message and a non-zero exit code; `--verbose` adds the request behind it (method, path and status)
