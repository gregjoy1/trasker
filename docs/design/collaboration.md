# Collaboration

The rules for comments, questions and artifacts.

## `Comment` [first]

**Definition.** A Markdown message on one task.

**Attributes.** `body`, `author`, `origin`, `created_at`, `edited_at`, and the optional question values below.

**Relationships.** Exactly 1 `Task`, 0..1 parent comment, 0..n replies, 0..n `Artifact`.

**Commands.** `add`, `reply`, `edit`, `redact`. A question has its own commands: `ask`, `reply`, `accept`, `withdraw`, `redact`.

**Constraints**
- Replies have one level. A reply always belongs to a top-level comment. A reply to a reply is not an error: it belongs to the same top-level comment, and has it as its parent. Thus a caller can reply to any comment.
- Only the author can edit a comment, also if a different caller is an admin. The tracker refuses the others with `not_author`. The author also needs `comment` on the current lane of the task.
- An edit replaces the text and sets `edited_at`. The event keeps the old text. The same text changes nothing. An accepted answer cannot be edited, also with the same text. The tracker refuses with `answer_accepted`. After a different reply replaces the answer, the old one is a usual reply again, and its author can edit it.
- A comment does not change its task: the version and `updated_at` stay the same.
- The `origin` of a reply does not depend on the comment above it. An edit keeps the `origin`, so an actor that puts external text into an internal comment does not mark it. It must add a new comment.
- An open or a closed task accepts comments. An [archived lane](flow.md#lane-first) refuses a new comment, a reply and an edit.
- Users cannot delete a comment.
- A mention of an actor, such as `@greg`, publishes `comment.mentioned`, and adds a row to the [attention list](queries.md#attention-list-first) of that actor. It does not give access. An unknown handle is only text. A mention of a task, such as `#EMAIL-12`, makes a relation. See [Mentions in text](text.md#mentions-in-text-first) and [Relation](work.md#relation-first).
- A text gives one `comment.mentioned` for each actor that it mentions, also if the actor is the author or is deactivated. An edit gives one only for an actor that the old text did not mention. If an edit removes a mention and a later one adds it again, the actor gets a new event. An external comment mentions no tasks and no actors.

**Questions.** A top-level comment can be a question to one actor. This lets an agent interview a human.

1. The agent uses `ask` and names the actor. It can attach [artifacts](#artifact-first), such as a prototype.
2. The human finds the question in the list of open questions, and replies.
3. The agent gets an event for the reply. It can reply again in the same thread.
4. The agent or the human marks one reply as the answer. This resolves the thread. The asker can also withdraw the question.

The agent can [wait for the reply](command-line.md#wait-for-a-reply-first), or stop. A later session finds the reply in the [attention list](queries.md#attention-list-first).

- The states are `open` → `answered` or `withdrawn`.
- A `reply` can also mark itself as the answer, in the same transaction. Thus a human can answer with one command.
- The asker or the asked actor can mark the answer. The tracker refuses each other actor with `question_of_others`, also an admin, because only the two sides know if a reply answers the question. The answer can be any reply below the question, also one of a third actor or of the caller itself. The asker or a lane admin can withdraw the question. For each other actor, also the asked one, the error is `access_denied` with the level `admin`.
- The named actor must be active and have `comment` on the task. Otherwise the tracker refuses with `actor_lacks_access`. An actor cannot ask itself.
- The tracker checks the named actor only when someone asks. If an admin deactivates the actor or removes its access later, its open questions stay open. The asker can withdraw them.
- Each actor with `comment` on the task can reply. The reply is a usual comment below the question, so `comment reply` does the same as `question reply`. `comment edit` changes the text of a question.
- A question records the session that asked it. Thus sessions that share one actor can find their own questions.
- It is the **turn** of the asker or the asked actor if the question is open and a different actor wrote last. The question itself counts as the first text of the asker. A reply of a third actor gives the turn to both. An edit changes no turn.
- An open question has no effect on whether a task is ready. The question can be unimportant for the work, and a forgotten question must not hide a task. An agent that cannot continue keeps its hold, or asks the question on a sub-task.
- A closed task accepts a question, as it accepts a comment. The list of open questions shows only questions on open tasks. If a task opens again, its open questions are in the list again. The list also shows who replied last, so an actor can see whose turn it is.

**Correct a wrong answer.** An answered question still accepts replies. The asker or the asked actor can accept a different reply, which replaces the answer.

- The caller must say that it wants to replace the answer. Otherwise the tracker refuses with `question_closed`, also if the reply is the answer already. Thus an agent that accepts a reply does not remove an answer that a human accepted at the same moment. If the caller says it, the reply that is the answer already changes nothing, and an open question gets its first answer.
- The state stays `answered`. A new `question.answered` event contains the old and the new answer.
- The replacement does not add a row to an attention list. If the asker must react, mention it in the new reply.
- Only an open question can be withdrawn. An answered one gives `question_closed`, because work perhaps used its answer.
- A withdrawn question is final. It accepts no replies, no answer, no edit and no second withdrawal. The tracker refuses with `question_closed`, also after `comment reply`. A reply below it is a comment of its own, so its author can still edit it.

## `Artifact` [first]

**Definition.** A stored file or a link that work uses or produces. Examples are a screenshot, a binary, a transcript, a report, an email and a pull request.

**Attributes**

| Attribute | Required | Note |
| --- | --- | --- |
| `title` | yes | |
| `file` or `uri` | exactly one | A stored file, or a link to something in a different system. |
| `file_name`, `media_type`, `size`, `content_hash` | for a file | The hash is the SHA-256 of the content, and identifies it. The caller gives the name and the type, and the tracker does not check them. |
| `usage` | yes | `input` or `output`. |
| `kind` | no | Free text, such as `email`, `pull_request`, `screenshot`, `transcript` or `report`. |
| `origin` | yes | `internal` or `external`. |
| `replaces` | no | The older artifact that this one replaces. |
| `created_by`, `created_at` | yes | The actor that added it, and the time. |

**Relationships.** Exactly 1 parent: a `Task`, a `Comment` or a `Project`.

**Commands.** `add`, `archive`, `restore`, `redact`.

**Constraints**
- A caller uploads a file first, and gets a temporary upload identifier. Only the same actor can use it in a command. The tracker removes unused uploads after one day.
- An upload is for one artifact. A refused command does not use it, so the caller can correct the command and send only that again.
- **Together with a new object.** `create` for a task and `ask` for a question can add artifacts in the same command. The tracker saves the object, its artifacts and all events in one transaction. If it refuses one artifact, it saves nothing.
- The caller sends the files first. If the command then fails, the uploads stay unused, and the tracker removes them.
- In `create`, the right to create the task is sufficient for its artifacts. In `ask`, artifacts need `work` on the lane of the task, as in `add`. A caller with only `comment` can ask, but a question with an artifact gets `access_denied`.
- If the new task or question is external, its artifacts are external too. A caller can also mark only one artifact as external.
- A new object has no older artifacts, so `replaces` is only for `add`.
- A file has a maximum size of 100 MB, which is 104,857,600 bytes. The limit is fixed. A file can be empty.
- The content cannot change. To make a new version, add an artifact that `replaces` the old one.
- The two artifacts belong to the same task, directly or through a comment on it, or to the same project. Thus they always have the same readers. The older one must not be archived.
- A replacement does not change or archive the older artifact. Many artifacts can replace the same one.
- An archived artifact is hidden in lists, but each reader of its parent can still read it.
- The tracker never opens a link. It does not check its form, or that its target exists.
- Users read files through the server, which applies the grants of the parent object.
- The tracker stores files. It never runs or opens them for a user.
- A client must never use `file_name` as a path without a check. A name from outside can point to a different directory.

The database holds the attributes. A separate driver holds the file content. See [Artifact store](storage.md#artifact-store).

## Why the model has this form

- **An answer can be replaced, but a question cannot open again.** Later readers see the correct answer, and the events keep the wrong one. An open question would look unanswered, although work already used the answer.
- **A question has a state.** Without it, an agent cannot find which questions still need an answer.
- **The tracker keeps its own copy of a file.** Agents need a dependable place for their results. A file in a worktree can disappear.
- **Content does not change.** Readers can always see which version a reviewer checked.
