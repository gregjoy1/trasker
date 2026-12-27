# Command line

The form of the commands, their output and their exit codes.

## Form of a command [first]

Each command names an object, then an operation: `trasker <object> <operation> [arguments]`. There are no short names.

```sh
trasker task create "Fix login" --parent ENG-1 --label ready-for-agent
trasker task next
trasker task set-status ENG-2 Done
trasker question ask ENG-2 "7 or 30 days?" --to greg
```

- **Exceptions.** Four commands stand alone: `trasker init`, `trasker summary`, `trasker search` and `trasker guide`. The last one prints the [guide for agents](guide.md), and needs no server or configuration.
- **Server.** The commands that start, stop, make or restore a store belong to a different program, `trasker-server`. See [Running trasker](running.md#local-server).
- **Names.** An operation has the name that the model gives it, with a hyphen for each underscore. Thus `set_status` becomes `set-status`. `list` and `show` read objects.
- **Source.** Each operation has a command, and a test checks this. The flags and the help text are code in `trasker`. See [Architecture](architecture.md#commands-of-the-command-line-first).

**Arguments**

1. The object comes first, then a maximum of one main value. All other values are flags. There are three exceptions. `grant give` has two values: the actor and the level. `question accept` has the reply as its second value. A command that writes a comment or a question has its text as the second value.
2. `-` as the value of a text argument reads the text from standard input, such as `--description - < spec.md`. The text arguments are a title, a description, the text of a comment or a question, a reason, an `external_ref`, and the new name of an object. One command can do this only one time.

   Programs such as `echo` add a line end to their output. For a [short text](text.md#text-that-the-tracker-refuses-first), the command line thus removes exactly one line end (LF or CRLF) from the end of standard input. It sends a long text exactly as it reads it.
3. `task set-status` takes a status name, or a type with `--type done`. In `task create`, the name is a flag too: `--status Backlog`. A type selects the first status of that type in the lane, by position.
4. `question ask` takes the task, the text, and the asked actor in `--to`. It prints the identifier of the question. `question reply` takes this identifier and the text. It also takes a task key, if the task has exactly one open question to or from the caller. Otherwise the command refuses and lists the questions, and the caller gives the identifier of the question. A question on a closed task always needs its identifier. The server finds the question of a task key, after it looks for the `request_id`. Thus a [repeat](#lost-replies-first) gives the saved reply, also if the task has other open questions now. `--origin external` marks the text of a new question or reply as external. With `--accept`, the reply also becomes the answer. `question show` prints one question with all its replies.
5. `question accept` takes the identifiers of the question and of the reply. `question accept` and `question reply --accept` need `--replace` if the question already has an answer.
6. `question list` shows the open questions to and from the caller, the oldest first, and who replied last. `--my-turn` shows only those where it is the [turn](collaboration.md#comment-first) of the caller.
7. `subscription create` and `event list` accept the [event filters](events.md#filters-first) `--lane`, `--type` and `--subject`. A caller can repeat each one. `event list` says how many lanes of an event are [hidden](access.md#grant-first), and shows the reason of a release.
8. `listener run` takes the name of a subscription, and the command after `--`. See [Listener](running.md#listener-first).
9. `token create` takes the actor. `--name` gives the token a name, and `--kind` selects `human` or `agent`. `--expires-at` takes the same values as `--due-at`. Without `--save`, the command prints the secret one time. With `--save`, it [saves the secret](running.md#identity) and does not print it. The usual name of the token is then the saved name, and otherwise the name of its kind. `--replace` permits a saved name that exists. `token revoke` takes the identifier of a token.
10. `--mine` limits `question list` to the questions that the session of the caller asked. It limits `summary` as the [attention list](queries.md#attention-list-first) describes. Without a session name, the command refuses it.
11. `task update --clear <field>` removes a value, such as `--clear parent --clear due-at`. A caller can repeat it, and the help lists the permitted fields. The command refuses an empty value, such as `--parent ""`, because an empty shell variable could then remove data.
12. `--label` adds a label, in `task create` and in `task update`. `--remove-label` removes one. A caller can repeat both.
13. `--due-at` takes a date, which means the end of that day in the time zone of the user, or a time with an offset. If the client cannot find the time zone, it refuses a date.
14. `label update`, `label archive` and `label restore` take the name of a label of the workspace. For a label of a lane, the caller also gives `--lane`. An identifier needs no lane. These commands and `label create` ignore the lane of the directory, because a label for the workspace and one for a lane are different. The commands of `lane` take the key or the identifier of the lane, and also ignore the lane of the directory. `lane list --archived` adds the archived lanes.
15. `task set-metadata` takes a text with `--set <key>=<text>`, and a number, true or false with `--set-json <key>=<value>`. `--remove <key>` removes a key. Thus `--set ci.version=1.10` never becomes the number `1.1`.
16. The conditions of `task set-metadata` are `--if-empty <key>`, `--if-value <key>=<text>` and `--if-value-json <key>=<value>`. A caller can repeat each flag of the command, but it can use a key only one time for a change and one time for a condition.
17. `task create` takes metadata with `--metadata <key>=<text>` and `--metadata-json <key>=<value>`. `--external-ref` gives the identifier in the other system. `--origin external` marks the text as external.
18. `relation add` and `relation remove` take one task, and one flag with the other task, such as `relation add ENG-3 --blocked-by ENG-2`. The flags are the names in the [list of links](work.md#relation-first): `--blocks`, `--blocked-by`, `--duplicates`, `--duplicated-by`, `--relates-to`, `--spawned-from` and `--spawned`. `task create` accepts them too, and a caller can repeat them there.
19. `--parent` gives a task its parent, in `task create` and in `task update`. `task set-status --cancel-sub-tasks` also cancels all open sub-tasks, if the new status has the type `canceled`.
20. `workspace show` and `workspace update --name <name>` name no workspace, because a server has only one. `--workspace` selects the server, by its [local name](running.md#client-configuration). After `workspace update`, a notice says that this local name and all files stay as they are.
21. `actor create` takes the handle, and needs `--kind human` or `--kind agent`. `--display-name` gives a different name for display, and `--origin external` makes an importer. The help and a [notice](#output-first) say that the handle is permanent. `actor update` changes only the `--display-name`. `actor deactivate` and `actor reactivate` take the handle or the identifier. The help says that `actor deactivate` releases the tasks of the actor. `actor list` marks a deactivated actor for a workspace admin.
22. `grant give <actor> <level>` needs exactly one of `--lane <key>`, `--project <name>` and `--whole-workspace`. It ignores the lane of the directory and `TRASKER_LANE`, so that no one gives access by mistake. The flag is not `--workspace`, because that one selects the workspace of the client. `grant revoke` takes the identifier of the grant, which `grant give` and `grant list` print.
23. The commands of `status` need `--lane`, and ignore the lane of the directory and `TRASKER_LANE`, because they change the work of all actors in the lane. `status update`, `status archive` and `status restore` take the name of the status, or its identifier, which needs no lane. `status create` takes the name, and needs `--type`. `status reorder` takes the complete new [order](flow.md#status-first), with one `--status` for each status, such as `status reorder --lane EMAIL --status Triage --status Planning --status Done --status Canceled`. `lane show` lists the statuses.
24. `task move-lane` takes the task and the key of the new lane, such as `task move-lane ENG-2 OPS`. `--status` or `--type` selects the new status, as in `task create`. `--cancel-sub-tasks` operates as in `task set-status`. The command prints a [warning](#confirmation-first) and asks, unless the caller gives `--yes`. If the task is already in this lane, the command changes nothing, so it does not warn or ask. The server then refuses a different status, and the error names `trasker task set-status`.
25. `comment add` takes the task and the text, and `comment reply` and `comment edit` take the identifier of a comment and the text. `comment add` prints this identifier. `--origin external` marks the text of a new comment as external. `comment list` takes the task. It shows the comments and their replies, the oldest first. Each line of a text has an indent, so a text cannot look like the start of a different comment.
26. The commands of `project` take the name of the project, in any case, or its identifier. `project set-status` also takes the new status, such as `project set-status Launch active`. `--target-at` takes the same values as `--due-at`. `project list --archived` adds the archived projects. `--project` gives a task its project, in `task create` and in `task update`. In `task list`, it selects the tasks of a project, and a caller can repeat it.
27. `artifact add` takes the title, and needs `--usage input` or `--usage output`. It also needs exactly one of `--file <path>` and `--uri <link>`. With a file, `--file-name` and `--media-type` are optional. Without them, the path gives the name, and the ending of the name gives the type, or it is `application/octet-stream`. `artifact add` and `artifact list` need exactly one of `--task`, `--comment` and `--project`. `--kind`, `--origin external` and `--replaces <id>` are optional. `artifact show`, `artifact archive` and `artifact restore` take the identifier of the artifact, which `artifact add` prints. `artifact list --archived` adds the archived artifacts. An example is `artifact add "Pull request 7" --task ENG-2 --uri https://example.com/7 --usage output --kind pull_request`.
28. `summary` has no main value. It prints the groups of the attention list, the held tasks and the recent changes, always in this order, also if a part is empty. It shows only the start of a question or a comment. The commands in the output have no common flags, because the server does not know them. The caller adds those that it uses, such as `--as human` or `--session`.
29. `search` takes the words as one value, such as `trasker search "login page"`. The [rules of the search](queries.md#search-first) say what matches. The help says that a search does not include files or metadata.
30. `task create` and `question ask` attach artifacts with `--artifact-file <title>=<path>` and `--artifact-uri <title>=<link>`. A caller can repeat both. The first `=` ends the title, because a link can contain `=`. `--artifact-usage input` or `--artifact-usage output` is necessary with them, and applies to all of them. The path gives the name and the type of a file, as in `artifact add`. The files come first in the list of artifacts, and then the links. An example is `question ask ENG-2 "Is this correct?" --to greg --artifact-file "Prototype=./prototype.html" --artifact-usage output`. For a `kind`, a different usage or a title with `=`, use `artifact add`.

**Wrong arguments**

- The client checks only what it needs to make the request: the names of flags, permitted values, numbers and times. The server checks sizes, characters and all rules. The client also checks the size of a file, so that it does not send a file that is [too large](errors.md#codes-from-the-command-line-first).
- The permitted values come from the types that the client and the server share. Thus the help and the server agree.
- The client stops at the first wrong argument. The server reports [all format mistakes](errors.md#order-of-the-checks-first) together.
- A wrong argument gives the code `invalid_value` and the exit code `2`. With `--json`, this error is also JSON. The client looks for `--json` in the arguments before `--`, because it could not read them in the usual way.

**Lanes and defaults**

| Command | In a [directory](running.md#directories) with a lane | In other places |
| --- | --- | --- |
| `task list`, `task next` | The lane of the directory. `--lane` selects a different one, and can repeat. `--all-lanes` selects all. | All lanes, unless the caller gives `--lane` |
| `task create` | The lane of the directory, unless the caller gives `--lane` | Refused without `--lane` |

`TRASKER_LANE` replaces the lane of the directory. A flag replaces both.

`task list` shows only open tasks. `--closed` adds the closed ones. `--status` and `--type` show exactly the tasks that they name, also closed ones.

**Filters of tasks.** A task must match all [filters](queries.md#queries-first). A caller can repeat each flag with a value, except the flags with a time.

| Flags | Commands |
| --- | --- |
| `--status`, `--type`, `--label`, `--without-label`, `--parent`, `--below`, `--metadata`, `--metadata-json` | `task list`, `task next` |
| `--project`, `--assignee`, `--assignee-session`, `--held`, `--unheld`, `--priority`, `--ready`, `--blocked`, `--waits-for-review` | `task list` |
| `--created-after`, `--created-before`, `--updated-after`, `--updated-before`, `--due-after`, `--due-before` | `task list` |

- The flags with a time also take a date. The day itself is then not a part of the result: `--due-before 2026-12-31` does not show a task that is due on that day.
- The text of a row says if a task is blocked. `--json` gives all calculated values.

**Order and pages**

| Flag | Effect | Commands |
| --- | --- | --- |
| `--sort` | Selects the [order](queries.md#order-first) | `task list` |
| `--reverse` | Reverses the order | `task list` |
| `--newest-first` | Shows the newest events first | `event list` |
| `--limit` | Sets the number of rows in a page, from 1 to 200 | Each list, and `search` |
| `--after` | Continues after a cursor | Each list, and `search` |
| `--all` | Gets all pages | Each list, and `search` |

A list command prints one [page](queries.md#pages-first). If there are more rows, it prints a notice with the exact `--after` flag to standard error. With `--json`, the field `next_cursor` contains the cursor, or `null` on the last page. `--all` continues from the cursor in `--after`, if there is one.

**Common flags.** Each command accepts `--config`, `--workspace`, `--connection`, `--as`, `--session` and `--timeout`. Each one also has an environment variable. `trasker init` [ignores](running.md#connect-a-directory) the one for the workspace. Each command also accepts `--request-id`, which has no variable, because each command needs its own. A query ignores it, and `token create` [refuses it](#lost-replies-first). The default identity is the agent, so a human adds `--as human`. See [Client configuration](running.md#client-configuration).

## Expected version [first]

Each command that changes a [versioned field](events.md#rules-for-all-changes) of a task accepts `--version`, with the version that the caller read. If the task changed after that, the server refuses.

```sh
trasker task set-status ENG-2 Done --version 4183
```

- A command that replaces a title or a description needs `--version`.
- For other changes, it is optional. Without it, the command line reads the current version itself and sends that. This does not protect the caller from a change that it did not see. Thus an agent must always give `--version`.
- With `--request-id`, the command also needs `--version`. The version is a part of the content, so a version that the command line reads again would make a different command.
- The command line never repeats a command after a version conflict. The other change can be a reason not to do this one.
- `task show`, `task next`, `task take` and each command that changes a task print the version.
- `task set-metadata` accepts `--version`, but it never needs one and never reads one itself.

## Expected holder [first]

`task release`, `task assign` and `task set-status --release` name the [holder](work.md#task-first) that the caller expects. If the task now has a different one, the server refuses.

```sh
trasker task release ENG-2 --expected-assignee agent --expected-session build-1 \
  --expected-taken-at 2026-12-31T16:00:00.000Z
```

- The values come from `task show --json`. `--expected-unassigned` says that the task had no assignee.
- The flags are optional. Without them, the command line reads the current holder itself and sends that.
- **A release without the flags ends only a hold of the session of the caller, or a reservation.** If a different session holds the task, the command line refuses, because that hold can be newer than the one that the caller knows. A caller without a session name can end only a hold without one. To release the task of a session that stopped, give the flags.
- `task assign` without the flags can end the hold of a different session, because that is a usual reason to assign a task.
- With `--request-id`, the flags are necessary, for the same reason as `--version`.

## Wait for a reply [first]

`trasker question wait <id>` stops when the caller can continue, and prints the question with its replies. It stops when one of these is true:

- It is the [turn](collaboration.md#comment-first) of the caller.
- The question is answered or withdrawn.
- The task is closed.

A caller that is not the asker or the asked actor waits only for the last two.

1. The command reads the question first. Thus it also finds a reply that came before it started. If a tool stops the command, the agent can run it again and loses nothing.
2. Then it follows the [event stream](api.md#event-stream-first) from the position of that read. The server has no special operation for this.
3. If the connection stops, the command connects again and starts at step 1. If no server answers, it stops with the exit code `4`.

It has no time limit. `--for 10m` sets one, and the command then stops with the exit code `3`. `--timeout` is different: it applies only to a server that does not reply.

## Follow events [first]

`trasker event follow` prints the [event stream](api.md#event-stream-first), with one line of JSON for each event. It accepts the filters of `event list`. It starts with new events, or after the position in `--position`.

## Download a file [first]

`trasker artifact download <id> --output <path>` gets the file of an artifact. `--output -` writes it to standard output.

- `--output` is necessary. The `file_name` of an artifact can come from outside, and can point to a different directory.
- The command refuses to replace a file that exists, with the code `output_exists`.
- The file gets its name only when it is complete. An interrupted download leaves no file with that name. Until then, the data is in a hidden file in the same directory, `.trasker-download-<random>.part`. Only a killed command leaves it there.
- With `--output -`, standard output has exactly the bytes of the file, also with `--json`. If the exit code is not `0`, the output is not complete.

## Redact a field [first]

Each object with free text has the command `redact`. It removes a full field from the store. [Redaction](events.md#redaction) gives the rules.

```sh
trasker task redact ENG-2 --field title --field description
trasker event redact <id> --field session
```

| Object | Values of `--field` |
| --- | --- |
| `task` | `title`, `description`, `external-ref`, `metadata`, `metadata.<key>` |
| `comment`, `question` | `body` |
| `artifact` | `title`, `kind`, `uri`, `file-name`, `media-type`, `file` |
| `lane`, `status`, `label`, `project` | `name`, `description` |
| `actor` | `display-name` |
| `token`, `subscription` | `name` |
| `event` | `session`, `reason` |

- `--field` is necessary, and a caller can repeat it.
- `metadata.<key>` removes the key and its value. `metadata` removes all keys.
- `redact` does not accept `--version`. The text must go, even if someone changed the field a moment ago.

**Warning.** The command never shows the text or a metadata key, because a terminal or an agent would then keep a new copy.

```text
Redact description of ENG-2.
  This removes the full field from the task and from all its events.
  This deletes all 7 older snapshots. The oldest is from 2026-12-19.
  You cannot undo this.
  Copies can remain in other objects, in programs that read the events,
  and in snapshots or old stores in other places.
If a secret leaked, change the secret first.
Redact? [y/N]
```

For a session name, the first lines say that it goes from all tasks and events.

**Result.** The command prints the object as it is now, the number of changed events, the number of deleted snapshots and the name of the new snapshot. If a different artifact uses the same file, it lists that artifact and says that the file is not deleted yet.

If the redaction is [incomplete](events.md#an-incomplete-redaction-first), the exit code is still `0`. The command prints a warning to standard error, and `--json` gives the remaining steps in `incomplete`:

```text
Warning: the text is not in the store, but 7 old snapshots still contain it.
  The snapshot directory is missing: /Volumes/backup/trasker
  Connect the disk, then use: trasker snapshot create
```

## Output [first]

- **One text format.** Humans and agents get the same plain text. A pipe can remove the color, but it never changes the format.
- **JSON.** Only `--json` gives JSON, except for `event follow`, which always prints it. A script must use it, because the text format can change in each version.
- **Full task.** `task next` and `task take` print the full task, with its description, parent, labels, version and open questions, and the number of its comments and artifacts. Thus an agent does not need a second command.
- **Streams.** Results go to standard output. Errors and warnings go to standard error. With `--json`, an error is also JSON, and it still goes to standard error.
- **Notices.** A notice is a fact beside the result, such as an actor without grants. It goes to standard error and does not change the exit code. With `--json`, it is one line of JSON, `{"notice": {"code": "no_grants", "message": "..."}}`. It comes before an error, which is on its own line.

**Exit codes**

| Code | Meaning |
| --- | --- |
| `0` | Success |
| `1` | The command was refused, or it failed. This is each [error class](errors.md#classes-first) without its own code. |
| `2` | The command is wrong. The client or the server can find this. |
| `3` | Nothing yet: `task next` found nothing to take, or the time of `question wait --for` ended |
| `4` | No usable answer from the server. The client never starts one. See [Local server](running.md#local-server). |

The exit code gives only a coarse result. The [error](errors.md) in the output gives the class and the exact code.

## Lost replies [first]

If the connection stops after the client sent a write, the command could have succeeded. The command line handles this:

1. It makes a `request_id` for each write, unless the caller gives one with `--request-id`.
2. If it gets no reply, it sends the same command again, one time, with the same `request_id`. The server never does the work two times ([R8](events.md#rules-for-all-changes)).
3. If it still gets no reply, it stops with the code `outcome_unknown` and prints the `request_id`. The caller can repeat the command later with `--request-id`. If the command line read the [version](#expected-version-first) of a task itself, the message also gives that `--version`, because a repeat must send the same one. For the [expected holder](#expected-holder-first), it gives those flags. If the command gives a new name to a project, a label or a status, the repeat must select that object with the new name or its identifier. The command line finds the object first, and the old name finds nothing after the first command succeeded. The message says this.

A lost reply is a connection that stops too soon, or a time limit that ends. If the server answers the repeat with an error of the class `unavailable`, `unauthenticated` or `internal`, or if no server answers it, the code is also `outcome_unknown`. Such an error can come before the server looks for the `request_id`, so nothing says what became of the first command. The message and the detail `repeat_error` give the code of that error. If the reply is for a repeat, the command line prints a notice with the code `repeated`.

**Files.** `artifact add --file`, and `task create` and `question ask` with `--artifact-file`, send each file and then the command. If the reply to a file is lost, they send that file again, one time. The first copy is an unused upload, which the tracker removes. If the reply to the command is lost, the rules above apply, and a later repeat with `--request-id` sends the same files again. If the first command succeeded, the repeat adds nothing, and the tracker removes the new uploads. A download is never repeated.

`token create` has no `request_id`, so the command line never repeats it, and refuses `--request-id`. The message says to list the tokens, and to revoke one that is not wanted.

**Time limit.** The command line waits 30 seconds for a reply. This includes the time to connect. The repeat has its own 30 seconds, so a write stops after a maximum of 60 seconds. The caller can [change this](running.md#client-configuration).

| Command | Default limit |
| --- | --- |
| Usual commands | 30 seconds for the full reply |
| File transfers and event streams | 30 seconds without data. For a file, only `--timeout` changes this. |
| `redact`, `snapshot create` | None, because work on a large database can be slow |

Only the flag `--timeout` changes the limit of these two. The variable and the configuration do not. On a quiet event stream, the server regularly sends a sign that it still operates, so the limit does not close the stream.

## Confirmation [first]

Some commands need a warning first, such as `task move-lane`. In a terminal, the command shows the warning and asks. Without a terminal, it prints the warning and refuses with the code `1`, unless the caller gives `--yes`. The commands of `trasker-server` do the same.

```text
Move ENG-2 to the lane OPS.
  All readers of OPS can then read the full history of the task, also old texts.
  The task loses the labels of its old lane.
  If its assignee cannot work in OPS, the task is released.
  For private work, make a new task in OPS, and do not move this one.
Move the task? [y/N]
```

`task move-lane` always reads the task before it asks, also with `--version`:

- If the task is already in the lane, there is no warning and no question.
- Without `--version`, it sends the [version](#expected-version-first) that it read. Thus the server refuses the move if the task changed while the person read the warning.
- With `--version`, it warns and asks also if it cannot find the task. With `--request-id`, the command can be a repeat, and the first one perhaps moved the task to a lane that the caller cannot read.

## Why the command line has this form

- **One spelling.** Short names, such as `trasker take`, are faster to type. But each one is a second name to learn, document and keep correct.
- **Text for agents.** An agent reads text as easily as JSON and with fewer tokens. A human can also see exactly what the agent saw.
- **One page, not all rows.** A long list could fill the context of an agent. The notice makes sure that no caller mistakes one page for the full list.
- **One way to wait.** `question ask` has no flag to wait. A stopped command could then leave the agent without the identifier of its question.
- **Few exit codes.** A loop needs to know only if there is work, and if the server answers.
