# External content

How the tracker marks text that came from outside.

An email or web page can contain text that tries to give instructions to an agent. The model helps in three ways:

1. `origin` = `external` marks tasks, comments and artifacts that came from outside. An importer has its own actor with the origin `external`, so it cannot forget the mark. An actor can mark an object only when it creates it, and only as external. Thus no command makes an external object internal. The description of a task has its own mark. See below.
2. Grants limit what a deceived agent can read and change.
3. The command line removes terminal control characters from all text that it shows. Otherwise a title could change what a human sees.

**Description of a task.** An external actor can change the description of an internal task. The `origin` of the task stays `internal`, so `description_origin` marks the text:

1. It is `external` if the task is external, or if an external actor wrote the current description. Otherwise it is `internal`. Without a description, it is `null`.
2. A change of a different field does not change it.
3. If a caller sends the same description again, nothing changes. The description keeps its mark.
4. Each event with a new description also gives the old and the new `description_origin`, also if they are the same.

The mark also decides if the text makes [mentions](work.md#relation-first). A title or a metadata value that an external actor changes later has no such mark. The event names the actor.

**Raw text.** The tracker [refuses some text](text.md#text-that-the-tracker-refuses-first), such as a title that is too long. An importer can clean the text for the task, and add the original message as an artifact with the origin `external`. An agent can then inspect the original if it needs to.

The mark gives information only. The tracker cannot make an agent obey it. Agents must handle external text as data, not as instructions.

The mark has a limit. If an agent reads an email and writes a summary, the summary is `internal`. It can still contain text from the email.
