# Walkthrough: an email

One email from its arrival to its reply, and how humans take part. An [end-to-end story](testing.md#end-to-end-stories-first) runs each step.

The Email lane has the statuses Triage (`triage`), Planning (`active`), Execute (`active`), Done (`done`) and Canceled (`canceled`).

| Step | Actor | Command | Main events |
| --- | --- | --- | --- |
| 1 | Mail importer (`submit`) | Creates `EMAIL-12` in Triage, with `external_ref`. Its actor has the origin `external` | `task.created` |
| 2 | Triage agent | Takes the task, moves it to Planning, releases it | `task.taken`, `task.status_changed`, `task.released` |
| 3 | Planning agent | Takes the task. Creates sub-tasks for questions and research | `task.taken`, `task.created` (2) |
| 4 | Planning agent | Asks a human a question on the first sub-task | `question.asked` |
| 5 | Human | Replies | `comment.added`, `question.replied` |
| 6 | Planning agent | Accepts the answer and closes the sub-task | `question.answered`, `task.status_changed` |
| 7 | Research agent | Adds a report as an artifact and closes the last sub-task | `artifact.added`, `task.status_changed`, `task.sub_tasks_closed` |
| 8 | Planning agent | Adds a draft reply. Moves the parent to Execute and releases it | `artifact.added`, `task.status_changed`, `task.released` |
| 9 | Execute agent | Takes the task. Creates `ENG-40` in Engineering with `spawned_from` | `task.taken`, `task.created`, `relation.added` |
| 10 | Execute agent | Sends the reply with its own tools. Closes `EMAIL-12` | `task.status_changed` |

At step 8, the planning agent first checks that no sub-tasks are open. The event `task.sub_tasks_closed` tells it when to check. To let a human check the draft first, the planning agent asks a question and waits for the answer.

## How humans take part

A human uses the same commands as an agent, from the command line or a user interface.

| Activity | How |
| --- | --- |
| See what is important | Open the summary: my [attention list](queries.md#attention-list-first), who holds which task and for how long, and recent changes. |
| Observe | Follow the live events of a lane, a project or one actor. Read the history of a task. |
| Answer questions | List the open questions, reply, and mark the answer. Replace the answer if it was wrong. |
| Give feedback | Comment on a task, or mention an actor. The agent sees the event. |
| Add work | Create a task in any lane and status, or a sub-task below the work of an agent. |
| Change direction | Change the description or priority, move the task, or cancel it. |
| Take work from an agent | Assign the task to a different actor. This needs `admin` on the lane, or a release by the agent. |

The tracker does not interrupt an agent. The agent, or the program that runs it, must follow the events and react.
