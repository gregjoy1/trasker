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
  collaboration/  comment.rs  artifact.rs
  access/         workspace.rs  actor.rs  grant.rs  token.rs
  events/         event.rs  subscription.rs
```

`trasker-operations` has the same modules, so a developer can find the rule and the steps of `take` in the same place in each crate.

**Domain layer**
- The attributes are private. Code can change an object only through its methods, such as `task.take(...)`.
- Each identifier has its own type. Thus the compiler refuses a lane identifier in the place of a task identifier.
- A method returns one or more events, or a specific error.
- Some rules need facts about many tasks, such as loops, unique names and open sub-tasks. The operations layer loads the facts, and the domain layer decides.
- The caller supplies the current time and new identifiers. Thus tests need no database and no clock.

**Operations layer.** Each command does all these steps in one write transaction (R9):
1. Start the transaction.
2. Check the access of the caller.
3. Load the objects and the necessary facts.
4. Call the domain method.
5. Save the change and its events, and commit.

**Stored formats.** The database, the events and the HTTP API each have their own types. Do not store or send a domain type directly. Otherwise a new name in the code makes old data unreadable.

**Add an operation or an object**

`trasker-protocol` has one list of operations. Each entry gives the name, the request and response types, the required access, the HTTP route, the main value of the [CLI command](command-line.md) and the use in MCP.

| Part | Result of a new operation or object |
| --- | --- |
| HTTP API and a basic CLI command | The code makes them from the list. |
| MCP [later] | The entry must say if MCP shows the operation. Too many tools fill the context of an agent. |
| Steps in `trasker-operations` | The code does not compile until they exist. |
| Drivers | The code does not compile until they have each new trait method. |
| Terminal UI | The code does not compile until it handles the new object. |
| Web UI | The same, if it uses Rust or generated types. |

- These checks need a `match` that names each case. The Clippy lint `wildcard_enum_match_arm` refuses a general `_` case. Switch it on only in the modules that handle operations, objects and events, because it applies to almost all types.
- The compiler checks that code exists, and not that it is correct. The shared test suites must check the drivers and the database changes.
- Write the first entries of the list by hand. Add a macro only when the pattern is stable.

## HTTP crates [first]

The server uses `axum`, and the client uses `hyper` directly. Both operate on a Unix socket and permit responses that stay open.

- Run database reads and file work in `spawn_blocking`, because they block.
- After a commit, the write thread publishes only the latest event number. Each stream then reads the store from its own position. Thus a slow stream never delays a write.
- Read an upload as a stream, and count its bytes. The default limit of `axum` does not apply to a stream.
- At a stop, end the event streams first. The server otherwise waits for them without end.
- Use `tokio` 1.54.1 or later. Version 1.54.0 has a [memory fault](https://rustsec.org/advisories/RUSTSEC-2026-0384.html).

`tiny_http` needs fewer crates and no asynchronous code. But no one maintains it, it has two open CVEs, and open streams can leave a new connection waiting.

## Drivers

The domain does not know any storage product. Rust traits in `trasker-operations` define the contracts. The first version has two traits, with one driver for each. Thus no setting selects a driver.

| Trait | Holds | First driver | Later drivers |
| --- | --- | --- | --- |
| Data store | State and events | SQLite | Postgres |
| Artifact store | File content | Local directory | S3 |
| Journal [later] | A copy of the events | Append-only file | Postgres |

Each trait has one test suite, and all its drivers must pass it.

- Keep the traits small. One driver cannot prove that a trait is correct, so expect changes when the second driver comes.
- When a second driver exists, the server configuration selects one when the program starts. Rust cannot use a trait with `async fn` directly for this. Use ordinary functions, and do all writes in one dedicated thread.
