# Queries and search

What a caller can list, filter, sort and search.

## Queries [first]

A caller can list tasks with these filters, and can combine them:

| Filter | Selects |
| --- | --- |
| Lane, project | Tasks in one or more of them |
| Status, status type | Tasks in one or more of them |
| Parent | Direct sub-tasks of a task, or all levels below it |
| Label | Tasks that have all the given labels, or have none of the given labels |
| Holder | Tasks held by or assigned to one actor or session, or tasks that someone or no one holds |
| Priority, `created_at`, `updated_at`, `due_at` | Tasks in a range |
| Metadata | Tasks with the exact value of a key |
| Calculated value | Ready, blocked, or waits for review |

- **Access.** The result contains only tasks that the caller can read. If a filter names a hidden object, the caller gets the error of a missing one.
- **Closed tasks.** Without a filter for the status or the type, the list has only open tasks, and the caller can add the closed ones. A filter for the status or the type selects exactly what it names. Thus `status_type=done` gives the tasks that are done, and the caller does not also ask for closed tasks.
- **Names in many lanes.** A status or a label name selects the statuses or labels with this name in all lanes that the caller can read. An archived status or label operates too, because old tasks keep it. A name that no lane has is an error, because an empty list would hide a misspelled name.
- **All levels below.** The filter follows a parent link only if the caller can read one of its two tasks. Otherwise the result would show that two hidden tasks are linked.
- **Ranges.** A range does not include its limits. A task without a due date is in no range of due dates. For the priority, the caller names each value.
- **Metadata.** Two values for one key select the tasks with one of them. Two keys select the tasks that match both.
- **`next`.** It accepts the filters for the status, the type, the label, the parent and the metadata, with the same meaning. A closed task is never free, so `next` finds nothing with a closed status.
- **Example.** An agent asks for ready sub-tasks of one parent that have the label `ready-for-agent`. The `next` command does this and takes the best task in one step.
- **Other lists.** A caller can list all direct links of a task: its parent, sub-tasks, relations and mentions. A caller can also list its comments, its artifacts, and the open questions to or from an actor. A filter selects only the questions where it is the [turn](collaboration.md#comment-first) of that actor.
- **Open questions.** The list has only questions to or from the caller, on open tasks that it can read. Filters select one task, one session of the asker, or the turn of the caller.
- **Summary.** One query returns the [attention list](#attention-list-first) of the caller, the held tasks with their age, and the recent changes. Each part, and each group of the attention list, has a maximum of 20 rows. If there are more, it names the command that lists them. Mentions have a different limit. A workspace admin also sees a warning about a [failed snapshot](storage.md#snapshots-and-restore-first) or an [incomplete redaction](events.md#an-incomplete-redaction-first).

## Attention list [first]

The attention list shows what waits for the caller. It is the same for humans and agents. Each row gives the reason, and the command that resolves it. The groups have this order:

| Group | A row leaves when | Order |
| --- | --- | --- |
| Open questions where it is the turn of the caller | The caller replies, or the question or its task closes | Longest wait first |
| Ready tasks that are reserved for the caller | The caller takes the task, or it is no longer ready or reserved | Longest wait first |
| Tasks in `review` that are assigned to the caller and not held | The caller takes the task, or its status or assignee changes | Longest wait first |
| Mentions of the caller | The caller does something on the task, or newer mentions replace the row | Newest first |

The tracker calculates the list for each request. It stores no list and no "seen" mark.

**Start of the wait**

| Group | The wait starts |
| --- | --- |
| Questions | When a different actor wrote first after the last text of the caller. Thus a second reply does not make the wait shorter. |
| Reserved tasks | At the last event that made the task reserved or ready: an assignment, a new status type, or the end of the last blocker or open sub-task |
| Tasks in `review` | At the last assignment or new status type |

Other changes, such as a new priority or a different status of the same type, do not change the wait. If two waits are equal, the older object is first.

**Commands.** The command for a question is `question reply` for the asked actor. For the asker it is `question accept` with the last reply. If this reply is not the answer, the asker replies again. For a task, the command is `task take`. For a mention it is `comment reply`. A withdrawn question accepts no reply, so for a mention in it or below it, the command is `comment add`.

**Mentions**

1. Any event that the actor causes after the mention removes the row. The event can be on the task, its comments or its artifacts. Examples are a reply, a new status and a new label. A relation of the task that the actor adds or removes counts too, whichever of the two tasks the command names. A `mentions` relation does not count. Otherwise a text on a different task, such as `#ENG-12`, would remove the row. An event of a sub-task is on a different task, so it does not count.
2. Reading does not remove the row, because the tracker does not record reads.
3. A task has only one row, for its newest mention. Thus one event removes all earlier mentions on that task.
4. The list keeps the 20 newest rows. Older rows leave the list. The caller can [change this number](running.md#client-configuration), from 0 to 200. The mentions stay on their tasks and in the events.
5. An actor that mentions itself gets no row. [External text](collaboration.md#comment-first) mentions no one.
6. The row stays if the task closes, or if its author removes the mention from the text. It shows the text of the comment now. Its place is the time of the mention, because an edit can add one to an old comment.
7. The row disappears while the caller cannot write a comment on the task: it needs `comment`, and the lane must not be [archived](flow.md#lane-first). Otherwise the command of the row would fail, and nothing could remove the row. The row comes back after a new grant or a restore.

**Questions that the caller cannot answer.** A question also needs `comment` on its task, for the asker and for the asked actor. Without it, the row disappears in the same way, and comes back with a new grant. The question stays open, and it stays in the list of open questions while the caller can read the task.

**Sessions.** The list belongs to the actor, so a new session finds the work of one that stopped. A caller can limit the summary to its own session. This hides the questions that other sessions of the caller asked. Of the held tasks, only those of this session stay. The questions to the actor, and the tasks that are assigned to it, stay too, because they wait for each of its sessions. If any session of an actor does something on a task, the mention goes for all of them. To reach one session, use a question.

## Order [first]

A caller can select the order of a task list, and can reverse it:

| Order | First |
| --- | --- |
| Priority (default) | The highest priority, and then the oldest task |
| `created_at` | The oldest task |
| `updated_at` | The last changed task |
| `due_at` | The earliest date. Tasks without a date are last, also in the reversed order. |

If two tasks are equal, the older one is first. If they have the same age, the `id` decides. The reversed order changes only the direction of the value in the table. Thus the reversed priority starts with the lowest priority, and in each priority the oldest task is still first.

The other lists have a fixed order. Equal rows also use the `id`.

| List | Order |
| --- | --- |
| Comments, replies, open questions, artifacts | Oldest first |
| Relations | Oldest first. Those to tasks that the caller cannot read are last, by key. |
| Events | By number, oldest first. A caller can ask for the newest first. |
| Lanes | By key |
| Actors | By handle |
| Labels, projects | By name |
| Statuses | By position |
| Snapshots | Newest first |
| Search results | Best match first |

In the summary, the held tasks with the longest hold are first, and the newest changes are first. The [attention list](#attention-list-first) has its own order.

## Pages [first]

Each list and each search returns one page. The rules are the same for all of them.

1. A page has 50 rows, unless the caller asks for a different number from 1 to 200. The server refuses other numbers. The limits are fixed.
2. If there are more rows, the reply contains a cursor. The caller sends it to get the next page. A caller must not read or change the content of a cursor.
3. The reply does not give the total number of rows.
4. A cursor belongs to one list, with its filters and order. The server refuses it for a different one. The order of repeated values and the case of a name have no effect.
5. A cursor does not expire, and the server does not store it. The server checks access again for each page.

**Changes between two pages.** Rows that appear or disappear do not move the other rows. But if the sort value of a row changes, the row can appear two times or not at all. For example, someone changes the priority of a task. In a search, this occurs only if someone edits the title or the text of the object. A program that must not miss a change follows the [events](events.md#subscription-first).

## Contents of a row [first]

A row of a task list contains the short fields of the task, its labels, its project, its holder and its calculated values. The project is empty if the caller cannot read it. It does not contain the description or the metadata. It shows only if the task has a description. To get the full task, read that one task.

The full task contains its open questions with their text, and the number of its comments and artifacts, but not their contents. It has the open questions of all actors, also if the task is closed, but not the replies. A caller lists them separately. The number of comments includes the replies and the questions. The number of artifacts includes those of the comments, but not the archived ones. The list of the artifacts of a task has the same rule. No count includes an object that the caller cannot read.

## Search [first]

Text search finds these objects by their words:

| Object | Its title | Its other text |
| --- | --- | --- |
| Task | `title` | `description` |
| Comment, reply, question | None | `body` |
| Project | `name` | `description` |
| Artifact | `title` | None |

It does not include the content of files or the `uri` of an artifact. Metadata has its own exact search. See [Task metadata](work.md#task-first). Results contain only objects that the caller can read.

- **Words.** An object matches if it has all words of the caller, in any order, in its title and its other text together. The search ignores the case and accents, and finds only full words. Thus `shoe` does not find `shoes`.
- **Any text is a valid search.** A sign has no function, also not a quote or `*`. If a sign is in a word, such as in `git.branch`, its parts must follow each other in the text. The search ignores a sign that stands alone. A text without any letter or digit finds nothing.
- **Best match.** The objects with all words in the title are first. Then the newest object is first.
- **Hidden objects have no effect.** The order does not use how often a word is in the store. Otherwise a caller could find out if a hidden object contains a word.
- **Old work.** The results include closed tasks, archived objects and the contents of archived lanes. A row shows if a project or an artifact is archived.
- **A row** gives the type of the object and its names, but not its full text. It has an excerpt of a maximum of 200 characters from the other text, and the `origin`. This is `external` if the object or its description [came from outside](external-content.md).

## Why lists have this form

- **A cursor, not a page number.** If a task closes between two pages, a page number skips a different task, and the caller does not see the loss.
- **No total.** The server must find all matching rows to count them. It can add a total later, but it cannot easily remove one.
- **Only mentions leave the list without an action.** Someone waits for a reply or a review, so those rows stay. A mention does not always need a reaction.
- **Short rows.** A description can have 64 KB. One page of full tasks could fill the context of an agent.
