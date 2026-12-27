#![warn(clippy::wildcard_enum_match_arm)]

use std::{
    ffi::OsStr,
    path::{Path, PathBuf},
};

use clap::{ArgGroup, Args, Subcommand};
use serde_json::{Value, json};
use trasker_protocol::{
    AddArtifact, ArchiveArtifact, Artifact, ArtifactParent, ArtifactUsage, Choice, ExternalOrigin,
    ListArtifacts, NewArtifact, Origin, Page, RestoreArtifact, ShowArtifact, Upload,
};

use super::{PageArguments, accept, archived_mark, call, call_with, choices, key, list};
use crate::{
    arguments::CommonArguments,
    error::ClientError,
    output::{Output, write_file},
    selection::Selection,
    text_argument::TextArguments,
    time::local_time,
    transfer::{self, Download, NewFile},
};

#[derive(Debug, Subcommand)]
pub(crate) enum ArtifactCommand {
    /// Add a file or a link to a task, a comment or a project, and print its
    /// identifier. It needs `work` there. No command changes the content later
    Add(AddArguments),
    /// Hide an artifact in lists. Everyone who could read it still can
    Archive(ArtifactArguments),
    /// Get the file of an artifact. It never replaces a file, and never opens or runs
    /// the new one
    Download(DownloadArguments),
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

/// What the artifact consists of.
#[derive(Debug, Args)]
struct ContentArguments {
    /// A file on this computer, with a maximum of 100 MB. The tracker keeps a copy
    #[arg(
        long,
        value_name = "PATH",
        required_unless_present = "uri",
        conflicts_with = "uri"
    )]
    file: Option<PathBuf>,

    /// A link to something in a different system. The tracker never opens it
    #[arg(long, value_name = "LINK")]
    uri: Option<String>,

    /// The name of the file for its readers. Without it, the name in `--file`
    #[arg(long, value_name = "NAME", conflicts_with = "uri")]
    file_name: Option<String>,

    /// The type of the contents of the file, such as `image/png`. Without it, the
    /// ending of the name gives the type, or it is `application/octet-stream`
    #[arg(long, value_name = "TYPE", conflicts_with = "uri")]
    media_type: Option<String>,
}

#[derive(Debug, Args)]
pub(crate) struct DownloadArguments {
    /// The identifier of the artifact
    artifact: String,

    /// The new file, or `-` for standard output. The name of the file in the
    /// artifact can come from outside, so nothing uses it as a path
    #[arg(long, value_name = "PATH")]
    output: PathBuf,
}

#[derive(Debug, Args)]
pub(crate) struct AddArguments {
    /// What it is, in one line. `-` reads standard input
    title: String,

    #[command(flatten)]
    parent: ParentArguments,

    #[command(flatten)]
    content: ContentArguments,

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

/// The artifacts that come with a new object. They all have the same usage.
#[derive(Debug, Args)]
#[command(group = ArgGroup::new("attached").multiple(true))]
pub(super) struct AttachArguments {
    /// Attach a file on this computer, with a maximum of 100 MB. The text before
    /// the first `=` is the title of the artifact. It can repeat
    #[arg(
        long = "artifact-file",
        value_name = "TITLE=PATH",
        value_parser = attached,
        group = "attached",
        requires = "usage"
    )]
    files: Vec<Attached>,

    /// Attach a link. The text before the first `=` is the title of the artifact.
    /// It can repeat
    #[arg(
        long = "artifact-uri",
        value_name = "TITLE=LINK",
        value_parser = attached,
        group = "attached",
        requires = "usage"
    )]
    links: Vec<Attached>,

    /// Whether the work uses the attached files and links (`input`) or produces
    /// them (`output`)
    #[arg(
        long = "artifact-usage",
        value_name = "USAGE",
        value_parser = choices::<ArtifactUsage>(),
        requires = "attached"
    )]
    usage: Option<ArtifactUsage>,
}

/// One artifact of a new object.
#[derive(Clone, Debug)]
struct Attached {
    title: String,
    /// The path of a file, or a link.
    target: String,
}

