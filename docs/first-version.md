# First version: build plan

The first version is two Rust programs: a server with a SQLite store on a Unix socket, and a command line. This plan gives the build order and the checks for each step. [The design](design/README.md) gives the exact rules. If the two disagree, the design is correct.

## Result

The first version is complete when this sequence operates:

1. A human makes a workspace with `trasker-server init`, starts its server, and runs `trasker init` in a repository.
2. The human adds tasks, with sub-tasks and blockers.
3. Two agents in different worktrees run `trasker task next` at the same time, and get different tasks.
4. An agent asks a question. The human sees it in the summary and answers it.
5. A listener runs a shell command when a task closes.
6. The history shows who changed what.
7. A restored snapshot contains the same tasks.

## Size to support

The first version must operate well with one workspace of this size. The numbers are a target for the tests, and the server does not enforce them.

| Subject | Target |
| --- | --- |
| Tasks | 100,000, of which 10,000 are open |
| Events | 1 million |
| Parallel agents | 50 |
| Time in the server for `task next`, or for one page of `task list` | Less than 100 ms for 95% of the calls, without the wait for the write thread |

Search has no time target.

## Rules that are expensive to change later

Get these correct in steps 1 to 3.

1. **One write transaction for each command.** It checks access, loads the objects, applies the rules, and saves the change with its events ([Events](design/events.md), R1 and R9).
2. **One writer.** Only the server writes to an open store, in one dedicated thread ([Storage](design/storage.md)).
3. **No state only in the server.** The stores contain everything that must survive. Later, many servers can then use the same central stores ([Later work](design/later.md)).
4. **The domain decides.** `trasker-domain` contains the rules. It has no database, network, clock or asynchronous code ([Architecture](design/architecture.md)).
5. **Stored formats are separate from domain types.** The database, the events and the API each have a format version ([Storage](design/storage.md)).
6. **Events are complete.** They contain old and new values, and name other objects only by identifier ([Access](design/access.md), [Events](design/events.md)).
7. **Rules use the status type, never the status name** ([Flow](design/flow.md)).

## Crates

| Crate | Contents |
| --- | --- |
| `trasker-domain` | Objects, rules and events |
| `trasker-protocol` | The list of operations, with request and response types |
| `trasker-operations` | The steps of each command, the driver traits, and the SQLite and local file drivers |
| `trasker-server` | The server binary: the socket, the HTTP API, tokens, event delivery, offline commands and server configuration |
| `trasker` | The client binary: command line, listener and client configuration |

[Architecture](design/architecture.md) gives the dependency rules and the modules. Do not add more crates yet.

## Build order

Each step ends with a program or a test suite that operates. Finish the checks of one step before you start the next. [Tests](design/testing.md) says how to write the checks for parallel work, crashes, time limits and end-to-end stories.

### Step 1. One task from end to end

- **Build:** both binaries and their configurations, `trasker-server init`, `start`, `run`, `stop` and `list`, the store lock, tokens, `trasker init`, one lane with its default statuses, and task `create`, `list` and `show`. Save an event for each change. Put both binaries in the release archive. Add `make sample` with the samples `new` and `busy`, and name it in `AGENTS.md`. Each later step adds its objects to `busy`.
- **Read:** [Work](design/work.md) `Task`, [Names and text](design/text.md), [Flow](design/flow.md), [Queries and search](design/queries.md) "Pages", [Errors](design/errors.md), [Access](design/access.md), [HTTP API](design/api.md), [Running trasker](design/running.md), "Start a workspace" and "Connections", and [Command line](design/command-line.md).
- **Checks:**
  - Two `trasker-server start` commands at the same time both succeed, and only one server runs.
  - If no server answers, the client stops with the exit code `4` and starts nothing.
  - The server refuses an unknown key in its configuration, and ignores `TRASKER_CONFIG`.
  - The command line acts as the agent, unless the command, the environment or the configuration selects a different token.
  - An unknown `--as` name is refused, and the default token is not used.
  - A replaced connection never receives a saved token.
  - A linked worktree outside the main checkout uses the lane of the main checkout.
  - If the caller selects a different workspace, the client ignores the lane of the directory.
  - If nothing selects a workspace, the client refuses.
  - If the named client configuration file is missing, only `trasker init` creates it.
  - If `trasker-server init` stops before it writes the configuration, the next one refuses and deletes nothing.
  - If a sandbox blocks the socket, the client says so and does not suggest a start.
  - Each event records the kind of the token: `human` or `agent`.
  - A text above its limit is refused, and the error gives the limit and the actual size.
  - If a save fails, the store contains neither the change nor its event.
  - After a kill of the server during writes, each confirmed change exists, and no change is half-saved.
  - If a command panics, the store does not change, the caller gets `internal_error`, and the next command operates.
  - A token that is revoked while a command waits in the queue does not operate.
  - If a list has more rows, the command line says so and gives the flag to continue.
  - A page size above 200 is refused.
  - A request with three format mistakes reports all three.
  - An unknown flag with `--json` gives a JSON error and the exit code `2`.
  - An unknown field and an unknown query parameter are refused.
  - Each operation has a command, and each command has an operation, except those that the test names.
  - A time without an offset is refused.
  - A request for a different version of the API gets `protocol_mismatch`.
  - `GET /v1/server` answers without a token. Each other route refuses.
  - `make sample` changes nothing outside its directory in `target/`, except build files.
  - The story "Shared repository" passes for the setup and the first task.

