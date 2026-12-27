# Names and text

The formats and sizes of names, identifiers and text in every object.

## Permanent identifiers [first]

- The `id` of each object and event is a UUID version 7, in lowercase with hyphens. It sorts by the time of its creation.
- The time in an `id` is not secret. Do not use an `id` as a secret.
- Comments and questions have no short name. A caller copies the `id`.

## Handles [first]

- A handle has 1 to 32 characters: lowercase letters, digits and single hyphens. It starts with a letter and does not end with a hyphen.
- A handle is unique and cannot change. The tracker never uses it again. An old text such as `@greg` thus always means the same actor. The `display_name` can change.
- [Redaction](events.md#redaction) cannot remove a handle.
- The handle `system` belongs to the `system` actor.

[Flow](flow.md#lane-first) gives the format of a lane key. [Running trasker](running.md#make-a-workspace) gives the format of a workspace name.

## Mentions in text [first]

These rules apply to a mention of a task, such as `#EMAIL-12`, and of an actor, such as `@greg`.

1. The tracker ignores the case. Thus `#email-12` finds `EMAIL-12`, and `@Greg` finds `greg`. The text does not change.
2. The `#` or `@` is at the start of the text, or after a character that is not a letter, a digit or one of `_ - . / # @`.
3. The mention ends where the name ends. A letter, a digit, `_` or `-` cannot follow it. A dot can follow only if no letter or digit comes after the dot.

| Text | Mention |
| --- | --- |
| `(#email-12)` | `EMAIL-12` |
| `Ask @greg.` | `greg` |
| `page#email-12`, `#EMAIL-12abc` | None |
| `bob@greg.com`, `@greg.com` | None |

[Work](work.md#relation-first) gives the other rules for a mention of a task.

## Sizes [first]

The limits are fixed. A long text has a limit in KB, which is 1,024 bytes of UTF-8. A short text has a limit in Unicode characters (code points), so all languages get similar space.

| Long text | Maximum |
| --- | --- |
| `description` of a task or a project | 64 KB |
| `body` of a comment, a question or a reply | 64 KB |

| Short text | Maximum characters |
| --- | --- |
| `title` of a task or an artifact | 200 |
| `name` of a lane, status, label, project, token or subscription | 100 |
| `display_name`, `session`, `request_id`, the `kind` of an artifact, a metadata key | 100 |
| `description` of a lane, a status or a label | 1,000 |
| Reason of a release, `external_ref` | 1,000 |
| `file_name`, `media_type` | 255 |
| `uri` | 4,000 |
| `text` of a search | 1,000 |

[Metadata](work.md#task-first) and [files](collaboration.md#artifact-first) have their own limits. Put a longer text in an artifact.

## Text that the tracker refuses [first]

The tracker never cuts or repairs a text. It refuses the command. The error names the field, and for a size it gives the limit and the actual size.

- **All text** must be valid UTF-8 without the NUL character.
- **Short text** is one line. It has no control characters, and no spaces at its start or end. A required one cannot be empty. The `text` of a search is an exception, because no object stores it: it can have any space and any control character except NUL.
- **Long text** is stored exactly as the caller sent it. It cannot be empty: a caller leaves out the field, or sends `null`.
- **A color** is `#` and 6 hexadecimal digits, such as `#d73a4a`.

An importer must thus shorten or clean a title before it creates a task. See [External content](external-content.md).

## Unique names [first]

- The names of statuses, labels, projects and subscriptions keep the case that the caller gives. The tracker ignores the case when it compares or finds them. Thus `done` finds `Done`, and a lane cannot have both `Bug` and `bug`.
- An archived object keeps its name. No other object can use the name, so `restore` always operates.

| Name | Unique in |
| --- | --- |
| Status | Its lane |
| Label of a lane | Its lane, together with the labels of the workspace |
| Label of the workspace | The workspace and all its lanes |
| Project | The workspace |
| Subscription | The subscriptions of its owner |

Two lanes can each have a label `bug`, if the workspace has none. Thus a label name always means one label for a task.

## Why the rules have this form

- **Permanent handles.** If a handle could change, a different actor could get the old one, and old texts would name the wrong actor.
- **64 KB.** The event of an edit contains the old and the new text. `task next` also puts the full description in the context of an agent.
- **No silent repair.** A caller that loses the end of a text does not see it.
