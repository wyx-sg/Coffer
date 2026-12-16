## REMOVED Requirements

### Requirement: Keep memory in one place in the vault
**Reason**: The memory layer is removed: since memory became files the agents write themselves, no agent writes them, each agent keeps its own memory, and what is worth sharing belongs in a knowledge collection.
**Migration**: What the hub holds moves once into a `memory` knowledge collection, [knowledge](../knowledge/spec.md) "Move the memory hub into a knowledge collection once"; from then on it is ordinary knowledge.

### Requirement: Hand a session its project's memories at start
**Reason**: The memory layer is removed: since memory became files the agents write themselves, no agent writes them, each agent keeps its own memory, and what is worth sharing belongs in a knowledge collection.
**Migration**: None: Coffer hands a session nothing at start. Each agent loads its own memory; knowledge is read through the coffer-guide skill. The hook is removed once by [agent-registry](../agent-registry/spec.md) "Remove the retired session-start hook once".

### Requirement: State the memory rules in the coffer-guide skill
**Reason**: The memory layer is removed: since memory became files the agents write themselves, no agent writes them, each agent keeps its own memory, and what is worth sharing belongs in a knowledge collection.
**Migration**: Notes about the developer and their projects are written in a knowledge collection by its own rules file, [knowledge](../knowledge/spec.md) "Teach writing and tidying in the guide".

### Requirement: Show and edit memory on the Memory page
**Reason**: The memory layer is removed: since memory became files the agents write themselves, no agent writes them, each agent keeps its own memory, and what is worth sharing belongs in a knowledge collection.
**Migration**: The moved files are shown on the Knowledge page like any collection and edited in the person's own editor.

### Requirement: Tidy memory as one change
**Reason**: The memory layer is removed: since memory became files the agents write themselves, no agent writes them, each agent keeps its own memory, and what is worth sharing belongs in a knowledge collection.
**Migration**: [knowledge](../knowledge/spec.md) "Hand a tidy to the agent" and "Record a tidy as one change".

### Requirement: Remove what an older build wrote into the agents
**Reason**: The memory layer is removed: since memory became files the agents write themselves, no agent writes them, each agent keeps its own memory, and what is worth sharing belongs in a knowledge collection.
**Migration**: The cleanup has run at every daemon start since 2026-11-20; nothing an older build wrote is left to remove.

### Requirement: Manage memory on the command line
**Reason**: The memory layer is removed: since memory became files the agents write themselves, no agent writes them, each agent keeps its own memory, and what is worth sharing belongs in a knowledge collection.
**Migration**: `coffer knowledge` for the moved collection.

### Requirement: Show memory events on the vault-wide audit surface
**Reason**: The memory layer is removed: since memory became files the agents write themselves, no agent writes them, each agent keeps its own memory, and what is worth sharing belongs in a knowledge collection.
**Migration**: Old rows keep the labels the audit surface already has; no new memory event is recorded.

### Requirement: Add no table, resource kind or agent mechanism
**Reason**: The memory layer is removed: since memory became files the agents write themselves, no agent writes them, each agent keeps its own memory, and what is worth sharing belongs in a knowledge collection.
**Migration**: The layer is gone, and with it the one agent mechanism it kept, the hook place on an agent's record.

