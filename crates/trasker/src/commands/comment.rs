use clap::{Args, Subcommand};
use trasker_protocol::{
    AddComment, Choice, Comment, EditComment, ExternalOrigin, ListComments, Origin, Page,
    ReplyToComment,
};

use super::{PageArguments, call, choices, indented, key, list};
use crate::{
    arguments::CommonArguments, error::ClientError, output::Output, selection::Selection,
    text_argument::TextArguments, time::local_time,
};

#[derive(Debug, Subcommand)]
pub(crate) enum CommentCommand {
    /// Write a comment on a task, and print its identifier
    Add(AddArguments),
    /// Replace the text of your own comment. The history keeps the old text
    Edit(EditArguments),
    /// List the comments of a task and their replies, from the oldest to the
    /// newest
    List(ListArguments),
    /// Reply to a comment. A reply to a reply belongs to the same top-level
    /// comment
    Reply(ReplyArguments),
}

#[derive(Debug, Args)]
pub(crate) struct AddArguments {
    /// The key of the task, such as `ENG-12`, or its identifier
    task: String,

    /// The message, in Markdown. `-` reads standard input
    body: String,

    /// Mark the text as external, because it came from outside, such as an email
    #[arg(long, value_name = "ORIGIN", value_parser = choices::<ExternalOrigin>())]
    origin: Option<ExternalOrigin>,
}

#[derive(Debug, Args)]
pub(crate) struct ReplyArguments {
    /// The identifier of the comment
    comment: String,

    /// The message, in Markdown. `-` reads standard input
    body: String,

    /// Mark the text as external, because it came from outside, such as an email
    #[arg(long, value_name = "ORIGIN", value_parser = choices::<ExternalOrigin>())]
    origin: Option<ExternalOrigin>,
}

#[derive(Debug, Args)]
pub(crate) struct EditArguments {
    /// The identifier of the comment
    comment: String,

    /// The new message, in Markdown. `-` reads standard input
    body: String,
}

#[derive(Debug, Args)]
pub(crate) struct ListArguments {
    /// The key of the task, such as `ENG-12`, or its identifier
    task: String,

    #[command(flatten)]
    page: PageArguments,
}

pub(super) fn run(
    command: CommentCommand,
    common: &CommonArguments,
    output: Output,
) -> Result<(), ClientError> {
    let mut texts = TextArguments::default();

    match command {
        CommentCommand::Add(AddArguments { task, body, origin }) => {
            let request = AddComment {
                task: key(&task),
                body: texts.exact(body)?,
                origin,
            };

            call(common, output, &request, heading)
        }
        CommentCommand::Edit(EditArguments { comment, body }) => {
            let request = EditComment {
                comment,
                body: texts.exact(body)?,
            };

            call(common, output, &request, heading)
        }
        CommentCommand::List(ListArguments { task, page }) => {
            let selection = Selection::find(common)?;
            let request = |page| ListComments {
                task: key(&task),
                page,
            };

            list(&selection, output, page, request, rows)
        }
        CommentCommand::Reply(ReplyArguments {
            comment,
            body,
            origin,
        }) => {
            let request = ReplyToComment {
                comment,
                body: texts.exact(body)?,
                origin,
            };

            call(common, output, &request, heading)
        }
    }
}

fn rows(page: &Page<Comment>) -> String {
    if page.items.is_empty() {
        return "No comments.".to_owned();
    }

    page.items.iter().map(row).collect::<Vec<_>>().join("\n\n")
}

/// Each line of the text has an indent, so that no text can look like the
/// heading of a different comment.
pub(super) fn row(comment: &Comment) -> String {
    format!("{}\n{}", heading(comment), indented(&comment.body))
}

/// It does not have the text. After a command, the caller knows it.
fn heading(comment: &Comment) -> String {
    let mut facts = vec![format!(
        "{}  {}  {} by {}",
        comment.id,
        comment.task.key,
        local_time(&comment.created_at),
        comment.author.handle
    )];

    facts.extend(
        comment
            .parent
            .map(|parent| format!("  Reply to: {}", parent.id)),
    );
    facts.extend(
        comment
            .edited_at
            .as_ref()
            .map(|edited_at| format!("  Edited: {}", local_time(edited_at))),
    );

    facts.extend(comment.question.as_ref().map(|question| {
        format!(
            "  Question to: {} ({})",
            question.asked_actor.handle,
            question.state.name()
        )
    }));

    if comment.origin == Origin::External {
        facts.push("  Origin: external".to_owned());
    }

    facts.join("\n")
}