/// A link often contains `=`, so only the first one is a separator.
fn attached(argument: &str) -> Result<Attached, String> {
    argument
        .split_once('=')
        .map(|(title, target)| Attached {
            title: title.to_owned(),
            target: target.to_owned(),
        })
        .ok_or_else(|| "write a title, then `=`, then the path or the link".to_owned())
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
        ArtifactCommand::Add(arguments) => {
            let selection = Selection::find(common)?;
            let request = add(arguments, &selection, output)?;

            call_with(&selection, output, &request, text)
        }
        ArtifactCommand::Archive(ArtifactArguments { artifact }) => {
            call(common, output, &ArchiveArtifact { artifact }, text)
        }
        ArtifactCommand::Download(arguments) => download(&arguments, common, output),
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

/// Sends the file, if there is one, and gives the request that uses it.
fn add(
    arguments: AddArguments,
    selection: &Selection,
    output: Output,
) -> Result<AddArtifact, ClientError> {
    let AddArguments {
        title,
        parent:
            ParentArguments {
                task,
                comment,
                project,
            },
        content:
            ContentArguments {
                file,
                uri,
                file_name,
                media_type,
            },
        usage,
        kind,
        origin,
        replaces,
    } = arguments;
    let title = TextArguments::default().one_line(title)?;
    let described = Described {
        title,
        usage,
        kind,
        origin,
    };
    let artifact = match file {
        Some(path) => {
            let name = file_name.map_or_else(|| name_of(&path), Ok)?;

            new_file(selection, output, described, &path, name, media_type)?
        }
        None => new_link(described, uri),
    };

    Ok(AddArtifact {
        task: task.as_deref().map(key),
        comment,
        project,
        artifact,
        replaces,
    })
}

/// Sends the files of a new object, and gives all its artifacts: first the files,
/// then the links. Call this after all other checks of the arguments.
pub(super) fn attach(
    arguments: AttachArguments,
    selection: &Selection,
    output: Output,
) -> Result<Vec<NewArtifact>, ClientError> {
    let AttachArguments {
        files,
        links,
        usage,
    } = arguments;
    // The parser refuses a file or a link without it.
    let Some(usage) = usage else {
        return Ok(Vec::new());
    };
    let described = |title| Described {
        title,
        usage,
        kind: None,
        origin: None,
    };
    let files = files.into_iter().map(|Attached { title, target }| {
        let path = Path::new(&target);
        // Only a path such as `..` has no name.
        let name = name_of(path).map_err(|_| ClientError::NotAFile(path.to_owned()))?;

        new_file(selection, output, described(title), path, name, None)
    });
    let links = links
        .into_iter()
        .map(|Attached { title, target }| Ok(new_link(described(title), Some(target))));

    files.chain(links).collect()
}

/// The values that a file and a link both have.
struct Described {
    title: String,
    usage: ArtifactUsage,
    kind: Option<String>,
    origin: Option<ExternalOrigin>,
}

fn new_link(described: Described, uri: Option<String>) -> NewArtifact {
    let Described {
        title,
        usage,
        kind,
        origin,
    } = described;

    NewArtifact {
        title,
        uri,
        upload: None,
        content_hash: None,
        file_name: None,
        media_type: None,
        usage,
        kind,
        origin,
    }
}

/// Sends a file, and gives the artifact that uses it.
fn new_file(
    selection: &Selection,
    output: Output,
    described: Described,
    path: &Path,
    name: String,
    media_type: Option<String>,
) -> Result<NewArtifact, ClientError> {
    let Described {
        title,
        usage,
        kind,
        origin,
    } = described;
    let media_type = media_type.unwrap_or_else(|| media_type_of(&name).to_owned());
    let reply = accept(output, transfer::upload(selection, path)?)?;
    let upload: Upload = serde_json::from_value(reply).map_err(|_| ClientError::ReplyNotKnown)?;

    Ok(NewArtifact {
        title,
        uri: None,
        upload: Some(upload.id.to_string()),
        content_hash: Some(upload.content_hash),
        file_name: Some(name),
        media_type: Some(media_type),
        usage,
        kind,
        origin,
    })
}

fn name_of(path: &Path) -> Result<String, ClientError> {
    path.file_name()
        .and_then(OsStr::to_str)
        .map(ToOwned::to_owned)
        .ok_or_else(|| {
            ClientError::Argument(
                "The path of the file gives no name in UTF-8. Give one with --file-name."
                    .to_owned(),
            )
        })
}

/// The types of the files that agents and people often attach.
fn media_type_of(name: &str) -> &'static str {
    let ending = name
        .rsplit_once('.')
        .map(|(_, ending)| ending.to_ascii_lowercase());

    match ending.as_deref() {
        Some("csv") => "text/csv",
        Some("gif") => "image/gif",
        Some("htm" | "html") => "text/html",
        Some("jpeg" | "jpg") => "image/jpeg",
        Some("json") => "application/json",
        Some("log" | "txt") => "text/plain",
        Some("md") => "text/markdown",
        Some("pdf") => "application/pdf",
        Some("png") => "image/png",
        Some("svg") => "image/svg+xml",
        Some("webp") => "image/webp",
        Some("zip") => "application/zip",
        _ => "application/octet-stream",
    }
}

fn download(
    arguments: &DownloadArguments,
    common: &CommonArguments,
    output: Output,
) -> Result<(), ClientError> {
    let DownloadArguments {
        artifact,
        output: path,
    } = arguments;

    if path == Path::new("-") {
        let selection = Selection::find(common)?;

        return get(&selection, output, artifact, write_file).map(|_| ());
    }

    let mut file = NewFile::prepare(path)?;
    let selection = Selection::find(common)?;
    let size = get(&selection, output, artifact, |part| file.write(part))?;

    file.save()?;

    let path = path.display().to_string();
    let saved = json!({"output": path, "size": size});

    output.reply(saved, |_: &Value| format!("Saved {size} bytes in {path}"))
}

/// Gets the file, and gives its number of bytes.
fn get(
    selection: &Selection,
    output: Output,
    artifact: &str,
    save: impl FnMut(&[u8]) -> Result<(), ClientError>,
) -> Result<u64, ClientError> {
    match transfer::download(selection, artifact, save)? {
        Download::Complete(size) => Ok(size),
        Download::Refused(reply) => {
            // It is an error, so this does not succeed.
            accept(output, reply)?;

            Err(ClientError::ReplyNotKnown)
        }
    }
}

fn rows(page: &Page<Artifact>) -> String {
    if page.items.is_empty() {
        return "No artifacts.".to_owned();
    }

    page.items.iter().map(text).collect::<Vec<_>>().join("\n\n")
}

fn text(artifact: &Artifact) -> String {
    let mut lines = vec![format!(
        "{}  {}{}",
        artifact.id,
        artifact.title,
        archived_mark(artifact.archived)
    )];

    lines.extend(artifact.uri.iter().map(|uri| format!("  Link: {uri}")));
    lines.extend(
        artifact
            .file_name
            .iter()
            .map(|name| format!("  File: {name}")),
    );
    lines.extend(
        artifact
            .media_type
            .iter()
            .map(|media_type| format!("  Media type: {media_type}")),
    );
    lines.extend(artifact.size.map(|size| format!("  Size: {size} bytes")));
    lines.extend(
        artifact
            .content_hash
            .iter()
            .map(|hash| format!("  SHA-256: {hash}")),
    );
    lines.push(format!("  Usage: {}", artifact.usage.name()));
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
