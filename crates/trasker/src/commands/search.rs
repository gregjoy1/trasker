#![warn(clippy::wildcard_enum_match_arm)]

use clap::Args;
use trasker_protocol::{ArtifactParent, FoundObject, Origin, Page, Search, SearchRow};

use super::{PageArguments, archived_mark, list};
use crate::{arguments::CommonArguments, error::ClientError, output::Output, selection::Selection};

#[derive(Debug, Args)]
pub(crate) struct SearchArguments {
    /// The words, such as "login page". An object matches if it has all of them.
    /// It ignores case, accents and punctuation, and finds only full words. The
    /// objects with all words in the title come first, and then the newest ones
    text: String,

    #[command(flatten)]
    page: PageArguments,
}

pub(super) fn run(
    arguments: SearchArguments,
    common: &CommonArguments,
    output: Output,
) -> Result<(), ClientError> {
    let SearchArguments { text, page } = arguments;
    let request = |page| Search {
        text: text.clone(),
        page,
    };

    list(&Selection::find(common)?, output, page, request, rows)
}

fn rows(page: &Page<SearchRow>) -> String {
    if page.items.is_empty() {
        return "Nothing found.".to_owned();
    }

    page.items.iter().map(row).collect::<Vec<_>>().join("\n")
}

fn row(row: &SearchRow) -> String {
    let mut lines = vec![match &row.object {
        FoundObject::Task { key, title, .. } => format!("task  {key}  {title}"),
        FoundObject::Comment { id, task } => format!("comment  {id}  on {}", task.key),
        FoundObject::Question { id, task } => format!("question  {id}  on {}", task.key),
        FoundObject::Project { name, archived, .. } => {
            format!("project  {name}{}", archived_mark(*archived))
        }
        FoundObject::Artifact {
            id,
            title,
            parent,
            archived,
        } => {
            let parent = match parent {
                ArtifactParent::Task(task) | ArtifactParent::Comment { task, .. } => &task.key,
                ArtifactParent::Project(project) => &project.name,
            };

            format!(
                "artifact  {id}  on {parent}  {title}{}",
                archived_mark(*archived)
            )
        }
    }];

    lines.extend(row.excerpt.iter().map(|text| format!("  {text}")));

    if row.origin == Origin::External {
        lines.push("  Origin: external".to_owned());
    }

    lines.join("\n")
}
