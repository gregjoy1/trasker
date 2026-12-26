# Tests

How tests prove the behaviour that is difficult to test: failed saves, crashes, parallel work and time limits. The [build plan](../first-version.md) lists the checks for each step.

## Which form a test has [first]

| Subject of the test | Form |
| --- | --- |
| A rule | Call the domain. It needs no database and no clock. |
| Access, a failed save, a redaction, a restore, or parallel transactions | Call the operation directly, with the SQLite driver and a temporary file. |
| The process, the socket, the lock, a kill, a stream, the listener, an exit code or a lost reply | Start a real server. |

Product code contains no switch, flag or variable that causes a fault for a test.

**Process tests**
- They start `trasker-server run`, which stays in the foreground. Thus the test owns the process and can kill it. Only the tests of `start` use `start`.
- Tests of the server alone are in `crates/trasker-server/tests/`.
- Tests that need both binaries are in `crates/trasker/tests/`. They find `trasker-server` in the directory that contains `trasker`. If it is missing, the test fails and names the command `cargo test --workspace`.
- One helper file starts and kills servers. Both directories include it by its path, because `trasker` must not depend on `trasker-server`.
- After a change to the server, do not trust `cargo test -p trasker`. It does not build the server, so it can use an old one. `make check` always builds both.

## Failures and crashes [first]

**A failed save.** The test adds a trigger to its temporary database. The trigger refuses each insert into the last table that `commit` writes. Everything that `commit` wrote before must then disappear.

**A panic.** The test gives the write thread a closure that opens a `Writer` and then panics. The store must not change, and the next command must operate.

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

**A power failure.** No test proves this. A kill does not lose data that the operating system already has. A test checks only that the write connection has the [necessary settings](storage.md#sqlite-rules).

## Parallel work [first]

One thread does all writes in the server. Thus a test through a server cannot show that the transaction itself is safe. There are three tests:

| Test | Proves |
| --- | --- |
| 50 threads, each with its own session, start together. They call `next` on one store until no task is ready. | The transaction |
| A smaller number of `trasker task next` processes use one real server. | The queue and the replies |
| Many threads send random commands to one store, such as `take`, `release`, `set_status` and changes of the parent. | The rules that need facts about many tasks |

After the two tests of `next`:
- Each ready task was given one time, to one session.
- The holder in the store agrees with the reply.
- Each task has exactly one event for its take.

After the random commands:
- There is no loop.
- No `done` parent has an open sub-task.
- The state of each task agrees with its last events.

## Random tests [first]

Random tests use `proptest`, which reduces a failure to a small example. It is only a development dependency.

- `make check` uses a fixed seed and few cases. Thus a new random case never stops a change that did not cause it.
- `make check-slow` uses a new seed each time, and prints it.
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
| Long runs of the random tests and the kill test | The same checks as in `make check` |
| A quiet stream with the real time limits | It stays open for longer than 30 seconds |

- The time of a call starts when its operation starts, and ends with its reply. The wait in the queue does not count. The test also prints the median and the maximum.
- Mark each slow test with `#[ignore = "slow: ..."]`. Thus `make check` still compiles it.
- CI runs `make check-slow` on each push to `main`, on Linux only. A release needs it to pass.
