# External content

How the tracker marks text that came from outside.

An email or web page can contain text that tries to give instructions to an agent. The model helps in three ways:

1. `origin` = `external` marks tasks, comments and artifacts that came from outside. An importer has its own actor with the origin `external`, so it cannot forget the mark. An actor can mark an object only when it creates it, and only as external. Thus no command makes an external object internal.
2. Grants limit what a deceived agent can read and change.
3. The command line removes terminal control characters from all text that it shows. Otherwise a title could change what a human sees.

**Raw text.** The tracker [refuses some text](text.md#text-that-the-tracker-refuses-first), such as a title that is too long. An importer can clean the text for the task, and add the original message as an artifact with the origin `external`. An agent can then inspect the original if it needs to.

The mark gives information only. The tracker cannot make an agent obey it. Agents must handle external text as data, not as instructions.

The mark has a limit. If an agent reads an email and writes a summary, the summary is `internal`. It can still contain text from the email.
