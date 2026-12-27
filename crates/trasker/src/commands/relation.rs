use std::{collections::BTreeMap, iter};

use clap::{Args, Subcommand};
use trasker_protocol::{
    AddRelation, Choice, LinkedTask, ListRelations, Page, RelationType, RemoveRelation, TaskLink,
};

use super::{PageArguments, call, key, list};
use crate::{arguments::CommonArguments, error::ClientError, output::Output, selection::Selection};

#[derive(Debug, Subcommand)]
pub(crate) enum RelationCommand {
    /// Link two tasks, such as `relation add ENG-2 --blocked-by ENG-1`
    Add(LinkArguments),
    /// List the direct links of a task, from the oldest to the newest. Those to
    /// tasks that you cannot read are last
    List(ListArguments),
    /// End a relation, such as `relation remove ENG-2 --blocked-by ENG-1`
    Remove(LinkArguments),
}

/// It has the flags of `task create`, but only one of them is permitted.
#[derive(Debug, Args)]
pub(crate) struct LinkArguments {
    /// The key of the task, such as `ENG-12`, or its identifier
    task: String,

    #[command(flatten)]
    relations: RelationArguments,
}

#[derive(Debug, Args)]
pub(crate) struct ListArguments {
    /// The key of the task, such as `ENG-12`, or its identifier
    task: String,

    #[command(flatten)]
    page: PageArguments,
}

/// What a task is to other tasks. The names are those of the list of links.
#[derive(Debug, Args)]
pub(crate) struct RelationArguments {
    /// The other task cannot sensibly start before this one closes
    #[arg(long, value_name = "TASK")]
    blocks: Vec<String>,

    /// This task cannot sensibly start before the other one closes
    #[arg(long, value_name = "TASK")]
    blocked_by: Vec<String>,

    /// This task is the same work as the other one
    #[arg(long, value_name = "TASK")]
    duplicates: Vec<String>,

    /// The other task is the same work as this one
    #[arg(long, value_name = "TASK")]
    duplicated_by: Vec<String>,

    /// The tasks are connected
    #[arg(long, value_name = "TASK")]
    relates_to: Vec<String>,

    /// This task was created because of the other one
    #[arg(long, value_name = "TASK")]
    spawned_from: Vec<String>,

    /// The other task was created because of this one
    #[arg(long, value_name = "TASK")]
    spawned: Vec<String>,
}

pub(super) fn run(
    command: RelationCommand,
    common: &CommonArguments,
    output: Output,
) -> Result<(), ClientError> {
    match command {
        RelationCommand::Add(LinkArguments { task, relations }) => {
            let (relation_type, other) = relations.only_one()?;
            let request = AddRelation {
                task: key(&task),
                relation_type,
                other,
            };

            call(common, output, &request, rows)
        }
        RelationCommand::List(ListArguments { task, page }) => {
            let selection = Selection::find(common)?;
            let request = |page| ListRelations {
                task: key(&task),
                page,
            };

            list(&selection, output, page, request, rows)
        }
        RelationCommand::Remove(LinkArguments { task, relations }) => {
            let (relation_type, other) = relations.only_one()?;
            let request = RemoveRelation {
                task: key(&task),
                relation_type,
                other,
            };

            call(common, output, &request, rows)
        }
    }
}

impl RelationArguments {
    /// Gives each type its tasks, as `task create` sends them.
    pub(super) fn by_type(self) -> BTreeMap<&'static str, Vec<String>> {
        self.lists()
            .into_iter()
            .filter(|(_, tasks)| !tasks.is_empty())
            .map(|(relation_type, tasks)| {
                let tasks = tasks.iter().map(|task| key(task)).collect();

                (relation_type.name(), tasks)
            })
            .collect()
    }

    fn only_one(self) -> Result<(RelationType, String), ClientError> {
        let mut relations = self
            .lists()
            .into_iter()
            .flat_map(|(relation_type, tasks)| iter::repeat(relation_type).zip(tasks));

        match (relations.next(), relations.next()) {
            (Some((relation_type, task)), None) => Ok((relation_type, key(&task))),
            _ => Err(ClientError::Argument(
                "This command needs exactly one relation, such as --blocks ENG-2.".to_owned(),
            )),
        }
    }

    fn lists(self) -> [(RelationType, Vec<String>); 7] {
        let Self {
            blocks,
            blocked_by,
            duplicates,
            duplicated_by,
            relates_to,
            spawned_from,
            spawned,
        } = self;

        [
            (RelationType::Blocks, blocks),
            (RelationType::BlockedBy, blocked_by),
            (RelationType::Duplicates, duplicates),
            (RelationType::DuplicatedBy, duplicated_by),
            (RelationType::RelatesTo, relates_to),
            (RelationType::SpawnedFrom, spawned_from),
            (RelationType::Spawned, spawned),
        ]
    }
}

fn rows(page: &Page<TaskLink>) -> String {
    if page.items.is_empty() {
        return "No links.".to_owned();
    }

    page.items.iter().map(row).collect::<Vec<_>>().join("\n")
}

fn row(link: &TaskLink) -> String {
    let TaskLink {
        link_type,
        task:
            LinkedTask {
                id: _,
                key,
                is_open,
                title,
                status,
            },
    } = link;
    let name = link_type.name().replace('_', " ");
    let title = title.as_deref().unwrap_or("A task that you cannot read");
    let state = if *is_open { "open" } else { "closed" };
    let state = match status {
        Some(status) => format!("{state}, {}", status.name),
        None => state.to_owned(),
    };

    format!("{name:<13}  {key:<10}  {title}  ({state})")
}
