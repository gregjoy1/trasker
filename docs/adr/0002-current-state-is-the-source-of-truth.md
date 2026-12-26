# Current state is the source of truth, not the event log

Each command saves the changed state and its events in one transaction. The tables hold the truth, and the events give a complete history. This looks like event sourcing, but the tracker does not rebuild state from events in usual operation. Normal tables keep queries and upgrades simple.

## Considered Options

- **Event sourcing.** Every query needs a projection, and every upgrade must replay old events.
- **A command log that is written before the database.** The log could contain a write that the database then refuses, and a failure of the log would stop all writes. A later journal copies events after the database saves them.
