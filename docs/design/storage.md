# Storage

The contracts of the data store and the artifact store, and how the data survives.

## Data store

Each driver must obey this contract:

1. It handles a full transaction, not only operations on one table.
2. It saves a change and its events together (R1).
3. It applies `take`, version checks and request checks atomically.
4. It returns events in number order, from any position.
5. It never shows an event after it has shown a higher number. This is important if a database saves transactions in parallel.
6. It never removes events silently.
7. It never gives an event number a second time. A task `version` and the position of a subscription are event numbers.
8. It supplies the locks. The server does not assume that it is the only process. For SQLite, the lock is one server for each store.

The log has no time limit. Each driver decides how to store a large log. For example, a Postgres driver can divide the table into partitions.

Markdown is an export format [later], not a driver. Plain files make it difficult to save state and events together, and to apply `take` atomically.

### SQLite rules

- Use WAL mode with `synchronous=FULL`. With `NORMAL`, a power failure can remove the last changes. On macOS, also set `fullfsync=ON`, because it is off by default.
- Use SQLite 3.51.3 or later, or a version with the same correction. Older versions have a rare fault that can damage a database in WAL mode.
- Include SQLite in the binary, so the version of the operating system does not matter.
- Switch on the `secure-delete` option of the FTS5 search index when you create the index. If you do it after a deletion, the old text stays in the index, and `VACUUM` copies it.
- Triggers in the database change the search index together with each text. Thus no change can forget the index, and both are in one transaction.
- After a redaction, run `VACUUM` and empty the WAL file. An open reader prevents the second step, so the driver [keeps readers out](architecture.md#write-thread-and-reads-first) for that moment. Check the result.
- The test suite must search the database file and a new snapshot for a redacted word.

## Artifact store

1. The content hash, a SHA-256, is the name of the file. The same content is stored one time.
2. The server writes an upload to a temporary file. The one write thread then moves the file to its final name. If the content exists, the move replaces it with the same content. This also repairs a damaged file. Next, it saves the `Artifact` and its event.
3. The same thread does all deletions of complete uploads and of files in `files/`. It also removes the uploads that a killed server left. Thus no file disappears between the check and the save, and an artifact never points to a missing file. An upload that stops or fails removes its own `.part` file without this thread, because no command can use that file yet.
4. The server syncs the file and its directory to the disk before it saves the `Artifact`.
5. A failure can leave an unused file. The server removes such files when it starts, and then each hour:
   - a file that no artifact uses. An archived artifact uses its file.
   - an upload that was complete for one day, and that no command used.
   - an upload that is not complete, if this server does not receive it. A server that was killed leaves such files. An upload in progress stays, however long it takes.

   It first makes a list, without the write thread. Each deletion is then one command in the queue, and it checks the use of the file again. Thus other commands can come between two deletions. If a deletion fails, the server writes that to its log and continues with the other files. If the write thread refuses a deletion, because too many commands wait, the server writes that too, and tries the others at the next clean-up.
6. The driver checks the hash when it writes and when it copies. To check a write, it reads the full temporary file again, before the write thread has any work.
7. Only a redaction deletes a file that an artifact uses.
8. Two data stores must never share one artifact directory. The cleanup of one store could delete the files of the other.

The local driver keeps its files in `artifacts/`, next to the database. Only the owner of the server can read them.

| Path | Content |
| --- | --- |
| `artifacts/files/<hash>` | A file that an artifact uses, or that the clean-up removes later |
| `artifacts/uploads/<actor>.<upload>.part` | An upload in progress. It goes if the client stops, or with the next clean-up if the server was killed. |
| `artifacts/uploads/<actor>.<upload>.<hash>` | A complete upload that no command used |

One store is the primary. Copies to other stores [later] can operate at the same time, for example from a local directory to S3.

## Snapshots and restore [first]

A snapshot is a complete copy of the database and the artifact files at one event number.

**Make a snapshot**
- The server makes one each day, if there were changes. It also makes one before an upgrade and when a workspace admin asks.
- The server checks at its start and then each minute. A daily snapshot is due if the newest snapshot of the current history is more than 24 hours old, and its event number is lower than the current one. The name of the snapshot gives both facts, so the server stores nothing. It uses the clock of the computer, so a computer that slept makes its snapshot when it wakes.
- The server writes a snapshot under a temporary name, and renames it when it is complete. No list shows a temporary one, and the next snapshot deletes it.
- A stop of the server cancels a snapshot in progress. If one is due, the server makes it after the next start.
- For SQLite, it uses `VACUUM INTO`. This copy is consistent. It contains no deleted text, if the search index obeys the [SQLite rules](#sqlite-rules).
- Artifact files never change, so the server copies each file only one time. It reads the list of files from the copied database, so the two agree.
- The [server configuration](running.md#server-configuration) controls how many snapshots to keep. The default is 7. It counts each snapshot of the current history, also one that an admin made. It deletes old ones only after a new one is complete. The server never deletes a snapshot of an older history. A user does that.
- The server configuration names the snapshot directory. `trasker-server init` puts it next to the data directory, not in it. Thus a user can delete an old data directory and keep the snapshots.
- Use a different disk or a synchronized directory. A snapshot on the same disk does not protect against a disk failure.
- Each store has its own subdirectory there, with the history identifier as its name.
- The name of a snapshot is its time in UTC and its event number, such as `2026-12-25T030000Z-4183`.
- If the database is lost, all changes after the last snapshot are lost.
- A snapshot contains all data without access limits. Protect it as you protect the store.

**If a snapshot fails**

The usual causes are a full disk, and a disk that is not connected. The server never creates the configured snapshot directory. If it did, it could write to the wrong disk while the correct one is not connected. Only `trasker-server init` creates it, and `restore` when it writes a new server configuration.

| Snapshot | Result of the failure |
| --- | --- |
| Daily | The server continues to operate. It writes the failure to its log, and tries again each hour. |
| Asked for by an admin | The command fails with `storage_failed`. |
| Before an upgrade | The server refuses to start, and the store does not change. See [Upgrades](#upgrades-first). |
| After a redaction | The redaction is [incomplete](events.md#an-incomplete-redaction-first), and the server tries again. |

After a failure, `trasker summary` and `trasker snapshot list` show a warning to each workspace admin until a snapshot succeeds. The warning gives the directory, the reason and the age of the newest snapshot. If the disk is full, it also gives the necessary space.

**Ask for a snapshot**

A workspace admin uses `trasker snapshot create`. It waits until the snapshot is complete, then prints its name and path.

- If nothing changed after the newest snapshot, the server returns that one.
- If a redaction is [incomplete](events.md#an-incomplete-redaction-first), the server completes it and returns its new snapshot.
- A snapshot makes no event, because the workspace does not change.
- To keep a snapshot permanently, copy it to a different place. A [redaction](events.md#redaction) does not reach that copy.

`trasker snapshot list` shows the snapshots of the current history. Only a workspace admin can use it.

**Restore a snapshot**

`trasker-server restore` does these steps. It is an [offline command](running.md#offline-commands). [Restore a workspace](running.md#restore-a-workspace-first) gives its arguments and its warning.

1. The user stops the old server. If the old store still exists, the tracker holds its lock until the restore is complete. Thus no one can start the old server. The user then selects a snapshot. The new data directory must be empty or missing. A restore never overwrites a store, and the old one stays until the user deletes it.
2. The tracker copies the database and its own set of artifact files. It checks each hash.
3. It revokes all tokens. It makes new tokens for one workspace admin and one agent. Otherwise a token that was revoked after the snapshot operates again.
4. It stops all subscriptions. Each owner must use `start` again, from the end of the log or from a selected position. Otherwise a listener can repeat old commands, such as an email.
5. It increases the next event number, and the next task number of each lane, by a large step. Thus a new event or task does not get a number that the lost data already used, and an old task `version` never looks current.
6. It gives the store a new history identifier. A consumer can then see that its old position is not valid.
7. It restores the old grants. An admin must check them, because later changes are lost.
8. It writes the new secrets to the token files `human` and `agent` of the workspace, and changes `data_dir` in the server configuration to the new directory. The snapshot settings and the client configuration do not change. If there is no server configuration, it writes a new one.

The new store has a mark until step 8 is complete. A server refuses to open a store with this mark. After a failure, delete the new directory and start again.

Test the restore regularly. The test suite must include it.

## Upgrades [first]

- The store, the events and the HTTP API each have a format version.
- A new program changes an old store when it starts. It makes a snapshot first. The change is one transaction, and the server accepts requests only after it.
- If the snapshot fails, the program refuses to start and names the directory. The user connects the disk, or changes the directory in the server configuration. No flag skips the snapshot.
- If the newest snapshot has the same event number and the same store format, the program uses it. Otherwise each failed upgrade would push out an older, good snapshot.
- A program refuses a store that is newer than itself.
- The program must always read old event versions. It changes them to the new form when it reads them.
- The tests keep a [sample store](testing.md#sample-workspaces-first) of each released version, and upgrade it.
