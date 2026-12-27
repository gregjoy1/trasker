# Errors

What a caller gets when a command fails, and what it must do next.

## Contents of an error [first]

| Part | Contents |
| --- | --- |
| `class` | One of the fixed groups below. It tells the caller if a repeat can help. |
| `code` | The exact reason, such as `task_held` |
| `message` | Plain text that says what happened and what to do next |
| `details` | Facts for programs, such as the current version or the holder |

- For a wrong format, `details.mistakes` lists each field with its `problem`. For a size, it also gives the `limit` and the `actual` size. The code is `too_large` only if each mistake is a size, and otherwise `invalid_value`.
- A code never changes its meaning, but new codes can come. A client that does not know a code uses the class.
- The [HTTP API](api.md#errors-first) gives each class one HTTP status.
- A rule gets its own code only if the caller must act differently. Thus all size limits share one code, and `details` gives the field and the limit.

## Classes [first]

| Class | Meaning | What the caller does | [Exit code](command-line.md#output-first) |
| --- | --- | --- | --- |
| `invalid` | The command is wrong | Correct it. Never repeat it unchanged. | `2` |
| `unauthenticated` | The token is not accepted | Stop, and tell a human | `1` |
| `denied` | The caller can see the object, but its level is too low | Stop, and ask an admin | `1` |
| `not_found` | The object does not exist, or the caller cannot read it | Check the name | `1` |
| `conflict` | Another caller changed something first | Read the current state, then decide again | `1` |
| `refused` | A rule stops the command | Do what the message says first | `1` |
| `unavailable` | No usable answer from the server | See the message. Most causes permit the same command later. | `4` |
| `internal` | A fault in trasker | Report it. Do not repeat the command in a loop. | `1` |

## Codes from the server [first]

| Class | Code | Cause | Next step in the message |
| --- | --- | --- | --- |
| `invalid` | `invalid_value` | A bad format, a missing or unknown field, or a page size outside the limits | Correct the field. The error gives the permitted values. |
| | `too_large` | A text, a list or a file above its limit | Shorten it, or use an artifact for a long text. The error gives the limit and the actual size. |
| | `route_unknown` | An unknown path, or a wrong method | Use a route that the message names |
| | `cursor_mismatch` | A cursor with other filters or another order | Start the list again |
| | `request_id_reused` | The same `request_id` with different content | Use a new `request_id` |
| | `question_ambiguous` | A `reply` names a question with a task key, but the task has no open question to or from the caller, or more than one | Give the identifier of the question. The error lists the open questions. |
| `unauthenticated` | `token_invalid` | A missing, unknown, expired or revoked token, or a deactivated actor | Tell a human |
| `denied` | `access_denied` | The level is too low | Ask an admin. The error gives the necessary level and scope, with the key of a lane or the name of a project. |
| `not_found` | `not_found` | Any object or name, such as an unknown label. For a task, a label of a different lane is also unknown. | Check the name. The error gives the type of the object. |
| `conflict` | `version_conflict` | The task has a newer version | Read the task again |
| | `task_held` | An actor holds the task | Use `task next` |
| | `task_reserved` | The task is assigned to a different actor | Use `task next` |
| | `holder_changed` | `release`, `assign` or a `set_status` that also releases expected a different holder | Read the task again |
| | `metadata_changed` | The condition of a metadata write is false | Read the task again. The error gives the keys, but not their values. |
| | `subscription_in_use` | A stream of the subscription is open | Stop the other consumer first |
| | `history_changed` | The store was restored | Read the state again, and select a new position |
| `refused` | `task_closed` | `take` or `assign` on a closed task | Use `task next` |
| | `sub_tasks_open` | A parent becomes `done`, or is canceled without its open sub-tasks | Close the sub-tasks first. A command that cancels the parent can also cancel them |
| | `parent_closed` | An open sub-task below a closed parent | Reopen the parent first |
| | `already_in_lane` | `move_lane` to the lane that the task has, with a different status | Use `set_status` |
| | `loop` | A loop of parents or of `blocks` relations | Remove a link |
| | `relation_to_self` | Both sides of a relation are the same task | Select a different task |
| | `relation_reversed` | The two tasks have a relation of this type in the other direction. For `blocks`, this is a `loop`. | Remove it first, if it is wrong |
| | `name_taken` | A name, key or handle that is not available | Select a different one |
| | `archived` | New data on an archived object | Restore the object, or use a different one |
| | `in_use` | An archive of a lane or status with open tasks | Move the tasks first |
| | `last_one` | A command that would leave no [usable workspace admin](access.md#actor-first). Also the removal of a necessary status or the default status. | Add or select another one first. For a token, make a new one first. |
| | `actor_lacks_access` | A new assignee or an asked actor without the necessary access, or a deactivated one | Select a different actor |
| | `not_author` | An edit of the comment of a different actor. No level permits it, so the class is not `denied`. | Add a reply |
| | `question_closed` | A new answer without `--replace`, or a withdrawal, on an answered question. Any change to a withdrawn question. | Read the answer. To correct it, use `--replace`. If the question is withdrawn, ask a new one. |
| | `question_of_others` | An actor accepts a reply to a question that it did not ask, and that does not ask it. No level permits it. | Add a reply without `--accept` |
| | `question_to_self` | An actor asks itself | Ask a different actor |
| | `answer_accepted` | An edit of an accepted answer | Reply again, and replace the answer |
| | `metadata_full` | More than 100 metadata keys | Remove a key |
| | `subscription_stopped` | A read of a stopped subscription | Use `start` first |
| | `protocol_mismatch` | The client uses a different version of the API | Use the same version of both programs, and restart the server. The error gives the version of the server. |
| `unavailable` | `server_not_ready` | The server starts or stops, or too many commands wait | Repeat later |
| | `storage_failed` | The disk is full, a write failed, or the snapshot directory is missing | Tell a human. Repeat after the correction. |
| `internal` | `internal_error` | A fault in trasker | Report it, with the identifier from the server log |

## Codes from the command line [first]

The command line finds these itself. They have the same form. For a [wrong argument](command-line.md#form-of-a-command-first), it uses the code `invalid_value` of the server. For a file above the limit, it uses `too_large`, and sends nothing. If `trasker init` finds an archived lane, it uses `archived`.

| Class | Code | Cause |
| --- | --- | --- |
| `invalid` | `config_invalid` | The client configuration is missing or wrong |
| | `output_exists` | `artifact download` to a path that exists |
| | `workspace_not_selected` | Nothing selects a workspace |
| | `saved_token_unknown` | `--as` names no saved token |
| | `saved_token_exists` | `token create --save` with a name that is in use, without `--replace` |
| | `identity_not_selected` | `listener run` without `--as`, `TRASKER_AS` or `TRASKER_TOKEN` |
| | `token_required` | The connection was replaced without `TRASKER_TOKEN` |
| | `version_required` | A change to a title or a description without `--version`, or a change to a task with `--request-id` and without `--version` |
| | `holder_required` | A release or an assignment with `--request-id` and without the [expected holder](command-line.md#expected-holder-first). Also a release without it, if a different session holds the task. |
| | `session_required` | `--mine` without a session name |
| `refused` | `secret_not_saved` | `token create --save` could not save the secret after the server made the token. The message gives the token to revoke. |
| | `confirmation_required` | No terminal, and no `--yes` or a different necessary flag. Also a person who does not agree. |
| `unavailable` | `server_unreachable` | No server answers |
| | `connection_blocked` | A sandbox or a file permission blocks the socket |
| | `outcome_unknown` | The reply was lost, and the repeat gave no result. For `token create`, there is no repeat: list the tokens, and revoke one that is not wanted. See [Lost replies](command-line.md#lost-replies-first). |

## Order of the checks [first]

1. **Format.** The server checks the sizes, characters and fields first, and reports all these mistakes together. These checks do not read the store, so they show nothing hidden.
2. **Repeat.** The server looks for the `request_id` of the actor. A [repeat](events.md#rules-for-all-changes) skips the other checks, because it changes nothing. Its reply shows only what the caller can see now.
3. **Access.** The server checks it before all rules except one. An [archived lane](flow.md#lane-first) refuses a change directly after the access to it, because no newer version or holder would help. In `task create`, this check comes after the search for the `external_ref`.
4. **Expected values.** The server checks the version, and then the holder.
5. **Rules.** One of them needs `admin` to release or assign the task of a different actor, and gives `access_denied`. It comes after the expected holder, so that a late command learns that the holder changed. The server reports only the first failure of access, expected values and rules.

**A command that changes nothing succeeds.** For example, the caller adds a label that the task has, or removes a relation that does not exist. The reply shows the current state. There is no event and no new version. All checks still apply, so an old version is still a conflict.

`task next` with nothing to take is a usual result, not an error. It has the exit code `3`.

## Hidden objects [first]

If the caller cannot read an object, the error is identical to the error for a missing object: the same code, message and details. The message says "does not exist, or you cannot read it". `access_denied` appears only for an object that the caller can already see.

Some rules use objects that the caller cannot read. The rule must still operate, so the error shows as little as possible:

| Rule | What the error shows |
| --- | --- |
| A project name in use | The name is not available. It does not say who uses it. |
| A loop | A loop would exist. It names only the tasks that the caller can read. |
| The `external_ref` of a new task in use | [What the caller can see](api.md#replies-first) of the existing task: the task, only its key, or `not_found` with its `id`. |
| Open sub-tasks | The keys of the direct sub-tasks, which [access rule 3](access.md#grant-first) permits. For hidden tasks at deeper levels, only their number. The same applies if the caller wants to cancel a hidden sub-task, which needs `work`. For a sub-task that it can read, it gets `access_denied`. |

## Text of a message [first]

An agent follows a message exactly, so a message never suggests a way around a limit.

- `access_denied` never suggests a different token.
- `task_held` never suggests `release`. It gives the holder and the age of the hold.
- `version_conflict` never says "repeat with the new version". It says to read the task again.
- A message never contains text from a task, a comment or an artifact, because the text can come from [outside](external-content.md). It uses keys and identifiers.

`version_conflict` lists the changes after the expected version: the fields, the actor and the time, but not the new text. It leaves out a change that the caller cannot see, such as a [hidden project](access.md#grant-first). The list can then be empty.

```text
version_conflict: ENG-2 changed after version 4183. The current version is 4207.
  description, by greg, 2 minutes ago
Read the task again before you change it: trasker task show ENG-2
```

If the task never had the expected version, the message says so and lists no changes.

## Why errors have this form

- **A class, not a "can retry" mark.** Yes or no is not sufficient. After a conflict, a repeat is possible, but only after the caller reads the new state.
- **`not_found` for hidden objects.** An answer such as "denied" shows that the object exists.
- **Success without a change.** The caller wanted that state, and it exists. With an error, an agent would try to correct something that is not wrong.
