# Later work

Designs for parts that are not in the first version. Do not build them yet.

## Journal [later]

The journal is a copy of the event log outside the data store. The event log itself is part of the first version. The listener and the live stream use the event log, and they do not need the journal.

Its uses are recovery to any point in time and replication to a second server. Without it, recovery is possible only to a snapshot.

- The data store saves the change and its event first. Then the server copies the event to the journal, in order.
- The journal never comes before the data store. A log in a second system can contain a write that the data store then refuses.
- The first driver adds one line to a file for each event, and starts a new file at a set size.
- The configuration sets the journal on or off.

Solve these points before you build it:
- A restore must build the state from about 50 event types. Use this code in the tests, so that a real failure is not its first use.
- A redaction must also change the journal files.
- The journal does not contain token hashes or artifact files.

## Many servers behind a load balancer [later]

Many servers can serve one workspace, if no server keeps local state. All of them must use the same central drivers, for example Postgres for the data and S3 for the files. With SQLite or a local artifact directory, use only one server.

The HTTP API permits this now, because each request contains its token, and each stream can continue from a [position](api.md#positions). A request can go to any server.

These parts need work when the central drivers come:

| Part | Requirement |
| --- | --- |
| Writes | One lock in the database for each workspace puts write transactions in sequence. Thus R9 and the event order stay correct. |
| Live streams | A server must also send the events that a different server saved. It gets them from the database. |
| Subscriptions | The database records which consumer uses a subscription. The record has a time limit, in case that server stops. |
| Uploads | Temporary uploads are in the central artifact store, because the next request can go to a different server. |
| File deletion | It uses the same database lock as the writes. The local driver uses the one write thread instead. |
| Snapshots, clean-up and redaction | Only one server does each of these at a time. The database holds the lock. |
| Upgrades | Stop all servers, upgrade the store one time, and then start the new version. |
| Load balancer | It must use HTTPS and permit responses that stay open. |

**Limit.** More servers give more capacity for reads, streams and uploads, and the service continues if one server stops. They do not make writes faster, because writes stay in sequence. The database and the artifact store must have their own protection against failure.

The first version needs only one rule for this: **do not keep state in the server that the stores do not also have.** A cache is permitted, if the server can build it again.

## Move to a different driver [later]

1. Stop writes.
2. Copy all data through one versioned format that does not depend on a driver.
3. Copy the artifact files and check each hash.
4. Compare the two stores.
5. Point the clients to the new server.

The copy keeps all identifiers, keys, event numbers, token hashes and subscription positions. New events get numbers above the highest one. Thus consumers continue at the same event, and each task `version` stays correct. Copying while users write is not a goal.
