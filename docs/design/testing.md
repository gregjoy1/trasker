# Tests

How tests prove the behaviour that is difficult to test: failed saves, crashes, parallel work, time limits and complete stories. It also describes the sample workspaces. The [build plan](../first-version.md) lists the checks for each step.

## Which form a test has [first]

| Subject of the test | Form |
| --- | --- |
| A rule | Call the domain. It needs no database and no clock. |
| Access, a failed save, a redaction, a restore, or parallel transactions | Call the operation directly, with the SQLite driver and a temporary file. |
| The process, the socket, the lock, a kill, a stream, the listener, an exit code or a lost reply | Start a real server. |
| Many steps that depend on each other | Add them to an [end-to-end story](#end-to-end-stories-first). |

Product code contains no switch, flag or variable that causes a fault for a test.

**Process tests**
- They start `trasker-server run`, which stays in the foreground. Thus the test owns the process and can kill it. Only the tests of `start` use `start`.
- Tests of the server alone are in `crates/trasker-server/tests/`.
- Tests that need both binaries are in `crates/trasker/tests/`. They find `trasker-server` in the directory that contains `trasker`. If it is missing, the test fails and names the command `cargo test --workspace`.
- One helper file starts and kills servers. Both directories include it by its path, because `trasker` must not depend on `trasker-server`.
- After a change to the server, do not trust `cargo test -p trasker`. It does not build the server, so it can use an old one. `make check` always builds both.

## End-to-end stories [first]

An end-to-end story is one long test that starts from nothing and uses only the two real binaries. There are three:

| Story | Contents | Build steps |
| --- | --- | --- |
| Shared repository | Setup, sub-tasks and blockers, two agents in two worktrees, a question and its answer, a listener, and the history | Starts in step 1, and grows through step 5 |
| Email | All steps of the [walkthrough](walkthrough.md), with a separate actor and separate grants for each role | Step 4 |
| Recovery | A snapshot, more work, a redaction, a restore, a reset of a lost token, then more work. The old tokens are refused, and the listener does not repeat its command | Step 6 |

**Critical paths.** A path is critical if it is a line of the [result](../first-version.md#result) of the first version, a step of the walkthrough, or a way to recover data. This table shows that each one has a story. When you add a critical path, add it here.

| Critical path | Story |
| --- | --- |
| Result 1 to 6 | Shared repository |
| Result 7 | Recovery |
| Walkthrough 1 to 10 | Email |
| `snapshot create`, `redact`, `restore`, `reset-token` | Recovery |

No test checks that a story uses each operation. Each operation has its own tests, and rare commands would make the stories difficult to read.

**Rules**
- The stories are in `crates/trasker/tests/`, and obey the rules for process tests.
- Each story has its own temporary directory. It sets `XDG_CONFIG_HOME` and `XDG_DATA_HOME` to paths in it, and removes each inherited `TRASKER_*` variable. Thus it never touches a real workspace.
- Each step has a name, such as `Email 5: the human replies`.
- A story stops at its first failure, because the later steps depend on it. It prints the name of the step, the command, the exit code, the output and the end of the server log. It keeps its directory and prints the path. It never prints a secret.
- The stories run in `make check`. If all three together take more than approximately 20 seconds, move the slowest one to `make check-slow`.

## Sample workspaces [first]

A sample workspace is a workspace with invented contents, for tests and to try the program by hand. "Seed" is not its name, because a seed is the start value of a [random test](#random-tests-first).

| Name | Contents |
| --- | --- |
| `new` | The result of `trasker-server init`, with one empty lane |
| `busy` | Approximately 40 tasks in three lanes. See the list below. |
| `large` | The [size to support](../first-version.md#size-to-support) |

`busy` contains at least one of each of these:
- A task of each status type.
- A new hold, and a hold that is three days old.
- A reserved, a blocked and a ready task, and a sub-task in a different lane.
- A label of the workspace, a label of one lane, and metadata.
- An open question on the turn of each side, an answered question and a withdrawn one.
- A project with tasks from two lanes.
- A task mention, an actor mention, a task with external text, and an external comment.
- An artifact with a file, and an artifact with a link.
- A task that moved to a different lane, and a lane with its own statuses. One status of that lane is archived.
- The actor `translator`, which can read only the lane `DOCS`.
- The external actor `mail-importer`, which has only `submit` on the lane `SHOP`.
- A stopped subscription and a complete redaction.

Each build step adds its own objects to `busy`.

**How the code makes one.** The code calls the real operations, and supplies the [clock and the identifiers](architecture.md#the-data-store-trait-first). Thus a sample obeys all rules, and can contain old dates. The code is in `crates/trasker-server/examples/sample/`, so no release contains it. Tests include its directory `contents/` by its path.

- **Copies in `large`.** One commit for each command would need more than an hour. Thus the real operations make only the first 200 tasks and their 2,000 events. SQL then copies these rows 499 times, each time one day later, with new identifiers, keys and event numbers.
- **Texts in `large`.** Each block also has comments, questions, links and mentions, and half of its tasks belong to one of five projects. It has no files, because a copy would share the file.
- The names, the text and the order are always the same. Only the secrets of the tokens are random.
- All dates count back from a base time. By hand, it is the current time. In a test, it is fixed.

**By hand.** `make sample NAME=busy` does these steps:
1. It builds both binaries.
2. It stops the server of the old sample and deletes its directory, `target/samples/busy/`. In a copied clone, the old configuration names the server of the original clone, and that server stays. If the step cannot read the old configuration, it says which directory to delete.
3. It makes the sample there, starts its server and connects the client.
4. It prints a `source` command for the file `env` in that directory.

The file `env` sets `XDG_CONFIG_HOME`, `XDG_DATA_HOME` and `PATH` for one shell, and removes each `TRASKER_*` variable. Thus both programs find only the sample, and not the real workspace.

- **Each directory selects the sample.** The client configuration of the sample has one entry, for `/`, without a lane. Give `--lane` to create a task.
- **Each actor has a saved token.** The saved tokens are `human`, `agent`, and the handle of each other actor. Thus `trasker lane list --as translator` shows only the lane `DOCS`.
- **The socket** is `target/samples/<name>/run/socket`. In its usual place below the data, the path is too long for a socket if the repository is a worktree in a deep directory.

**In tests**

| Test | Sample |
| --- | --- |
| The size to support | `large` |
| An upgrade | The `busy` store of each released version |
| All others | None. Each test makes its own small data, so a change to `busy` does not break it. |

**Stores for the upgrade test.** Before each release, save the database and the artifact files of `busy` in git. A release needs them. Never change or regenerate them, because new code would write the new format.

A state that lasts only until the next start, such as an incomplete redaction, is not in a sample. Its own test makes it.

## Failures and crashes [first]

**A failed save.** The test adds a trigger to its temporary database. The trigger refuses each insert into the last table that `prepare` writes. Everything that `prepare` wrote before must then disappear.

**A panic.** The test gives the write thread a closure that opens a `Writer`, calls `prepare`, and then panics before the commit. The store must not change, and the next command must operate.

**A stop during a redaction.** The steps are a [fixed list](events.md#an-incomplete-redaction-first), and each is safe to repeat. For each number of steps, the test does this:
1. Run that number of steps, then close the store.
2. Open the store in the same way as a server that starts.
3. Check that the redacted word is not in the database file, the WAL file or a snapshot.
4. Check that the mark is gone, and that the log has one redaction event.

A second test removes the snapshot directory before the redaction. The command must succeed and report the remaining steps, and the server must start again. After the directory returns, `snapshot create` must complete the redaction.

**A kill.** Many `trasker` processes write at the same time, and the test records each reply that confirms a change. The test then kills the server with `SIGKILL` and starts it again.
- Each confirmed change must exist.
- Each change must have its events.
- A command without a reply can be saved or not saved, but never half-saved.

The processes make lanes, grants and tasks, and move the tasks to a different lane. They also write comments, and ask questions and answer them.

A second test does the same while the processes send files. After the start, each artifact must have its file with the correct hash, and the clean-up must remove all other files.

**A power failure.** No test proves this. A kill does not lose data that the operating system already has. A test checks only that the write connection has the [necessary settings](storage.md#sqlite-rules).

## Parallel work [first]

One thread does all writes in the server. Thus a test through a server cannot show that the transaction itself is safe. There are three tests:

| Test | Proves |
| --- | --- |
| 50 threads, each with its own session, start together. They call `next` on one store until no task is ready. | The transaction |
| A smaller number of `trasker task next` processes use one real server. | The queue and the replies |
| Many threads send random commands to one store, such as `take`, `set_status` and `move_lane`. Other commands change projects, comments, questions and artifacts, give and revoke grants, deactivate and reactivate actors, and archive and restore statuses and lanes. | The rules that need facts about many objects |

After the two tests of `next`:
- Each ready task was given one time, to one session.
- The holder in the store agrees with the reply.
- Each task has exactly one event for its take.

After the random commands:
- There is no loop.
- No `done` parent has an open sub-task.
- The state of each task agrees with its last events.
- The events alone give the same grants, statuses, lanes and keys as the store.
- They also give the same projects, comments, questions, artifacts and task mentions. Each new mention of an actor has exactly one event.
- The search index agrees with all texts, and each artifact with a file has it.
- After each event, at least one workspace admin remains that has a usable token.
- No event changes a task in an archived lane, and no deactivated actor causes an event.
- After each command, no task is assigned to a deactivated actor.

## Random tests [first]

Random tests use `proptest`, which reduces a failure to a small example. It is only a development dependency.

- `make check` uses a fixed seed and few cases. Thus a new random case never stops a change that did not cause it.
- `make check-slow` uses a new seed each time, and prints it.
- To repeat a slow run, give its seed in the variable `RANDOM_SEED`.
- When a random case fails, add it as a normal test with its own name, together with the correction.
- A test with threads cannot repeat a failure exactly, because the operating system selects the order. It prints its seed and its commands.

## Time limits [first]

- The fixed limits are arguments of the internal code, such as the 15 seconds before a sign of life. Only the start code supplies the real values. Tests in the same process supply short ones.
- A test never waits for a fixed time and then expects a result. It repeats its check until the result is correct, and fails after a long time limit.

## Slow tests [first]

`make check` contains all tests except the slow ones, with small sizes. The pre-push hook runs it, so keep it fast.

`make check-slow` uses a release build, and contains only these tests:

| Test | Passes if |
| --- | --- |
| The [size to support](../first-version.md#size-to-support), with 50 simulated agents that read and write | 95% of the calls take less than 100 ms, separately for `task next` and for one page of `task list` |
| A replay of the events of a small `large`, which has only two copies | Its tasks agree with its events, and each step obeys the rules |
| Long runs of the random tests and the kill test | The same checks as in `make check` |
| A quiet stream with the real time limits | It stays open for longer than 30 seconds |

- The time of a call starts when its operation starts, and ends with its reply. The wait in the queue does not count. The test also prints the median and the maximum.
- The first test also prints the times of other calls, such as `search`, `summary` and the lists of questions and artifacts. One caller sends them, and they have no target.
- Mark each slow test with `#[ignore = "slow: ..."]`. Thus `make check` still compiles it.
- The slow tests run one after the other, because a second test would change the times.
- CI runs `make check-slow` on each push to `main`, on Linux only. A release needs it to pass, so the release workflow runs it again for the commit of the tag.
