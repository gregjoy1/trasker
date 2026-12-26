# Record work, never run it

Trasker stores tasks and publishes events. It never starts, schedules or stops an agent, and it has no object for an agent run, a lease or an approval. A software factory defines how agents execute work, and it is a separate project. This keeps the tracker small and useful without a factory. A factory can keep its run facts in task metadata, and use conditional writes to build its own claims.

## Consequences

- A hold has no time limit. If an agent stops, a human or a new session must release its task.
- The tracker enforces no workflow gate. A program that follows the events decides the next step.