### Step 2. Work that agents can share

- **Build:** `take`, `next`, `release`, `assign`, `update`, `set_status`, sub-tasks, relations, task mentions in descriptions, the list of direct links of a task, labels, metadata, `external_ref`, the origin of a task, `request_id`, all the task filters, and `event list` with its filters. Add `trasker guide`, its parser test and the skill. Add the sample `large`. Add `make check-slow`, run it in CI on each push to `main`, and make a release depend on it. The guide contains only the commands that exist, so it does not mention the summary, comments or questions yet.
- **Read:** [Guide for agents](design/guide.md), [Work](design/work.md), [Events](design/events.md) "Rules for all changes", [Queries and search](design/queries.md).
- **Checks:**
  - Many parallel `next` calls never give one task to two sessions.
  - A late `release` does not remove a newer hold.
  - `next` does not return a task with open sub-tasks.
  - `next` takes the first ready task of the default list order.
  - In workspaces with random contents, the query for ready tasks and the domain function select the same tasks.
  - A task without a priority in its `create` command is `medium`.
  - A task that closes between two pages does not hide a different task.
  - A cursor is refused with different filters or a different order.
  - A row of a task list does not contain the description.
  - Tasks without a due date are last when a caller sorts by `due_at`, in both directions.
  - A canceled parent cancels its sub-tasks in other lanes, at all depths.
  - `task update --clear parent` removes the parent. An empty `--parent` is refused and changes nothing.
  - An unknown label is refused.
  - A second `create` with the same `external_ref` makes no second task and returns the first one.
  - A lane label cannot have the name of a workspace label, in any case.
  - An agent can take a task that a human assigned to it.
  - An old `version` is refused. A metadata change does not change the version.
  - A change to a title or a description without `--version` is refused.
  - Parallel commands cannot make a loop, or a `done` parent with an open sub-task.
  - The sample `large`, which has the [size to support](#size-to-support), meets the time target with 50 parallel agents.
  - A label that the task already has adds no event and no new version.
  - A repeated command with the same `request_id` changes nothing, and returns the current state.
  - If the reply to `task next` is lost, the command line repeats it and does not take a second task.
  - If a server does not reply, the command line stops after its time limit and prints the `request_id`.
  - Two mentions of one task make one relation. It goes when the last mention goes.
  - `trasker guide` operates without a server and without a configuration.
  - The parser accepts each `trasker` command in the guide and the skill.
  - Each row of the table in [Mentions in text](design/text.md#mentions-in-text-first) gives the result that it shows.
  - The story "Shared repository" passes with sub-tasks, blockers and two agents in different worktrees.

### Step 3. Access

- **Build:** more actors with their origin, `token create --save`, the grants for the workspace and for a lane, all levels, lane and status administration, `workspace update`, `move_lane`, and `trasker init` for each later lane.
- **Read:** [Access](design/access.md), [Work](design/work.md) "Move to a different lane".
- **Checks:**
  - One test for each row of the "Who can read and create other objects" table, for lists, single objects and events. The rows for comments, artifacts, projects and subscriptions get their tests in the step that builds the object.
  - An unreadable object gives the same reply as a missing object, also for `take` on a held task and for an old version.
  - A loop through a hidden task is refused, and the error does not name that task.
  - A user who can read only one of two tasks finds no sign of a mention between them: not in lists, counts, replies or events.
  - An actor cannot block a task on which it does not have `work`.
  - The last workspace admin cannot be removed.
  - `trasker init` with the agent token cannot add a lane.
  - `token create --save` does not print the secret, and refuses a saved name that exists.

### Step 4. Humans in the loop

- **Build:** comments (with task mentions), questions, artifacts, projects, the grants for a project, the summary and text search. Add the summary, the comment before an early release, and `question ask` to the guide.
- **Read:** [Planning](design/planning.md), [Collaboration](design/collaboration.md), [Walkthrough](design/walkthrough.md), [Storage](design/storage.md), "Artifact store", and [Queries and search](design/queries.md).
- **Checks:**
  - The rows for comments, artifacts and projects of the "Who can read and create other objects" table have their tests.
  - The open question list shows who replied last.
  - A new answer without `--replace` is refused on an answered question. With it, the event contains the old and the new answer.
  - An edit of an accepted answer is refused.
  - An open question does not stop `next`.
  - A new session of the same actor finds a reply to a question of an older session in its attention list.
  - Any event by the mentioned actor on the task removes the mention from its attention list. An event by a different actor does not.
  - When there are more mentions than the maximum, the oldest rows leave the list. Questions and tasks stay.
  - A download of an HTML file has the headers that prevent a browser from running it.
  - Uploads and clean-up at the same time never leave an artifact without its file.
  - `artifact download` refuses to run without `--output`, and refuses to replace a file.
  - The command line removes terminal control characters from text.
  - Search returns only objects that the caller can read.
  - Each part of the summary, except mentions, has a maximum of 20 rows, and names the command that lists the rest.
  - The story "Email" passes. The story "Shared repository" passes with a question and its answer.
- **Do not wait:** switch on `secure-delete` when you create the search index. Later is too late ([Storage](design/storage.md), "SQLite rules").

### Step 5. Events for other programs

- **Build:** subscriptions, the live stream, `event follow`, `question wait`, the listener and `caused_by`. Add `question wait` to the guide.
- **Read:** [Events](design/events.md), [HTTP API](design/api.md) "Event stream", [Command line](design/command-line.md) "Wait for a reply", [Running trasker](design/running.md), "Listener".
- **Checks:**
  - The row for subscriptions of the "Who can read and create other objects" table has its tests.
  - A consumer that reconnects misses no event.
  - A client that loads tasks, then starts a stream from `Trasker-Position`, misses no event.
  - `question wait` finds a reply that came before it started, and a reply that comes between its read and its stream.
  - `question wait` stops when the question is withdrawn or its task closes.
  - A second stream of one subscription is refused. After the first consumer is killed, a new one can connect.
  - A quiet stream stays open for longer than the time limit of the client.
  - A client that stops reading does not delay a write or a different stream.
  - The server stops while streams are open.
  - A new listener does not run its command for old events.
  - A listener command that adds a comment does not start itself again. The event of the comment has the first event as `caused_by`.
  - `listener run` refuses the default token of the configuration.
  - A subscription with `--type task --type comment.added` gets both. A subscription with `--type task.status_changed:done` gets only the tasks that become `done`, also through a move to a different lane.
  - An unknown event type, and a wildcard such as `*.created`, are refused.
  - A listener that starts before its server operates when the server starts.
  - A command above its time limit stops, together with its child processes, and the next event runs.
  - If a user stops a listener during a command, the next start runs that event again.
  - A task title that contains shell code does not run.
  - A revoked token closes its stream.
  - The story "Shared repository" passes with the listener and the history. It is then complete.
  - A person gives a new agent only the skill and a small workspace. The agent takes a task, asks a question, waits for the reply, and closes the task with `--version`.

### Step 6. Protect the data

- **Build:** snapshots, restore, upgrades, redaction and the reset of a lost token.
- **Read:** [Command line](design/command-line.md) "Redact a field", [Running trasker](design/running.md) "Restore a workspace" and "Reset a lost admin token", [Events](design/events.md) "Redaction", [Storage](design/storage.md), "Snapshots and restore" and "Upgrades".
- **Checks:**
  - During a restore, `trasker-server start` cannot open the old store.
  - A task `version` from before a restore, which the snapshot does not contain, is refused.
  - A restored store has the same tasks, refuses old tokens and runs no listener command.
  - A redacted word is not in the database file, the WAL file or the new snapshot.
  - If the server stops between any two steps of a redaction, the next start completes it, and the log has one redaction event.
  - Without the snapshot directory, a redaction removes the text from the store and reports the remaining steps. It is complete after the directory returns.
  - `trasker-server snapshots` works when the database is missing.
  - A restore from a path works without a server configuration.
  - `reset-token` stops the old `human` tokens of the admin, and keeps the `agent` tokens.
  - The warning, the output and the event of a redaction do not contain the removed text or a metadata key.
  - The program upgrades the sample store of each released version.
  - The story "Recovery" passes.
  - Writes continue during a snapshot.
  - A stop during a snapshot leaves no incomplete snapshot in a list.
  - Without the snapshot directory, the server continues, does not create the directory, and warns a workspace admin in the summary. An upgrade refuses to start.

**Do not keep important data in `trasker` before step 6 is complete.** Until then there is no backup.

## Platforms and release

- The first version supports macOS and Linux.
- GitHub Releases is the only distribution. There is no Windows build, Homebrew formula, crates.io package or Docker image.
- The first agents run on the same computer as the server. Remote connections, for cloud agents, are the first work after this version.
- This project [moves its own work](#move-this-project-into-trasker) into `trasker` after step 6. Until then, use only data that you can lose.

## Move this project into `trasker`

The workspace is `trasker`. Its lane is "Trasker development", with the key `DEV`. An agent does the move with the usual commands. There is no script and no import command.

**Rehearse after step 5.** Use a throwaway workspace. An agent moves the map and a few tickets, and then works one Wayfinder ticket there. Correct [Use trasker with the agent skills](design/agent-skills.md) from the result.

**Before the move**, all of these are true:

- All checks of step 6 pass.
- The workspace runs a released binary.
- The snapshot directory is on a different disk, or is a synchronized directory.

**What moves.** Open work, the spec, the map and all planning tickets move. Finished build issues stay out, because the git history covers them.

| File in `.scratch/` | In `trasker` |
| --- | --- |
| `spec.md` | The description of the feature task "First version of trasker". If it is above the [limit](design/text.md), an artifact on that task. |
| `map.md` | A sub-task of the feature task |
| Planning ticket | A sub-task of the map. The question is the description, and the answer is a comment. |
| `Type:` line | A `wayfinder:<type>` label |
| `Blocked by:` line | A `blocks` relation |
| Research and prototype files | Artifacts on their ticket |
| Link to a different ticket | A task mention |

**Steps**

1. Set up the lane as [Use trasker with the agent skills](design/agent-skills.md#lane) says.
2. Create all tasks as open, because a `done` parent cannot have an open sub-task. Give each one its file path as `external_ref`, so a repeated `create` makes no second task.
3. Start each description with the file path, the date if the file gives one, and who decided. The agent is the author, and the tracker sets the date of the move.
4. Add the relations, the answers and the artifacts. After an interruption, first check which comments and artifacts a task already has.
5. Attach one archive of `.scratch/first-version/` to the feature task.
6. Close the finished planning tickets, then the map, then the feature task if no work is open below it.
7. Make a snapshot. Restore it from its path under a different workspace name, such as `trasker-check`, so the real store does not change. Compare its tasks, comments, relations and artifacts with the files.
8. Replace `docs/agents/issue-tracker.md` and the "Issue tracker" section of `AGENTS.md`. The new file names the workspace, the lane and its statuses. It points to `trasker guide` and [Use trasker with the agent skills](design/agent-skills.md) for the rules. It also says that an agent stops and tells the owner if the server does not answer. A return to Markdown files would make two trackers.
9. The owner deletes `.scratch/first-version/`. An agent does not.

Until step 7 passes, the files in `.scratch/` are the authority.

**Reports from other people** come through GitHub Issues, because the workspace is on the computer of the owner. The owner or an agent copies an accepted report into `DEV`, with its URL as `external_ref` and the origin `external`.

## Do not build

- Roles, access by status, milestones, the journal, webhooks, MCP, remote connections and many servers for one workspace. The design marks them `[later]`.
- Approvals, agent runs, leases, schedules and automation rules. [Not included](design/scope.md) gives the reasons.
- A terminal or web user interface, Postgres and S3.
- Search in the content of files, a copy of the setup of a lane, a lead for a project, and a command that marks a duplicate. The owner removed these.

## Faults that reviews found in earlier drafts

Two independent reviews of the design found these faults on 2026-12-26. Except where a line says otherwise, the rules now prevent them. Write a test for each one when you build that part.

- A late `release` could remove the hold of a different session.
- Rule checks were outside the write transaction.
- A restore could make revoked tokens operate again, and repeat listener commands.
- Redaction missed fields, old snapshots and deleted text in the database file.
- Events had no format version.
- The first start gave agents an easy path to the admin token. The command line now uses the agent token by default, and a human selects the human token.
- A move between lanes had no access rule.
- The journal description contradicted itself.
- A listener command used the default agent identity, so it could start itself again without end.
- The redaction steps left the text in the search index and in the new snapshot. A test with SQLite 3.53.4 confirmed this.
- An agent could not take a task that a human assigned to it.
- The access rules did not cover actors, projects, grants and other objects outside a lane.
- An automatic start could open a store during a restore or a removal.
- A new listener could run its command for all old events.
- A file upload could lose its file to a clean-up at the same time.
- The local agent had no access to the lane of a second repository.
