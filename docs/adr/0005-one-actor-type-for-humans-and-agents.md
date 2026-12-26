# One actor type for humans and agents

A human and an agent are both an `Actor`, with the same rules. Only grants control access. The kind of an actor or a token is a label that the history records, and no rule reads it. Code that checks the kind to permit or refuse a command is wrong.

## Consequences

- To limit an agent, give it its own actor with smaller grants.
- The command line uses the agent token by default, and a human selects their own with `--as human`. Thus a missing setting gives too little access, not too much.
