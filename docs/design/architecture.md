# Architecture

The crates, the dependency rules, the code structure and the driver traits.

## Crates

The project builds two binaries, `trasker` and `trasker-server`. The first version has five crates. Each crate has one clear responsibility.

| Crate | Responsibility in the first version |
| --- | --- |
| `trasker-domain` | The domain objects, their rules and their events |
| `trasker-protocol` | The definition of each operation, with its request and response types. The server and the clients share it. |
| `trasker-operations` | The steps of each command and query, the driver traits, and the SQLite and local file drivers |
| `trasker-server` | The server binary: the socket, the HTTP API, tokens, event delivery, the offline commands and the server configuration |
| `trasker` | The client binary: the command line, the listener, the client configuration and the shared client code |

Later, move a module to its own crate when there is a reason, such as a second driver or a second client. Use these names:

| Later crate | Moves from |
| --- | --- |
| `trasker-store-sqlite`, `trasker-artifact-local` | `trasker-operations` |
| `trasker-server-api-rest` | `trasker-server` |
| `trasker-client`, `trasker-client-cli`, `trasker-listener` | `trasker` |
| `trasker-store-postgres`, `trasker-artifact-s3`, `trasker-journal-file` | New |
| `trasker-server-mcp`, `trasker-client-tui`, `trasker-client-web` | New |

**Dependency rules**
1. `trasker-domain` depends on no other `trasker` crate. It does not use a database, a network, a clock or asynchronous code.
2. `trasker-protocol` depends only on `trasker-domain`.
3. `trasker-operations` depends on `trasker-domain` and `trasker-protocol`.
4. `trasker-server` depends on `trasker-operations`. Only its start code names a specific driver. All other code uses the traits.
5. `trasker` depends only on `trasker-protocol` and `trasker-domain`. Thus the client cannot contain code that opens a store.
6. `scripts/check-crate-layers.sh` checks the dependencies between the crates.
7. A later driver crate depends on `trasker-operations`, for its trait, and on `trasker-domain`.
8. The HTTP and MCP code only translates requests.
9. Only `trasker-server` and `trasker` use asynchronous code.

## Code structure [first]

The code has one crate for each layer, and one module for each concern. A crate for each concern is not practical. The concerns need each other, and Rust crates cannot depend on each other in a loop.

```text
trasker-domain/src/
  work/           task.rs  relation.rs  label.rs
  flow/           lane.rs  status.rs
  planning/       project.rs
  collaboration/  comment.rs  question.rs  artifact.rs  file.rs
  access/         workspace.rs  actor.rs  grant.rs  token.rs
  events/         event.rs  subscription.rs
```

`trasker-operations` has the same modules, so a developer can find the rule and the steps of `take` in the same place in each crate.

**Domain layer**
- The attributes are private. Code can change an object only through its methods, such as `task.take(...)`.
- Each identifier has its own type. Thus the compiler refuses a lane identifier in the place of a task identifier.
- A method returns the changed object with its events, or a specific error. Without an event, the command changed nothing, and the store saves nothing.
- Some rules need facts about many tasks, such as loops, unique names and open sub-tasks. The operations layer loads the facts, and the domain layer decides.
- The caller supplies the current time and new identifiers. Thus tests need no database and no clock.

**Operations layer.** Each command is one ordinary function, such as `take`. It does all these steps in one write transaction (R9):
1. Open a `Writer`, which starts the transaction. Then read the clock.
2. Check the token and the access of the caller.
3. Load the objects and all necessary facts.
4. Call the domain method. It returns the changed objects and their events.
5. Give them to `prepare`, which writes them into the transaction.
6. Read the reply from the same transaction. It contains the state after the changes.
7. Call `commit`, which saves everything or nothing.

Steps 1, 2 and 5 to 7 are shared code: `Context::command` for a command, and `Context::query` for a query. It opens the store, reads the clock, and finds the actor and its grants. The operation returns its changes and the identifier of the object in the reply, and the shared code saves them. Only this code can make an `Answer`, so a new operation cannot forget the token.

