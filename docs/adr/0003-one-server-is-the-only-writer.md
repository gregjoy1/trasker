# One server is the only writer

All commands go through one local server, which writes in one dedicated thread. A client starts the server if none answers. Agents in separate worktrees otherwise write to the store at the same time and conflict. `init`, `restore` and the reset of a lost token open the store without a server, and they use the same lock.

## Considered Options

- **Inline mode, in which each command opens the store directly.** It needs no server process, but the live event stream has no owner and access grants have no enforcement point.
