//! `trasker init`: `docs/design/running.md`, "Connect a directory".

use std::{collections::BTreeSet, path::Path};

use clap::Args;
use serde_json::{Value, json};
use trasker_domain::flow::LaneKey;
use trasker_protocol::{CreateLane, Lane, ListLanes, Page};

use super::{PageArguments, pages};
use crate::{
    arguments::CommonArguments,
    configuration::{
        Configuration, ConfigurationError, ConfiguredWorkspace, DirectoryEntry,
        usual_workspace_names,
    },
    configuration_file::ConfigurationFile,
    connection,
    directory::Location,
    error::ClientError,
    output::Output,
    prompt::{ask, confirm, has_terminal},
    selection::{Selection, configuration_path},
};

#[derive(Debug, Args)]
pub(crate) struct InitArguments {
    /// The name of the lane. An existing lane can also have its key here
    #[arg(long, value_name = "NAME")]
    lane: Option<String>,

    /// The permanent key of the lane, such as `SHOP`: 2 to 10 letters and
    /// digits
    #[arg(long)]
    key: Option<String>,

    /// Use the suggested values and do not ask
    #[arg(long)]
    yes: bool,
}

/// The lane of the directory.
struct SelectedLane {
    key: String,
    name: String,
    is_new: bool,
}

struct VisibleLanes {
    /// Also the archived ones.
    all: Vec<Lane>,
    /// The keys of the archived ones.
    archived: BTreeSet<String>,
}

pub(super) fn run(
    arguments: &InitArguments,
    common: &CommonArguments,
    output: Output,
) -> Result<(), ClientError> {
    let file = ConfigurationFile::find(
        configuration_path(common)?,
        "run trasker init again. It uses the lane if that exists already.",
    )?;
    let location = Location::current().map_err(ClientError::CurrentDirectory)?;
    let directory = location.to_connect();

    if let Some(entry) = file.configuration.entry_of(directory) {
        return show_existing(&file, entry, output);
    }

    let name = select_workspace(common, &file.configuration)?;
    let (workspace, is_new_workspace) = find_workspace(&file.configuration, &name)?;
    let selection = Selection::for_workspace(common, &name, &workspace)?;
    let lanes = visible_lanes(&selection, output)?;
    let lane = select_lane(arguments, directory, &lanes.all)?;

    if lanes.archived.contains(&lane.key) {
        return Err(ClientError::LaneArchived { key: lane.key });
    }

    let mut additions = Configuration::default();

    if is_new_workspace {
        additions.workspaces.insert(name.clone(), workspace.clone());
    }

    additions.directories.push(DirectoryEntry {
        path: directory.to_owned(),
        workspace: name.clone(),
        lane: Some(lane.key.clone()),
    });

    // Before the questions, so that the person does not answer for nothing.
    file.check(&additions)?;

    output.preview(
        "init_values",
        &format!(
            "Directory: {}\nWorkspace: {name}{}\nLane: {} ({}), {}\nClient configuration: {}",
            directory.display(),
            if is_new_workspace {
                ", new in the client configuration, with the default token agent"
            } else {
                ""
            },
            lane.key,
            lane.name,
            if lane.is_new {
                "a new lane. The local agent gets work on it"
            } else {
                "a lane that exists"
            },
            file.path.display(),
        ),
    );
    confirm("Connect the directory?", arguments.yes)?;

    file.add(&additions, || {
        if lane.is_new {
            create_lane(&selection, &lane)
        } else {
            Ok(())
        }
    })?;

    let mut text = format!(
        "Connected {} to the lane {} of the workspace {name}.",
        directory.display(),
        lane.key
    );

    if is_new_workspace && workspace.tokens.contains_key("human") {
        text.push_str("\nCommands act as the agent. To act as the human, use --as human.");
    }

    output.reply(
        json!({
            "directory": directory,
            "workspace": name,
            "lane": lane.key,
            "configuration": file.path,
            "changed": true,
            "workspace_added": is_new_workspace,
            "lane_created": lane.is_new,
        }),
        |_: &Value| text,
    )
}

fn show_existing(
    file: &ConfigurationFile,
    entry: &DirectoryEntry,
    output: Output,
) -> Result<(), ClientError> {
    let text = format!(
        "The directory has an entry already, so nothing changed.\n  \
         Directory: {}\n  Workspace: {}\n  Lane: {}\n  Client configuration: {}",
        entry.path.display(),
        entry.workspace,
        entry.lane.as_deref().unwrap_or("none"),
        file.path.display(),
    );

    output.reply(
        json!({
            "directory": entry.path,
            "workspace": entry.workspace,
            "lane": entry.lane,
            "configuration": file.path,
            "changed": false,
            "workspace_added": false,
            "lane_created": false,
        }),
        |_: &Value| text,
    )
}

/// Only the flag and the person count, and not `TRASKER_WORKSPACE`: the entry
/// stays after the variable is gone.
fn select_workspace(
    common: &CommonArguments,
    configuration: &Configuration,
) -> Result<String, ClientError> {
    if let Some(name) = &common.workspace {
        return Ok(name.clone());
    }

    if !has_terminal() {
        return Err(ClientError::ConfirmationRequired(
            "--workspace, also if TRASKER_WORKSPACE is set, and --yes",
        ));
    }

    let known: BTreeSet<String> = configuration
        .names()
        .into_iter()
        .chain(usual_workspace_names())
        .collect();

    if known.is_empty() {
        return Err(ConfigurationError::NoWorkspaces.into());
    }

    let known = Vec::from_iter(known).join(", ");

    ask(&format!("Workspace ({known})"), None)
}