`Context::command` also handles the [`request_id`](events.md#rules-for-all-changes). It looks for the `request_id` before step 3, and saves it in step 5. For a repeat, it does only step 6. Each response type of a command implements the trait `Reply`, which reads the object by its identifier and checks what the caller can see. Without it, the command does not compile. Thus each command can be repeated, and the first reply and the reply to a repeat come from the same code. A command that can find nothing to do, such as `next`, uses `Context::command_or_nothing`. If it finds nothing, it saves nothing, also not the `request_id`.

The operation then checks the level in its own scope. This check gives a `Permit`, and only a `Permit` starts the changes of a command. Thus an operation cannot forget the check. For each level above `read`, the check also refuses an [archived lane](flow.md#lane-first). But the compiler does not know if the scope is correct, so a test of each operation must show it. For an object that the request names, one shared helper loads it and does the check. A hidden object gets the same `not_found` as a missing one, and only a visible object can give `access_denied`. See [Hidden objects](errors.md#hidden-objects-first).

All operations share the type `OperationError`. It gives each error its class, code and message in one place.

[The data store trait](#the-data-store-trait-first) describes the `Writer`.

**Stored formats.** The database, the events and the HTTP API each have their own types. Do not store or send a domain type directly. Otherwise a new name in the code makes old data unreadable.

**Add an operation or an object**

`trasker-protocol` has one list of operations. Each entry gives the name, the request and response types, the required access, the HTTP route and the use in MCP. The [command line](#commands-of-the-command-line-first) has its own code for flags and help text.

Two Rust types hold the list:
- The enum `Operation` has one case for each operation. A `match` gives the data of each case: its name, route and level. The steps of the operation give the scope for that level.
- The trait `Call` connects an operation to its types. The request type implements it:

  ```rust
  trait Call: Serialize {
      const OPERATION: Operation;
      type Response;
  }
  ```

The server does not read JSON into the request type, because that stops at the first mistake. `trasker-operations` has a checked form of each request, with domain types. It reads one field at a time with `Fields`, which collects all mistakes before the operation starts. The checked form names its request type, and so its operation. Thus the route and the necessary level always belong to the same operation, and the steps do not name it.

The server has a `match` on `Operation`. Thus a new case does not compile until the server handles it. For the command line, a test does this check.

| Part | Result of a new operation or object |
| --- | --- |
| HTTP API | The code makes the route from the list. |
| Command line | A test in `make check` fails until the command exists. |
| MCP [later] | The entry must say if MCP shows the operation. Too many tools fill the context of an agent. |
| Steps in `trasker-operations` | The code does not compile until they exist. |
| Drivers | The code does not compile until they have each new trait method. |
| Events | The code does not compile until a new event has its type, its stored form and its form in the API. The type filter then accepts it. A new type of object also needs a rule that says who reads its events. |
| Terminal UI | The code does not compile until it handles the new object. |
| Web UI | The same, if it uses Rust or generated types. |

- These checks need a `match` that names each case. The Clippy lint `wildcard_enum_match_arm` refuses a general `_` case. Switch it on only in the modules that handle operations, objects and events, because it applies to almost all types.
- The compiler checks that code exists, and not that it is correct. The shared test suites must check the drivers and the database changes.
- Write the first entries of the list by hand. Add a macro only when the pattern is stable.

## Commands of the command line [first]

`trasker` has one argument struct for each command, and one function that changes it into the request. The structs use the derive macros of `clap`. Their doc comments are the help text.

- **Parser.** `trasker-protocol` never depends on a parser. `trasker-server` can use `clap` for its own commands.
- **Shared code.** Code that exists one time sends the request, repeats it after a lost reply, and prints the result or the error.
- **No forgotten field.** The function writes each field of the request. Request types do not implement `Default`, and the function does not use `..`. Thus a new field does not compile until the command handles it.
- **No forgotten command.** A test in `make check` goes through the list of operations. It looks for each command under the name of its operation, such as `task set-status` for `set_status`. It also refuses a command without an operation, and an operation without a command, unless a short list in the test names it with a reason.

These commands do more than send one request:

| Command | Additional work |
| --- | --- |
| `init`, `guide` | Local work. `guide` contacts no server. |
| `question wait`, `event follow`, `listener run` | Follow a stream |
| `artifact add`, `artifact download` | Send or get a file |
| `task create`, `question ask` | Send the files of the new artifacts first |
| `token create --save` | Writes the secret and the client configuration |
| `label update`, `label archive`, `label restore` | Find the label from its name |
| The commands of `project`, except `create` and `list` | Find the project from its name |
| `status update`, `status archive`, `status restore` | Find the status from its name and its lane |
| Changes to a task | Read the version or the holder first, if necessary. One shared helper does this. |
| Commands with a [warning](command-line.md#confirmation-first) | Ask the user, or need `--yes`. One shared helper does this. |

**Why the flags do not come from the list.** Few commands have flags that agree exactly with the fields of the request. For example, `task create` uses the lane of the directory, and `--all-lanes` is not a field. A parser on the request types would also put `clap` in the server. A table of flags in the list would need our own parser code, and the compiler could not compare it with the request. The cost of this form is that field names appear two times.

## HTTP crates [first]

The server uses `axum`, and the client uses `hyper` directly. Both operate on a Unix socket and permit responses that stay open.

- In the server, run database reads and file work in `spawn_blocking`, because they block. The client does one command, so it reads and writes a file directly. If the disk does not answer, its time limit cannot stop the command.
- After a commit, the write thread publishes only the latest event number. Each stream then reads the store from its own position. Thus a slow stream never delays a write.
- Read an upload as a stream, and count its bytes. The default limit of `axum` does not apply to a stream.
- At a stop, end the event streams first. The server otherwise waits for them without end.
- Use `tokio` 1.54.1 or later. Version 1.54.0 has a [memory fault](https://rustsec.org/advisories/RUSTSEC-2026-0384.html).

`tiny_http` needs fewer crates and no asynchronous code. But no one maintains it, it has two open CVEs, and open streams can leave a new connection waiting.

## Write thread and reads [first]

**Writes.** `trasker-server` owns the write thread. `trasker-operations` has only ordinary functions, so offline commands and tests call them without this thread.

1. The request handler puts a closure in a queue. The closure runs one operation and sends the reply through a `oneshot` channel. The thread itself knows no operations.
2. The queue holds a maximum of 1,024 commands. If it is full, the caller gets `server_not_ready`.
3. If the client is gone before its command starts, the thread skips the command. A command that started always finishes.
4. Each command has its own commit.
5. The command reads its reply in its own transaction, directly before the commit. Thus the reply shows the result of this command, and not a later change. If the read fails, nothing is saved. Thus an error never comes from a saved command, and the read does not wait for one of the read connections.
6. If a command panics, the thread drops the `Writer`, so nothing is saved. The caller gets `internal_error`, and the thread continues with the next command.

**Reads.** A `GET` of JSON uses one `Reader` for the token, the access, all queries and the position. The `Reader` sees one fixed state, and writes do not wait for it. `Trasker-Position` contains the highest event number in that state.

- The server has 8 connections for reads. More reads wait.
- A stream opens a short `Reader` for each group of events. An open one would let the WAL file grow, and would delay the clean-up after a redaction.

**Maintenance.** One maintenance task makes the snapshots, does the redactions and removes unused files. It does one job at a time, so these jobs never operate together. It is a `tokio` task, and its slow work uses the threads for blocking work.

| Work | Thread | Writes during it |
| --- | --- | --- |
| Copy the store, and copy artifact files to a snapshot | Maintenance, with its own connection | Continue |
| The transaction of a redaction, `erase_deleted`, and each deletion of an artifact file | Write thread, for the maintenance task | Wait in the queue |

- A redaction waits for its turn before its transaction starts. Thus a snapshot in progress does not stop other writes.
- `erase_deleted` needs a moment without readers. The SQLite driver lets no new `Reader` open, waits until the open ones close, and empties the WAL file. Then readers can open again. It stops no query, and streams stay connected.
- Writes continue before the new snapshot of a redaction starts, because the store no longer contains the text.

**Token.** The handler gives only the hash of the token to the operation. The operation checks it with its own `Reader` or `Writer`. Thus a token that is revoked while a command waits in the queue does not operate.

## Drivers

The domain does not know any storage product. Rust traits in `trasker-operations` define the contracts. The first version has two traits, with one driver for each. Thus no setting selects a driver.

| Trait | Holds | First driver | Later drivers |
| --- | --- | --- | --- |
| Data store | State and events | SQLite | Postgres |
| Artifact store | File content | Local directory | S3 |
| Journal [later] | A copy of the events | Append-only file | Postgres |

Each trait has one test suite, and all its drivers must pass it.

### The data store trait [first]

A driver only loads and saves. The steps of a command exist one time, in `trasker-operations`.

```rust
trait Store: Send + Sync {
    fn reader(&self) -> Result<Box<dyn Reader + '_>, StoreError>;
    fn writer(&self) -> Result<Box<dyn Writer + '_>, StoreError>;
    fn copy_to(&self, path: &Path) -> Result<EventNumber, StoreError>;
    fn erase_deleted(&self) -> Result<(), StoreError>;
}

trait Reader {
    fn task(&self, id: TaskId) -> Result<Option<SavedTask>, StoreError>;
    // One small method for each object, fact or list.
}

trait Writer: Reader {
    fn prepare<'a>(self: Box<Self>, changes: Changes) -> Result<Box<dyn Prepared + 'a>, StoreError>
    where
        Self: 'a;
}

trait Prepared: Reader {
    fn commit(self: Box<Self>) -> Result<Committed, StoreError>;
}
```

- **One save.** `commit` is the only method that saves a command. A `Writer` or a `Prepared` that is dropped without it saves nothing.
- **Reply before the commit.** `Prepared` reads the state after the changes, which no other reader sees yet.
- **`Changes`** contains each changed object together with its events. A domain method returns the two as one value, `Changed<T>`, and only the domain can make one. Thus code cannot save a change without its events (R1). The few values without an event have their own cases, such as the position of a subscription and a `request_id`.
- **Copy.** `copy_to` writes a complete copy of the store at one event number, and returns that number. Writes continue. SQLite uses `VACUUM INTO`.
- **Erase.** `erase_deleted` removes deleted text from the disk. It succeeds only if no deleted text remains. SQLite uses `VACUUM` and empties the WAL file.
- **No method for an upgrade or a restore.** An upgrade is a part of opening a store, before the trait exists. A restore opens the copy and saves its changes with `prepare` and `commit`.
- **All facts first.** An operation loads everything before it calls the domain. The domain calculates each further effect in memory, such as `task.unblocked` after many sub-tasks are canceled.
- **Event numbers.** `prepare` numbers the events in their order. Then it sets the `version` of each changed task. The domain says which events change the version. Thus a `Task` has no version, and a `Reader` gives it together with its version, as a `SavedTask`. `Committed` gives the last number, which the write thread publishes.
- **Time and identifiers.** An operation gets a clock and a source of identifiers as arguments. It reads the clock one time, after the `Writer` opens. Thus the wait in the queue does not put the times of events in the wrong order. All events of one command have the same time.
- **Larger loads.** Start with small methods. Add a method that loads many facts together only when a measurement shows the need.

**Rules in queries.** The domain decides every rule, with one exception. The store must select the ready and readable tasks itself, because 10,000 open tasks are too many to load.
- For `next`, the store finds the first candidate. The domain then checks it with its own rules: the filter selects the task, and nothing stops the caller from starting it. If the two disagree, the caller gets `internal_error`, and no task is taken.
- For a list, only the query decides.
- The test suite of the driver makes workspaces with random contents. It compares each of these queries with the domain function.

**Tests of operations** use the SQLite driver with a temporary file. A fake store is a second driver, and it can be wrong. [Tests](testing.md) gives the other rules.

**Why the trait does not have one method for each command.** `store.take_task(...)` is easier to read. But each driver would repeat the steps of each command, and two drivers could then disagree. The functions in `trasker-operations` have these readable names instead.

### Rules for the traits

- Keep the traits small. One driver cannot prove that a trait is correct, so expect changes when the second driver comes.
- When a second driver exists, the server configuration selects one when the program starts. Rust cannot use a trait with `async fn` directly for this. Use ordinary functions, and do all writes in one dedicated thread.
