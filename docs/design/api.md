# HTTP API

The form of the requests, the replies and the event stream. [Running trasker](running.md#connections) describes the socket and the connections.

## Routes [first]

Each operation has one route. The code makes the routes from the [list of operations](architecture.md#code-structure-first). A read uses `GET`. A write uses `POST`, and its path ends with the name of the operation.

| Form | Example |
| --- | --- |
| `GET /v1/<objects>` | `GET /v1/tasks?lane=SHOP` |
| `GET /v1/<objects>/<id>` | `GET /v1/tasks/ENG-40` |
| `POST /v1/<objects>/<operation>` | `POST /v1/tasks/create`, `POST /v1/tasks/next` |
| `POST /v1/<objects>/<id>/<operation>` | `POST /v1/tasks/ENG-40/set-status` |

- An operation has the same name as in the [command line](command-line.md#form-of-a-command-first), with hyphens.
- Paths are never deeper. To add a comment, use `POST /v1/comments/add` with `"task": "ENG-40"`. To list the comments, use `GET /v1/comments?task=ENG-40`.
- The server refuses an unknown path or a wrong method with `route_unknown`. The message names the correct routes of that object. For an unknown object, it names the objects that exist.

These routes have a different form:

| Route | Function |
| --- | --- |
| `GET /v1/workspace`, `POST /v1/workspace/update` | The name of the [workspace](access.md#workspace-first). A server has only one workspace, so the path names none. |
| `GET /v1/summary`, `GET /v1/search` | The [summary and the search](queries.md). The summary accepts `mentions`, the maximum number of mentions, and `session`. The search needs `text`, and is a [list with pages](queries.md#pages-first). The `type` of a row says which object it is: `task`, `comment`, `question`, `project` or `artifact`. |
| `GET /v1/events/stream` | The [event stream](#event-stream-first) |
| `GET /v1/subscriptions/<id>/events`, `GET /v1/subscriptions/<id>/stream` | The events of a [subscription](events.md#subscription-first) |
| `POST /v1/uploads`, `GET /v1/artifacts/<id>/content` | [Files](#files-first) |
| `GET /v1/server` | The [state of the server](#state-of-the-server-first) |

**Names of objects**

| Place | Accepts |
| --- | --- |
| Path | The `id`. For a task or a lane, also the key. For an actor, also the handle. |
| Query parameter or JSON field | The same, and also the name of a project, label, status or subscription |

- Free names are not permitted in a path, because they can contain `/` and spaces. The command line finds the `id` when a user gives a name.
- The server always reads a value in the form of a UUID as an `id`.
- A handle can also be the name of an operation. Thus `GET /v1/actors/create` reads the actor `create`.
- An old task key operates. The reply contains the current key.

## Versions [first]

The number in the path is the version of the API.

- The number increases only for a change that breaks callers. A new operation, a new optional field, a new field in a reply and a new error code do not increase it. Thus a client must ignore fields that it does not know in a reply.
- A server serves one version. It refuses a different one with `protocol_mismatch`, and the error gives the version of the server.
- Each reply has the header `Trasker-Server-Version`, with the version of the program. If an older server refuses a field of a newer client, the client can explain why.
- The HTTP code answers a request itself if it is not correct HTTP, or if its path is too long. This reply has no body and no header of trasker.

## Requests [first]

- **Token.** Each request has the header `Authorization: Bearer <secret>`. Only `GET /v1/server` does not need it. The server checks the version in the path first, then that a token is present, then the route. Thus an unknown path without a token gets `token_invalid`.
- **Other values.** `session`, `request_id`, `caused_by` and the expected version or holder are fields in the JSON body of a write. A session name can contain any letter, and HTTP headers cannot carry all letters safely.
- **No repeat.** `POST /v1/tokens/create` refuses a `request_id`, because the tracker does not keep the secret for a second reply. A client must not send this command again after a lost reply.
- **Expected holder.** A command that checks the holder has the fields `expected_assignee`, `expected_assignee_session` and `expected_taken_at`, copied from the task. `expected_assignee` is always necessary, and is `null` if the task had no assignee. Otherwise a forgotten field would look like a task without an assignee.
- **Missing fields.** In a change, a missing optional field means "no change", and `null` means "remove". The server refuses `null` for a value that the object always needs, such as a title. In a `create`, a missing optional field gets its default value.
- **Labels of a task.** `create` accepts the list `labels`. `update` accepts `add_labels` and `remove_labels`, so a caller does not replace a label that it did not see. The server refuses a request that adds and removes the same label.
- **Unknown fields.** The server refuses an unknown field or query parameter. Otherwise a misspelled filter returns too many rows.
- **Size.** A JSON body has a maximum of 4 MB. The server refuses a larger one with `too_large`.
- **Default status of a lane.** `POST /v1/lanes/<id>/update` accepts the name or the `id` of a status in `default_status`. For a closed status, the error is `invalid_value`.
- **Statuses.** A `create` has `lane`, `name` and `type`, and can have `color` and `description`. `POST /v1/statuses/reorder` has `lane`, and in `statuses` the names or the `id`s of all statuses in the new [order](flow.md#status-first). For an incomplete order or a repeated status, the error is `invalid_value`.
- **Lists.** A list in a request, such as the values of one filter, has a maximum of 200 values. Otherwise the query becomes too large for the store. The error is also `too_large`.

**Project of a task.** `create` and `update` name the project in `project`. In a reply, `project` has the `id` and the `name`. It is `null` for a task without a project, and also if the caller [cannot read the project](access.md#grant-first).

**Parent.** `create` and `update` name the parent in `parent`. In a reply, `parent` has the form of a task in the list of links. A `set-status` that cancels a task accepts `cancel_sub_tasks`.

**Metadata.** `POST /v1/tasks/<id>/set-metadata` has the new values in `metadata`, and `null` removes a key. The optional `expected` has the values that the task must have before the change, and `null` means that the key must be empty:

```json
{"metadata": {"ci.lock": "worker 2", "ci.result": null}, "expected": {"ci.lock": null}}
```

The event `task.metadata_changed` has the field `metadata`. Its `old` and `new` have only the keys that changed, and `null` for an empty key.

**Grants.** `POST /v1/grants/give` has `actor`, `level`, and exactly one of `lane`, `project` and `"whole_workspace": true`. Without one of them, the server refuses, because a forgotten lane must not give access to everything. In a reply, `scope` is `{"type": "workspace"}`, `{"type": "lane", "id": "...", "key": "ENG"}` or `{"type": "project", "id": "...", "name": "Launch"}`.

**Projects.** `POST /v1/projects/create` has `name`, and can have `description` and `target_at`. `POST /v1/projects/<id>/set-status` has the new `status`: `planned`, `active`, `done` or `canceled`.

**Move to a different lane.** `POST /v1/tasks/<task>/move-lane` has `version` and `lane`, and optionally `status` or `status_type`, and `cancel_sub_tasks`.

**Comments.** `POST /v1/comments/add` has `task` and `body`, and optionally `origin`. `POST /v1/comments/<id>/reply` has `body`, and optionally `origin`. `POST /v1/comments/<id>/edit` has only `body`. The list needs `task`. It contains the comments and their replies in one order, the oldest first. In a reply, `parent` is `{"id": "..."}` for a reply to a comment, and otherwise `null`.

**Questions.** `POST /v1/questions/ask` has `task`, `asked_actor` and `body`, and optionally `origin` and [`artifacts`](#requests-first). `POST /v1/questions/<question>/reply` has `body`, and optionally `origin`. Here `<question>` is the `id` of the question, or the key of a task with exactly one open question to or from the caller. A question is a comment, and its `id` is the `id` of this comment. For a comment that is not a question, these routes give `not_found`.

- `POST /v1/questions/<question>/reply` also takes `accept`, which makes the reply the answer. `POST /v1/questions/<id>/accept` has the `id` of an older reply in `reply`. For a comment that is not a reply to this question, the error is `not_found`. Both take `replace`, which replaces an answer. Without `accept`, a `reply` with `replace` gives `invalid_value`.
- `POST /v1/questions/<id>/withdraw` has no values of its own.
- `GET /v1/questions/<id>` gives the question with all its `replies`, the oldest first.
- `GET /v1/questions` gives the [open questions](queries.md#queries-first) to and from the caller, without the replies. `task` selects one task. `my_turn=true` selects those where it is the turn of the caller. `session` selects those that this session of the caller asked.
- `last_reply` has the `id`, the `author` and the time of the newest reply, or is `null`. `answer` has the `id` of the accepted reply, or is `null`. `is_my_turn` is for the caller.
- A comment has the field `question`. For a question, it has `asked_actor` and `state`, and otherwise it is `null`.
- The full task has the list `open_questions`.

**Artifacts.** `POST /v1/artifacts/add` has exactly one of `task`, `comment` and `project`. It also has `title` and `usage`, and either `uri` or a [file](#files-first). It optionally has `kind`, `origin` and `replaces`, the identifier of the older artifact. The list needs exactly one of the same three parents. With `archived=true`, it also contains the archived artifacts. In a reply, `parent` is `{"type": "task", "id": "...", "key": "ENG-40"}`, `{"type": "comment", "id": "...", "task": {"id": "...", "key": "ENG-40"}}` or `{"type": "project", "id": "...", "name": "Launch"}`. `replaces` is `{"id": "..."}` or `null`.

**Artifacts of a new object.** `POST /v1/tasks/create` and `POST /v1/questions/ask` accept the list `artifacts`. Each one has the fields of `POST /v1/artifacts/add`, without the parent and `replaces`:

```json
{"artifacts": [{"title": "Pull request 7", "usage": "input", "uri": "https://example.com/7"}]}
```

An error names the place of a wrong value, such as `artifacts.0.title`. The first artifact has the number 0. Two artifacts cannot have the same `upload`.

**Summary.** `GET /v1/summary` returns one state of the store. The object `attention` has the groups `questions`, `reserved_tasks`, `reviews` and `mentions`. Next to it are `held_tasks` and `recent_changes`. Each group and each of these two parts is `{"items": [...], "more": null}`. If there are more than 20 rows, `more` has the command that lists all of them. Only `mentions` has no `more`, because older mentions [leave the list](queries.md#attention-list-first). The value `mentions` of the request is from 0 to 200, and 20 without it.

| Rows of | Fields |
| --- | --- |
| `questions` | Those of the list of questions, and the fields of the attention list |
| `reserved_tasks`, `reviews` | Those of the list of tasks, and the fields of the attention list |
| `mentions` | Those of the list of comments, and the fields of the attention list. `waiting_since` is the time of the mention. |
| `held_tasks` | Those of the list of tasks. `taken_at` gives the age of the hold. |
| `recent_changes` | Those of an event, `actor_handle`, and `task` with the `id` and the `key`. `task` is `null` if the object does not belong to exactly one task. |

The fields of the attention list are `reason` (`your_turn`, `reserved_for_you`, `review_assigned_to_you` or `mentioned_you`), `waiting_since` and `command`. With `session`, the summary is [only for this session](queries.md#attention-list-first).

**Origin.** `create`, `ask`, `add` for a comment or an artifact, and `reply` for a comment or a question, accept only the value `external` for `origin`. Without it, the object has the origin of its actor. The artifacts of a new external object are external too.

## Replies [first]

- **Field names** use `snake_case`.
- **Empty values.** Each field is always present. An empty one is `null`, and an empty list is `[]`.
- **A part of a lane.** For a caller with only `submit`, the fields `description`, `default_status` and `archived` of a lane are always `null`.
- **Statuses of a lane.** The reply for a lane has all its statuses by position, also the archived ones. Each one has `id`, `name`, `type`, `position`, `color`, `description` and `archived`. A caller with only `submit` also gets them.
- **Linked objects** have their `id` and their visible name, such as `"lane": {"id": "...", "key": "ENG"}`. A linked status also has its `type`, because all rules use it. In an event they have only the `id`, because of the [access rules](access.md#grant-first).
- **Position.** The reply to each `GET` of JSON has the header `Trasker-Position`, except `GET /v1/server`, which does not read the store. It gives the [position](#positions) at which the server read the data. A user interface loads its data, then starts a stream from that position. Thus it misses no event between the two.

**Times.** A reply gives each time in UTC, such as `2026-12-31T16:00:00.000Z`. A client shows it in the time zone of its user. A request can use any offset, such as `2026-12-31T17:00:00+01:00`, and the server changes it to UTC. The server refuses a time without an offset, because it cannot know the time zone. It also refuses a time with the name of a zone, such as `[Europe/Paris]`, because the name can contradict the offset.

**Reply to a write.** The reply contains the object in its current state, in the same form as its `GET`. Thus an agent does not need a second request. There are eight exceptions:

| Case | Reply |
| --- | --- |
| The caller can create a task but not read it | Only the key |
| The command adds or removes a relation | The first page of the links of the task. A relation has no `GET` of its own. If the caller cannot read the task, it gets the links of the other one. |
| `create`, `update`, `archive` or `restore` of a status | The status, with the fields that it has in its lane, and `lane`. A status has no `GET` of its own. |
| `add`, `reply` or `edit` of a comment | The comment, in the form of its list. A comment has no `GET` of its own. |
| `reorder` of the statuses | The lane |
| The write made the object unreadable to the caller, such as a move to a different lane | Only the key or the `id` |
| `POST /v1/tokens/create` | The token, and also its `secret`. No other reply has this field. |
| A repeat with a known `request_id` | The object as it is now, with `"repeated": true`. No other reply has this field. |

A repeat shows only what the caller can see now. If the caller can no longer read the task but has `submit` in its lane, it gets only the key. If it can no longer see the lane of the task, or a different object, it gets `not_found` with the `id` of that object. Otherwise the current key could name a hidden lane, after another actor moved the task. The first command still succeeded.

The same rules apply to a `create` with the [`external_ref`](events.md#rules-for-all-changes) of a task that exists. It is not a repeat, so its reply has no `repeated`.

**Reply to `next`.** The reply contains the task in the field `task`. With nothing to take, it is a success with `"task": null`. `lane` limits the command to one or more lanes, and each of them needs `work`. Without it, `next` looks in all lanes where the caller has `work`. `next` also accepts some [filters of the task list](#lists-first).

**An actor without grants.** Each reply of an operation to an actor that has no grants has the header `Trasker-Grants: none`, also a refusal. A reply that comes before the operation starts, such as `route_unknown` or a format mistake, does not have it, because the server did not read the store. Otherwise an empty list looks like a fault. The client prints this as a [notice](command-line.md#output-first).

## Lists [first]

```text
GET /v1/tasks?lane=SHOP&lane=ENG&status_type=todo&limit=50&after=<cursor>

{"items": [...], "next_cursor": "..."}
```

- A task must match all filters.
- `GET /v1/tasks` returns only open tasks. `closed=true` adds the closed ones. With `status` or `status_type`, the list has exactly the tasks with these statuses, also closed ones.
- A lane in the filter needs `read`, and the server refuses it like a lane in a command. Otherwise a hidden lane would look like one without tasks. Without a lane, the list has the tasks of all lanes that the caller can read.
- A repeated filter means "one of these". `label` is different: a repeated one means that the task has all of these labels. A repeated `without_label` means that it has none of them.

`GET /v1/tasks` has these filters. [Queries](queries.md#queries-first) gives their rules.

| Parameters | Value | Also in `next` |
| --- | --- | --- |
| `lane` | A key or an `id` | Yes |
| `status`, `label`, `without_label` | A name or an `id` | Yes |
| `status_type` | A type | Yes |
| `parent`, `below` | A task. `parent` selects its direct sub-tasks, and `below` the tasks at all levels below it. | Yes |
| `metadata` | A key and a text, such as `ci.version=1.10` | Yes |
| `metadata_json` | A key and a value in JSON, such as `github.pr_number=123` | Yes |
| `project` | The name of a project, in any case, or its `id` | No |
| `assignee` | The actor that holds the task, or for which it is reserved | No |
| `assignee_session` | The session of the hold | No |
| `held`, `ready`, `blocked`, `waits_for_review` | `true` or `false`. Without the parameter, the value has no effect. `ready` is for the caller. | No |
| `priority` | A priority | No |
| `created_after`, `created_before`, `updated_after`, `updated_before`, `due_after`, `due_before` | A time. The limit is not a part of the range. | No |

- In the JSON body of `next`, a filter with many values is a list of texts, such as `"metadata": ["ci.version=1.10"]`.
- `sort` selects the [order](queries.md#order-first): `priority`, `created_at`, `updated_at` or `due_at`. `reverse=true` reverses it.
- `GET /v1/actors` returns all actors. In each reply, the `origin` and the `state` of an actor are `null` if the caller [cannot read them](access.md#grant-first).
- `GET /v1/grants` returns the grants of the caller and those in the scopes that it administers, by the handle of the actor. It has no revoked grants.
- `GET /v1/lanes` returns the lanes that the caller can see, by key. `archived=true` adds the archived lanes.
- `GET /v1/labels` returns the labels that the caller can read. `lane` selects the labels that tasks of that lane can have: those of the lane and those of the workspace. `name` selects one name, in any case. `archived=true` adds the archived labels.
- `GET /v1/projects` returns the projects that the caller can read. `name` selects one name, in any case. `archived=true` adds the archived projects. A row has `has_description`, and not the description.
- `GET /v1/events` accepts the [event filters](events.md#filters-first), a [position](#positions), and `newest_first=true`.
- `GET /v1/relations?task=ENG-40` gives the direct links of one task. Each row has the `type` from the side of that task, such as `blocked_by` or `sub_task_of`, and the other task. The oldest link is first. A sub-task has the place of its creation in the order, also if it got its parent later. Links to hidden tasks come last, in the order of their keys, so that neither the order nor a cursor shows when someone made them. For a hidden task, all fields except `key` and `is_open` are `null`. The types `mentions` and `mentioned_by` are only in this list, and never have a hidden task: the list leaves out the full row.
- A row of a task list has `has_description`, and not the description.
- A row and a full task have the [calculated values](work.md#task-first) `is_ready`, `is_blocked` and `waits_for_review`. `is_ready` is for the caller.
- `next_cursor` is `null` on the last page. The cursor contains the sort values of the last row, and a hash of the filters and the order. [Pages](queries.md#pages-first) gives the rules.

## Errors [first]

```json
{"error": {"class": "conflict", "code": "task_held", "message": "...", "details": {}}}
```

Each [class](errors.md#classes-first) has one HTTP status. If the server finds many format mistakes, `details` lists all of them.

| Class | HTTP status |
| --- | --- |
| `invalid` | 400 |
| `unauthenticated` | 401 |
| `denied` | 403 |
| `not_found` | 404 |
| `conflict` | 409 |
| `refused` | 422 |
| `internal` | 500 |
| `unavailable` | 503 |

## Event stream [first]

The stream uses [Server-Sent Events](https://html.spec.whatwg.org/multipage/server-sent-events.html). The command [`event follow`](command-line.md#follow-events-first) prints it as one line of JSON for each event, so scripts do not read this format.

### Form of an event

An event has the same form in a list and in a stream:

```json
{"format_version": 1, "number": 4207, "id": "...", "occurred_at": "2026-12-31T16:00:00.000Z",
 "actor": {"id": "..."}, "session": "worker 1", "token": {"id": "..."}, "token_kind": "agent",
 "type": "task.created", "subject": {"id": "..."}, "lanes": [{"id": "..."}],
 "changes": {"title": {"old": null, "new": "Fix login"}, "lane": {"old": null, "new": {"id": "..."}}},
 "caused_by": null, "request_id": null}
```

`changes` has the fields of the object under their names in its own reply. `format_version` is the version of this form, and not of the stored one.

If the caller [cannot read a lane](access.md#grant-first) of an event, `{"hidden": true}` is in the place of the value. Thus a program can tell a hidden value from an empty one, which is `null`. Only these values can be hidden: a lane in `lanes`, and `lane` and `key` in the `changes` of a task event. A [hidden project](access.md#grant-first) of a task is `null`. `lanes` keeps its length and its order. For example, this is a move from a hidden lane:

```json
{"type": "task.lane_changed", "lanes": [{"hidden": true}, {"id": "..."}],
 "changes": {"lane": {"old": {"hidden": true}, "new": {"id": "..."}},
             "key": {"old": {"hidden": true}, "new": "OPS-1"}}}
```

### Positions

A position is `<history identifier>:<event number>`. The server refuses a position from a different history with `history_changed`.

| Route | Without a position | Who keeps the position |
| --- | --- | --- |
| `GET /v1/events` | Starts at the oldest event | The client |
| `GET /v1/events/stream` | Starts now | The client |
| The two subscription routes | Start after the saved position | The server |

- `position` is a query parameter. The events after it come first, and then the stream sends new events immediately.
- The stream also accepts the standard header `Last-Event-ID`, which replaces `position`.
- The two subscription routes refuse both. Only the commands of the [subscription](events.md#subscription-first) move its position.
- The first two routes accept the [event filters](events.md#filters-first) as query parameters, such as `type=task&type=comment.added`. A subscription has its own filter.

### Which stream to use

| Client | Use |
| --- | --- |
| A user interface | `GET /v1/events/stream`, one for each client. Many clients can do this at the same time. |
| A program that must handle each event, also after a restart | Its own subscription |

A program with many workers follows its subscription in one process. The workers get their work with `next`.

### Messages

```text
id: 0197...:4207
data: {"number": 4207, "type": "task.status_changed", ...}

: still here

event: end
data: {"error": {"class": "unavailable", "code": "server_not_ready", ...}}
```

| Message | Rule |
| --- | --- |
| Event | It has an `id` and one line of JSON. It has no SSE event name, because the JSON contains the type. |
| Sign of life | The server sends a comment line after 15 seconds without a message. |
| End | The server sends it before it closes a stream itself, for example after a revoked token. It contains an [error](#errors-first). |

- If a stream stops without an end message, the connection was lost. The client connects again from its last position.
- If a client accepts no data for 30 seconds, the server closes the stream. The client loses nothing, because it can connect again.

## Files [first]

1. `POST /v1/uploads` sends the file as the body. The reply gives the `id` of the upload, its `size` in bytes and its `content_hash`.
2. `POST /v1/artifacts/add` gives the `id` as `upload`, and the same `content_hash`. It also has the `file_name` and the `media_type`. An artifact of a new task or a new question does the same.
3. `GET /v1/artifacts/<id>/content` returns the file. For a link, it gives `invalid_value`.

**Uploads**

- Each valid token can send a file. The access is checked in the second step, because the first one does not name a parent.
- The server refuses a file above the limit with `too_large`. If the request gives its size, the server refuses it before it reads the file. If not, the error has no actual size.
- An upload of a different actor, one with a different hash and one that an artifact uses already all look missing: `not_found`, with the object `upload`.
- The `upload`, also one in `artifacts`, is not a part of the content that a [`request_id`](events.md#rules-for-all-changes) protects, but the `content_hash` is. Thus a client that lost all replies can send the same files again, and then repeat the command with each new `upload`. If the first command succeeded, the repeat adds nothing, and the new uploads stay unused.
- If the store fails while it saves the artifacts, their uploads can be gone. The client then sends the files again.

**Downloads.** A download needs the same access as `artifact show`. A client must compare the number of bytes with `Content-Length`, because a connection can stop in the middle.

The server marks each file as a download (`Content-Disposition: attachment`) and tells the browser not to guess its type (`X-Content-Type-Options: nosniff`). Thus a later web UI never runs an HTML page that someone uploaded. The name in `Content-Disposition` is only the last part of `file_name`, and has the form `filename*=UTF-8''<name>`, with each special character as `%` and its code. If a header cannot carry the media type, the server sends `application/octet-stream`.

## State of the server [first]

`GET /v1/server` needs no token. It returns the version of the program, the version of the API, and whether the server is ready. It answers also while the server upgrades the store. It does not return the name of the workspace, which needs a token.

No route stops the server. The command line has no command for this route, because its errors already say if the server does not answer or has a different version.

## Why the API has this form

- **Operations, not usual REST.** `PATCH` with a new status looks like an edit of a field. But a status, a lane, an assignee and metadata each have their own rules, access and events. A separate route for each operation keeps them apart. It also permits one rule for all routes. The cost is that a caller cannot guess `PATCH /v1/tasks/ENG-40`.
- **One status for each class.** The class already tells the caller what to do. The code gives the exact reason.
- **No stored replies.** A repeat returns the current state, because an old reply can be wrong now.
- **Server-Sent Events.** The standard defines a position and a new connection. With lines of JSON, each client must define them itself. The `EventSource` of a browser cannot send the token, but a later web UI can use `fetch`.
- **No OpenAPI file yet.** The code can make one from the list of operations when someone needs it.
