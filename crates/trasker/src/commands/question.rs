use clap::{Args, Subcommand};
use trasker_protocol::{
    AcceptReply, AskQuestion, Choice, ExternalOrigin, ListQuestions, Origin, Page, Question,
    QuestionRow, ReplyToQuestion, ShowQuestion, WithdrawQuestion,
};

use super::{
    PageArguments,
    artifact::{AttachArguments, attach},
    call, call_with, choices, comment, indented, key, list,
};
use crate::{
    arguments::CommonArguments, error::ClientError, output::Output, selection::Selection,
    text_argument::TextArguments, time::local_time,
};

#[derive(Debug, Subcommand)]
pub(crate) enum QuestionCommand {
    /// Make a reply the answer of a question. Only the asker and the asked actor
    /// can do this
    Accept(AcceptArguments),
    /// Ask one actor a question on a task, and print its identifier. An open
    /// question does not stop the work on the task
    Ask(AskArguments),
    /// List the open questions to you and from you, from the oldest to the
    /// newest. Questions on closed tasks are not in the list
    List(ListArguments),
    /// Reply to a question
    Reply(ReplyArguments),
    /// Show one question with all its replies
    Show(ShowArguments),
    /// End an open question without an answer. The asker or an admin of the lane
    /// can do this, and no one can undo it
    Withdraw(WithdrawArguments),
}

#[derive(Debug, Args)]
pub(crate) struct AcceptArguments {
    /// The identifier of the question
    question: String,

    /// The identifier of the reply
    reply: String,

    /// Replace the answer that the question already has
    #[arg(long)]
    replace: bool,
}

#[derive(Debug, Args)]
pub(crate) struct AskArguments {
    /// The key of the task, such as `ENG-12`, or its identifier
    task: String,

    /// The question, in Markdown. `-` reads standard input
    body: String,

    /// The handle of the actor that must reply. It needs the level `comment` on
    /// the task
    #[arg(long, value_name = "ACTOR")]
    to: String,

    /// Mark the text as external, because it came from outside, such as an email
    #[arg(long, value_name = "ORIGIN", value_parser = choices::<ExternalOrigin>())]
    origin: Option<ExternalOrigin>,

    #[command(flatten)]
    artifacts: AttachArguments,
}

#[derive(Debug, Args)]
pub(crate) struct ListArguments {
    /// Show only the questions where it is your turn: a different actor wrote
    /// last
    #[arg(long)]
    my_turn: bool,

    /// Show only the questions that your session asked
    #[arg(long)]
    mine: bool,

    #[command(flatten)]
    page: PageArguments,
}

#[derive(Debug, Args)]
pub(crate) struct ReplyArguments {
    /// The identifier of the question. The key of a task is sufficient if the
    /// task has exactly one open question to you or from you
    question: String,

    /// The message, in Markdown. `-` reads standard input
    body: String,

    /// Mark the text as external, because it came from outside, such as an email
    #[arg(long, value_name = "ORIGIN", value_parser = choices::<ExternalOrigin>())]
    origin: Option<ExternalOrigin>,

    /// Also make the reply the answer. Only the asker and the asked actor can do
    /// this
    #[arg(long)]
    accept: bool,

    /// Replace the answer that the question already has
    #[arg(long, requires = "accept")]
    replace: bool,
}

#[derive(Debug, Args)]
pub(crate) struct ShowArguments {
    /// The identifier of the question
    question: String,
}

#[derive(Debug, Args)]
pub(crate) struct WithdrawArguments {
    /// The identifier of the question
    question: String,
}

pub(super) fn run(
    command: QuestionCommand,
    common: &CommonArguments,
    output: Output,
) -> Result<(), ClientError> {
    let mut texts = TextArguments::default();

    match command {
        QuestionCommand::Accept(AcceptArguments {
            question,
            reply,
            replace,
        }) => {
            let request = AcceptReply {
                question,
                reply,
                replace,
            };

            call(common, output, &request, |question| heading(&question.row))
        }
        QuestionCommand::Ask(AskArguments {
            task,
            body,
            to,
            origin,
            artifacts,
        }) => {
            let selection = Selection::find(common)?;
            let request = AskQuestion {
                task: key(&task),
                asked_actor: to,
                body: texts.exact(body)?,
                origin,
                // The last value, because a mistake in the text must send no file.
                artifacts: attach(artifacts, &selection, output)?,
            };

            call_with(&selection, output, &request, |question| {
                heading(&question.row)
            })
        }
        QuestionCommand::List(ListArguments {
            my_turn,
            mine,
            page,
        }) => {
            let selection = Selection::find(common)?;
            let session = if mine {
                let session = selection.session.clone();

                Some(session.ok_or(ClientError::SessionRequired)?)
            } else {
                None
            };
            let request = |page| ListQuestions {
                task: None,
                my_turn,
                session: session.clone(),
                page,
            };

            list(&selection, output, page, request, rows)
        }
        QuestionCommand::Reply(ReplyArguments {
            question,
            body,
            origin,
            accept,
            replace,
        }) => {
            let request = ReplyToQuestion {
                question: key(&question),
                body: texts.exact(body)?,
                origin,
                accept,
                replace,
            };

            call(common, output, &request, |question| heading(&question.row))
        }
        QuestionCommand::Show(ShowArguments { question }) => {
            call(common, output, &ShowQuestion { question }, full)
        }
        QuestionCommand::Withdraw(WithdrawArguments { question }) => {
            call(common, output, &WithdrawQuestion { question }, |question| {
                heading(&question.row)
            })
        }
    }
}

fn full(question: &Question) -> String {
    let replies = question.replies.iter().map(comment::row);

    [row(&question.row)]
        .into_iter()
        .chain(replies)
        .collect::<Vec<_>>()
        .join("\n\n")
}

fn rows(page: &Page<QuestionRow>) -> String {
    if page.items.is_empty() {
        return "No open questions.".to_owned();
    }

    page.items.iter().map(row).collect::<Vec<_>>().join("\n\n")
}

pub(super) fn row(question: &QuestionRow) -> String {
    format!("{}\n{}", heading(question), indented(&question.body))
}

/// It does not have the text. After a command, the caller knows it.
fn heading(question: &QuestionRow) -> String {
    let mut facts = vec![
        format!(
            "{}  {}  {} by {}",
            question.id,
            question.task.key,
            local_time(&question.created_at),
            question.author.handle
        ),
        format!(
            "  To: {} ({})",
            question.asked_actor.handle,
            question.state.name()
        ),
    ];

    facts.extend(
        question
            .session
            .as_ref()
            .map(|session| format!("  Session: {session}")),
    );

    facts.push(match &question.last_reply {
        Some(reply) => format!(
            "  Last reply: {} by {}",
            local_time(&reply.created_at),
            reply.author.handle
        ),
        None => "  Last reply: none".to_owned(),
    });

    facts.extend(
        question
            .answer
            .map(|answer| format!("  Answer: {}", answer.id)),
    );

    if question.is_my_turn {
        facts.push("  Your turn: yes".to_owned());
    }

    facts.extend(
        question
            .edited_at
            .as_ref()
            .map(|edited_at| format!("  Edited: {}", local_time(edited_at))),
    );

    if question.origin == Origin::External {
        facts.push("  Origin: external".to_owned());
    }

    facts.join("\n")
}
