# OpenCode Is a Supported Agent

**Status**: Accepted
**Date**: 2026-12-18
**Deciders**: Yuxing Wu
**Related**: [Per-Agent Behaviour Lives in One Descriptor Record per Agent](agent-descriptor-manifest.md), [Agent Mechanisms Are Optional Facets on the Descriptor](agent-mechanisms-are-optional-facets-on-the-descriptor.md), [A Shared Skills Directory Holds One Link for Every Agent That Reads It](a-shared-skills-directory-holds-one-link-for-every-reader.md), [OpenCode Gets Its MCP Entry in the 1.x Shape](opencode-gets-its-mcp-entry-in-the-1x-shape.md), [OpenCode Reads Its Proxy Token From a File Coffer Keeps](opencode-reads-its-proxy-token-from-a-file.md), [OpenCode Chats Through Its One-Shot Command](opencode-chats-through-its-one-shot-command.md), [Sessions Are Channel Conversations; Coffer Lists No Local Sessions](sessions-are-channel-conversations.md), spec agent-registry "Support exactly the Claude Code, Codex, Antigravity and OpenCode agent types", PR #87, PR #309

## Context

Coffer's job is to serve every coding agent a person uses from one vault: one
MCP gateway, one skill library, one set of model connections. In 2026-09
PR #309 narrowed the agent set to Claude Code and Codex because types the
maintainer did not use could not be regression-tested locally. Antigravity
joined on 2026-11-19 through its config layer only
([Antigravity Joins Coffer Through Its Config Layer Only](antigravity-joins-at-its-config-layer-only.md)).

On 2026-11-19 the owner asked for OpenCode to be supported, with every facet it
offers. OpenCode ships a 1.x line (`opencode-ai`, 1.19) and a 2.x line
(`@opencode/cli`, 2.3) side by side, both reading
`~/.config/opencode/opencode.json`; the CI job installs both and checks what
Coffer writes on its released command lines. Cursor and DeepSeek Harness were
briefly supported alongside OpenCode and were removed in this change: their
descriptors, allowlists, provider projections, drivers, session adapters, spec
folders and CI legs are gone, and the supported set is again four types.
At startup Coffer deletes the old local `agent` records of those two types and
removes only its own Cursor leftovers: its `coffer` MCP entry in
`~/.cursor/mcp.json` (backed up first, every other entry kept) and skill links
under `~/.cursor/skills` that point into Coffer's skill stores. Files those
agents wrote in their own config or session directories otherwise stay
untouched.

What OpenCode offers Coffer:

| Facet | OpenCode |
| --- | --- |
| MCP entry | `opencode.json`, `mcp` (1.x shape; 2.x `mcp.servers` listed too) |
| Skills | delivered to `~/.agents/skills` (shared with Codex); also reads `~/.claude/skills` |
| Model connection | `provider` block with a base URL; proxy token read from a Coffer-kept file |
| Driver | `opencode run --format json` (one-shot command) |
| Sessions | channel conversations; delete through `opencode session delete`, no rename command |
| Native memory | none on disk |

## Options Considered

### Option A — Keep Claude Code, Codex and Antigravity only (the design PR #309 left)

- Pro: every facet stays exercised on a real install; nothing new to maintain.
- Con: Coffer does not serve OpenCode, an agent the owner uses, which is what
  Coffer is for.
- Why it loses: the owner asked for OpenCode, and a CI job can supply the
  regression signal PR #309 wanted by installing its released CLI.

### Option B — Add OpenCode with the MCP entry and skills only

- Pro: the two things every agent needs from Coffer, with the least code.
- Con: OpenCode can also take model connections and be driven from chat and
  channels; stopping at MCP leaves those out for no reason OpenCode imposes.
- Why it loses: the owner asked for every feature OpenCode can take.

### Option C — Support OpenCode with every facet it offers (chosen)

Each type is one descriptor record. A facet the agent offers is implemented; a
facet it lacks is absent (`None`), and surfaces hide what an agent does not
have rather than showing a disabled control. OpenCode gets all five features
(`mcp`, `skills`, `provider`, `chat`, `sessions`). Its product-specific pieces
are the 1.x MCP entry shape, the provider block whose key is read from a file,
the `opencode run` driver and the `opencode session delete` adapter.

To answer PR #309's objection, the regression signal comes from CI rather than
the owner's Mac: the agent-cli job installs OpenCode 1.x and 2.x and checks
that OpenCode reads what Coffer wrote (`opencode mcp list`, `opencode debug
config`) and runs a turn through the driver.

- Pro: Coffer serves the agents the owner uses, as far as each allows.
- Con: OpenCode's two lines move side by side and its file shapes can change;
  the CI job is where Coffer learns it.
- Why it wins: it is what Coffer exists for, and the CI check removes the
  reason the earlier attempt at broader support was withdrawn.

### Option D — Keep Cursor and DeepSeek Harness too

- Pro: more products served from the same vault.
- Con: two more product-specific stacks to keep correct: Cursor's
  `cursor-agent` print stream and `mcp.json`, and DeepSeek Harness's YAML patch
  layer (`cordis.patch.yml`), headless profile and session folders. Each has
  formats, drivers and CI legs of its own, and none is used day to day by the
  owner.
- Why it loses: the owner removed both in this change; supporting a type
  requires its facets to be exercised and kept.

## Decision

Option C. `AgentType` holds exactly `claude_code`, `codex`, `antigravity` and
`opencode`; each has one descriptor record in `AGENT_DESCRIPTORS` and at most
one registered agent named by its type. OpenCode is supported with every facet
it offers. Cursor and DeepSeek Harness are not supported and have no
descriptors, child specs or CI legs.

## Consequences

- OpenCode has a child spec under `openspec/specs/agent-registry/opencode/`.
- Agent surfaces render from the facets an agent has; none names an agent type
  except the agent modules and the few per-type values listed for the lint gate.
- The CI smoke job must keep passing against OpenCode 1.x and 2.x; when OpenCode
  changes its format, the job is where Coffer learns it.
- What an agent lacks is listed in the docs site's agent pages, so the person
  knows why a tab is not there.
- At startup, local agent records of the retired types are removed and
  Coffer's own Cursor MCP entry and skill links are cleaned up (the MCP file is
  backed up first; other entries and links are preserved). Files Cursor and
  DeepSeek Harness wrote in their own config or session directories otherwise
  stay on disk and are ignored.
