## MODIFIED Requirements

### Requirement: Answer the status probe without a token
`GET /api/v1/daemon/status` MUST be unauthenticated and MUST answer as soon as the daemon is
serving, because it is the readiness probe every other rule here keys off. The port only opens once
the daemon has finished wiring itself up — the server accepts connections after its startup hook
returns — so no request can be answered before then, and a client that has just spawned the daemon
MUST wait a bounded time for the probe to answer rather than read a refused connection as a
failure. It MUST report the lifecycle phase (`ready`; `draining` once shutdown has begun — the
daemon keeps answering for a short moment after shutdown begins, before it stops listening, so the
phase can be observed, and it MUST NOT leave its port listening with nobody accepting once it has;
or `setup` while it waits for git, with what it waits for, as "Wait in a setup state when git is
missing or too old" describes), the
bound port, the start time, the build's version and the executable answering. It MUST also report
the on/off state of every registered experimental feature as a `features` map — one
entry each for `knowledge` and `scheduled_tasks` (spec
[experimental-features](../experimental-features/spec.md) "Decide a feature's state per machine") —
and this machine's id and name, the identity a channel is bound to, which is on the status because
it belongs to the machine rather than to sync. It MAY carry a count of registered,
enabled, healthy and unhealthy upstreams when those are available, and MUST still answer when they
are not.

#### Scenario: daemon status reflects ready state
- **GIVEN** the daemon has just been started,
- **WHEN** `GET /api/v1/daemon/status` is called,
- **THEN** the response reports `status: "ready"`, a non-zero `port`, a `started_at` timestamp, the daemon's `version` and its `executable` — and the same port and start time are written to `~/.coffer/daemon.json`,
- **AND** the call succeeds with no token, because it is the readiness probe every other lifecycle rule keys off,
- **AND** a CLI or shim whose own version differs from the reported one prints a one-line warning naming both builds and the executable, and carries on.

#### Scenario: a daemon that is shutting down reports draining
- **GIVEN** a running daemon that has been asked to stop
- **WHEN** `GET /api/v1/daemon/status` is called after shutdown has begun and before the daemon stops listening
- **THEN** the response reports `status: "draining"`
- **AND** once the daemon has stopped listening, a connection to its port is refused rather than left waiting

#### Scenario: daemon status names this machine and its features
- **GIVEN** a running daemon
- **WHEN** `GET /api/v1/daemon/status` is called with no token
- **THEN** the response carries a `features` map with one entry per registered experimental feature (`knowledge` and `scheduled_tasks`), and this machine's `machine_id` and `machine_name`

### Requirement: Uninstall Coffer from this machine
`POST /api/v1/daemon/uninstall` MUST remove what Coffer wrote outside
`~/.coffer` and then stop the daemon, so uninstalling is one action instead of a
list of manual steps. In order, it MUST take the model-provider routing out of
every agent's settings, disconnect every agent (its MCP entry),
remove every skill link Coffer delivered with its delivery records, keep any
reconcile pass from restoring them, remove the start-at-login job, remove the
terminal launch files Coffer wrote, remove the installer's `PATH` lines (the
`# Added by Coffer installer` marker and the line after it) from the shell
profiles, and delete `~/.coffer/bin`. Each step MUST be attempted even when an
earlier one failed, and the answer MUST list every step as done, nothing to do,
or failed with its reason. The vault, the settings, the skills' own folders and
the history MUST stay, so installing Coffer again finds them.

With `delete_data`, the request MUST carry a presence grant for the operation
`uninstall` over the target `delete-data`, redeemed before anything changes; an
unverified grant MUST refuse the whole request. After the daemon has stopped
serving and released its lock, it MUST then delete the master key's Keychain
items and `~/.coffer`.

`coffer uninstall` MUST run the same. With the desktop app installed it MUST
open the app's uninstall dialog instead, where the person confirms. Otherwise it
MUST ask before uninstalling, unless `--yes` is given; `--delete-data` MUST ask
for the words `delete my data` at an interactive terminal — no flag skips that,
and without a terminal it MUST refuse — and deletes `~/.coffer` only after the
daemon has exited. The command line MUST NOT touch the Keychain, which only the
daemon owns: it MUST say that the master key's Keychain items stay.

#### Scenario: uninstall removes every footprint and keeps the vault
- **GIVEN** a connected agent with a provider switch, two delivered skills, start at login on and the installer's `PATH` line in `~/.zshrc`
- **WHEN** `POST /api/v1/daemon/uninstall` is called without `delete_data`
- **THEN** the agent's MCP entry and provider keys are gone, the skill links are gone, the launch agent is gone, the `PATH` line and its marker are gone and `~/.coffer/bin` is gone
- **AND** the answer lists each step and the daemon stops, while `~/.coffer/vault` is unchanged

#### Scenario: deleting the data needs a presence grant
- **GIVEN** a running daemon
- **WHEN** `POST /api/v1/daemon/uninstall` is called with `delete_data` and no valid grant
- **THEN** it is refused and nothing is removed

#### Scenario: the command line will not delete the data without a terminal
- **GIVEN** no desktop app installed
- **WHEN** `coffer uninstall --delete-data --yes` runs with no interactive terminal
- **THEN** it refuses, and nothing is removed