/// Also says if the workspace is new in the client configuration.
fn find_workspace(
    configuration: &Configuration,
    name: &str,
) -> Result<(ConfiguredWorkspace, bool), ConfigurationError> {
    if let Some(workspace) = configuration.workspaces.get(name) {
        return Ok((workspace.clone(), false));
    }

    match ConfiguredWorkspace::in_usual_place(name)? {
        Some(workspace) => Ok((workspace, true)),
        None => Err(ConfigurationError::WorkspaceMissing(name.to_owned())),
    }
}

/// Finds the archived lanes with a second list, because the reply for a lane does
/// not say it to a caller with only `submit`.
fn visible_lanes(selection: &Selection, output: Output) -> Result<VisibleLanes, ClientError> {
    let all = lanes(selection, output, true)?;
    let usable: BTreeSet<_> = lanes(selection, output, false)?
        .into_iter()
        .map(|lane| lane.key)
        .collect();
    let archived = all
        .iter()
        .map(|lane| lane.key.clone())
        .filter(|key| !usable.contains(key))
        .collect();

    Ok(VisibleLanes { all, archived })
}

fn lanes(selection: &Selection, output: Output, archived: bool) -> Result<Vec<Lane>, ClientError> {
    let all = PageArguments {
        all: true,
        ..PageArguments::default()
    };
    let reply = pages(selection, output, all, |page| ListLanes { archived, page })?;
    let page: Page<Lane> = serde_json::from_value(reply).map_err(|_| ClientError::ReplyNotKnown)?;

    Ok(page.items)
}

fn select_lane(
    arguments: &InitArguments,
    directory: &Path,
    lanes: &[Lane],
) -> Result<SelectedLane, ClientError> {
    let asks = has_terminal() && !arguments.yes;
    let with_key = |key: &str| lanes.iter().find(|lane| lane.key.eq_ignore_ascii_case(key));

    if let Some(lane) = arguments.key.as_deref().and_then(with_key) {
        return match &arguments.lane {
            Some(name) if !is_named(lane, name) => Err(ClientError::Argument(format!(
                "The lane {} has the name {}, and not {name}. Correct --lane or --key.",
                lane.key, lane.name
            ))),
            _ => Ok(existing(lane)),
        };
    }

    let name = if let Some(name) = &arguments.lane {
        name.clone()
    } else {
        let suggested = directory.file_name().map(|name| name.to_string_lossy());

        ask_or_use("Lane name", "--lane", suggested.as_deref(), asks)?
    };

    if let Some(key) = &arguments.key {
        return Ok(new_lane(key, name));
    }

    match lanes
        .iter()
        .filter(|lane| is_named(lane, &name))
        .collect::<Vec<_>>()[..]
    {
        [] => {}
        [lane] => return Ok(existing(lane)),
        [..] => {
            return Err(ClientError::Argument(format!(
                "More than one lane matches {name}. Select one with --key."
            )));
        }
    }

    let suggested = LaneKey::suggest(&name).filter(|key| with_key(key.as_str()).is_none());
    let key = ask_or_use(
        "Lane key",
        "--key",
        suggested.as_ref().map(LaneKey::as_str),
        asks,
    )?;

    match with_key(&key) {
        // The person saw no name of a lane yet, so do not use this one.
        Some(lane) => Err(ClientError::Argument(format!(
            "The key {} belongs to the lane {}. To use that lane, give --key {}.",
            lane.key, lane.name, lane.key
        ))),
        None => Ok(new_lane(&key, name)),
    }
}

fn is_named(lane: &Lane, name: &str) -> bool {
    lane.name == name || lane.key.eq_ignore_ascii_case(name)
}

fn existing(lane: &Lane) -> SelectedLane {
    SelectedLane {
        key: lane.key.clone(),
        name: lane.name.clone(),
        is_new: false,
    }
}

fn new_lane(key: &str, name: String) -> SelectedLane {
    SelectedLane {
        key: super::key(key),
        name,
        is_new: true,
    }
}

/// Without a person to ask, the suggestion is the answer.
fn ask_or_use(
    question: &str,
    flag: &str,
    suggested: Option<&str>,
    asks: bool,
) -> Result<String, ClientError> {
    if asks {
        return ask(question, suggested);
    }

    suggested.map(ToOwned::to_owned).ok_or_else(|| {
        ClientError::Argument(format!(
            "There is no suggestion for the {}. Give {flag}.",
            question.to_lowercase()
        ))
    })
}

fn create_lane(selection: &Selection, lane: &SelectedLane) -> Result<(), ClientError> {
    let request = CreateLane {
        key: lane.key.clone(),
        name: lane.name.clone(),
        description: None,
        local_agent_works: true,
    };

    // The list of the lanes already printed the notice of an actor without
    // grants.
    connection::send(selection, &request)?
        .result
        .map(|_| ())
        .map_err(ClientError::Server)
}
