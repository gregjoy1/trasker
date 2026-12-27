use clap::{Args, Subcommand};
use trasker_protocol::{
    AddArtifact, ArchiveArtifact, Artifact, ArtifactParent, ArtifactUsage, Choice, ExternalOrigin,
    ListArtifacts, Origin, Page, RestoreArtifact, ShowArtifact,
};

use super::{PageArguments, archived_mark, call, choices, key, list};
use crate::{
    arguments::CommonArguments, error::ClientError, output::Output, selection::Selection,
    text_argument::TextArguments, time::local_time,
};

#[derive(Debug, Subcommand)]
pub(crate) enum ArtifactCommand {
    /// Add a link to a task, a comment or a project, and print its identifier. It
    /// needs `work` there. No command changes the link later
    Add(AddArguments),
    /// Hide an artifact in lists. Everyone who could read it still can
    Archive(ArtifactArguments),
    /// List the artifacts of a task and its comments, of one comment, or of a
    /// project, from the oldest to the newest
    List(ListArguments),
    /// Show an archived artifact in lists again
    Restore(ArtifactArguments),
    /// Print one artifact, also an archived one
    Show(ArtifactArguments),
}

/// Selects one artifact.
#[derive(Debug, Args)]
pub(crate) struct ArtifactArguments {
    /// The identifier of the artifact
    artifact: String,
}

/// Selects the object that has the artifacts.
#[derive(Debug, Args)]
#[group(required = true, multiple = false)]
struct ParentArguments {
    /// The key of the task, such as `ENG-12`, or its identifier
    #[arg(long, value_name = "KEY")]
    task: Option<String>,

    /// The identifier of the comment
    #[arg(long, value_name = "ID")]
    comment: Option<String>,

    /// The name of the project, in any case, or its identifier
    #[arg(long, value_name = "NAME")]
    project: Option<String>,
}

#[derive(Debug, Args)]
pub(crate) struct AddArguments {
    /// What it is, in one line. `-` reads standard input
    title: String,

    #[command(flatten)]
    parent: ParentArguments,

    /// A link to something in a different system. The tracker never opens it
    #[arg(long, value_name = "LINK")]
    uri: String,

    /// Whether the work uses it (`input`) or produces it (`output`)
    #[arg(long, value_name = "USAGE", value_parser = choices::<ArtifactUsage>())]
    usage: ArtifactUsage,

    /// The type of the content in your own words, such as `pull_request` or
    /// `report`
    #[arg(long, value_name = "TEXT")]
    kind: Option<String>,

    /// Mark the content as external, because it came from outside, such as an email
    #[arg(long, value_name = "ORIGIN", value_parser = choices::<ExternalOrigin>())]
    origin: Option<ExternalOrigin>,

    /// The identifier of the older artifact that this one replaces. It must belong
    /// to the same task, to one of its comments, or to the same project
    #[arg(long, value_name = "ID")]
    replaces: Option<String>,
}

#[derive(Debug, Args)]
pub(crate) struct ListArguments {
    #[command(flatten)]
    parent: ParentArguments,

    /// Add the archived artifacts
    #[arg(long)]
    archived: bool,

    #[command(flatten)]
    page: PageArguments,
}

pub(super) fn run(
    command: ArtifactCommand,
    common: &CommonArguments,
    output: Output,
) -> Result<(), ClientError> {
    match command {
        ArtifactCommand::Add(arguments) => call(common, output, &add(arguments)?, text),
        ArtifactCommand::Archive(ArtifactArguments { artifact }) => {
            call(common, output, &ArchiveArtifact { artifact }, text)
        }
        ArtifactCommand::List(ListArguments {
            parent,
            archived,
            page,
        }) => {
            let ParentArguments {
                task,
                comment,
                project,
            } = parent;
            let selection = Selection::find(common)?;
            let request = |page| ListArtifacts {
                task: task.as_deref().map(key),
                comment: comment.clone(),
                project: project.clone(),
                archived,
                page,
            };

            list(&selection, output, page, request, rows)
        }
        ArtifactCommand::Restore(ArtifactArguments { artifact }) => {
            call(common, output, &RestoreArtifact { artifact }, text)
        }
        ArtifactCommand::Show(ArtifactArguments { artifact }) => {
            call(common, output, &ShowArtifact { artifact }, text)
        }
    }
}

fn add(arguments: AddArguments) -> Result<AddArtifact, ClientError> {
    let AddArguments {
        title,
        parent:
            ParentArguments {
                task,
                comment,
                project,
            },
        uri,
        usage,
        kind,
        origin,
        replaces,
    } = arguments;

    Ok(AddArtifact {
        task: task.as_deref().map(key),
        comment,
        project,
        title: TextArguments::default().one_line(title)?,
        uri: Some(uri),
        upload: None,
        content_hash: None,
        file_name: None,
        media_type: None,
        usage,
        kind,
        origin,
        replaces,
    })
}

fn rows(page: &Page<Artifact>) -> String {
    if page.items.is_empty() {
        return "No artifacts.".to_owned();
    }

    page.items.iter().map(text).collect::<Vec<_>>().join("\n\n")
}

fn text(artifact: &Artifact) -> String {
    let mut lines = vec![
        format!(
            "{}  {}{}",
            artifact.id,
            artifact.title,
            archived_mark(artifact.archived)
        ),
        format!("  Link: {}", artifact.uri.as_deref().unwrap_or("none")),
        format!("  Usage: {}", artifact.usage.name()),
    ];

    lines.extend(artifact.kind.iter().map(|kind| format!("  Kind: {kind}")));
    lines.push(match &artifact.parent {
        ArtifactParent::Task(task) => format!("  Task: {}", task.key),
        ArtifactParent::Comment { id, task } => format!("  Comment: {id} on {}", task.key),
        ArtifactParent::Project(project) => format!("  Project: {}", project.name),
    });
    lines.extend(
        artifact
            .replaces
            .map(|older| format!("  Replaces: {}", older.id)),
    );

    if artifact.origin == Origin::External {
        lines.push("  Origin: external".to_owned());
    }

    lines.push(format!(
        "  Created: {} by {}",
        local_time(&artifact.created_at),
        artifact.created_by.handle
    ));

    lines.join("\n")
}
