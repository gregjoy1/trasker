# One actor type for humans and agents

A human and an agent are both an `Actor`, with the same rules. Only grants control access. The kind of an actor or a token is a label that the history records, and no rule reads it. Code that checks the kind to permit or refuse a command is wrong.

## Consequences

- To limit an agent, give it its own actor with smaller grants.
- The command line uses the human token by default. An agent must select its own token, and a skill tells it how. An agent that skips this step acts as the human admin.
