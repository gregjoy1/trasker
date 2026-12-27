//! Sends a request to the operation that a test names by its value.

#![warn(clippy::wildcard_enum_match_arm)]

use serde_json::Value;
use trasker_operations::{
    Sender,
    access::{
        create_actor, create_token, deactivate_actor, give_grant, list_actors, list_grants,
        list_tokens, reactivate_actor, revoke_grant, revoke_token, show_actor, show_workspace,
        update_actor, update_workspace,
    },
    collaboration::{
        accept_reply, add_artifact, add_comment, archive_artifact, ask_question, edit_comment,
        list_artifacts, list_comments, list_questions, reply_to_comment, reply_to_question,
        restore_artifact, show_artifact, show_question, withdraw_question,
    },
    events::list_events,
    fields::FromFields,
    flow::{
        archive_lane, archive_status, create_lane, create_status, list_lanes, reorder_statuses,
        restore_lane, restore_status, show_lane, update_lane, update_status,
    },
    planning::{
        archive_project, create_project, list_projects, restore_project, set_project_status,
        show_project, update_project,
    },
    search,
    summary::show_summary,
    work::{
        add_relation, archive_label, assign_task, create_label, create_task, list_labels,
        list_relations, list_tasks, move_task_lane, next_task, release_task, remove_relation,
        restore_label, set_task_metadata, set_task_status, show_task, take_task, update_label,
        update_task,
    },
};
use trasker_protocol::{ErrorBody, Operation};

use crate::common::{self, Steps, TestWorkspace};

/// Gives the reply as the JSON that a caller reads. A new operation does not
/// compile without its line.
pub(crate) fn send(
    workspace: &TestWorkspace,
    sender: &Sender,
    operation: Operation,
    request: &Value,
) -> Result<Value, ErrorBody> {
    match operation {
        Operation::ActorCreate => run(workspace, sender, create_actor, request),
        Operation::ActorDeactivate => run(workspace, sender, deactivate_actor, request),
        Operation::ActorList => run(workspace, sender, list_actors, request),
        Operation::ActorReactivate => run(workspace, sender, reactivate_actor, request),
        Operation::ActorShow => run(workspace, sender, show_actor, request),
        Operation::ActorUpdate => run(workspace, sender, update_actor, request),
        Operation::ArtifactAdd => run(workspace, sender, add_artifact, request),
        Operation::ArtifactArchive => run(workspace, sender, archive_artifact, request),
        Operation::ArtifactList => run(workspace, sender, list_artifacts, request),
        Operation::ArtifactRestore => run(workspace, sender, restore_artifact, request),
        Operation::ArtifactShow => run(workspace, sender, show_artifact, request),
        Operation::CommentAdd => run(workspace, sender, add_comment, request),
        Operation::CommentEdit => run(workspace, sender, edit_comment, request),
        Operation::CommentList => run(workspace, sender, list_comments, request),
        Operation::CommentReply => run(workspace, sender, reply_to_comment, request),
        Operation::EventList => run(workspace, sender, list_events, request),
        Operation::GrantGive => run(workspace, sender, give_grant, request),
        Operation::GrantList => run(workspace, sender, list_grants, request),
        Operation::GrantRevoke => run(workspace, sender, revoke_grant, request),
        Operation::LabelArchive => run(workspace, sender, archive_label, request),
        Operation::LabelCreate => run(workspace, sender, create_label, request),
        Operation::LabelList => run(workspace, sender, list_labels, request),
        Operation::LabelRestore => run(workspace, sender, restore_label, request),
        Operation::LabelUpdate => run(workspace, sender, update_label, request),
        Operation::LaneArchive => run(workspace, sender, archive_lane, request),
        Operation::LaneCreate => run(workspace, sender, create_lane, request),
        Operation::LaneList => run(workspace, sender, list_lanes, request),
        Operation::LaneRestore => run(workspace, sender, restore_lane, request),
        Operation::LaneShow => run(workspace, sender, show_lane, request),
        Operation::LaneUpdate => run(workspace, sender, update_lane, request),
        Operation::ProjectArchive => run(workspace, sender, archive_project, request),
        Operation::ProjectCreate => run(workspace, sender, create_project, request),
        Operation::ProjectList => run(workspace, sender, list_projects, request),
        Operation::ProjectRestore => run(workspace, sender, restore_project, request),
        Operation::ProjectSetStatus => run(workspace, sender, set_project_status, request),
        Operation::ProjectShow => run(workspace, sender, show_project, request),
        Operation::ProjectUpdate => run(workspace, sender, update_project, request),
        Operation::QuestionAccept => run(workspace, sender, accept_reply, request),
        Operation::QuestionAsk => run(workspace, sender, ask_question, request),
        Operation::QuestionList => run(workspace, sender, list_questions, request),
        Operation::QuestionReply => run(workspace, sender, reply_to_question, request),
        Operation::QuestionShow => run(workspace, sender, show_question, request),
        Operation::QuestionWithdraw => run(workspace, sender, withdraw_question, request),
        Operation::RelationAdd => run(workspace, sender, add_relation, request),
        Operation::RelationList => run(workspace, sender, list_relations, request),
        Operation::RelationRemove => run(workspace, sender, remove_relation, request),
        Operation::Search => run(workspace, sender, search, request),
        Operation::StatusArchive => run(workspace, sender, archive_status, request),
        Operation::StatusCreate => run(workspace, sender, create_status, request),
        Operation::StatusReorder => run(workspace, sender, reorder_statuses, request),
        Operation::StatusRestore => run(workspace, sender, restore_status, request),
        Operation::StatusUpdate => run(workspace, sender, update_status, request),
        Operation::SummaryShow => run(workspace, sender, show_summary, request),
        Operation::TaskAssign => run(workspace, sender, assign_task, request),
        Operation::TaskCreate => run(workspace, sender, create_task, request),
        Operation::TaskList => run(workspace, sender, list_tasks, request),
        Operation::TaskNext => run(workspace, sender, next_task, request),
        Operation::TaskRelease => run(workspace, sender, release_task, request),
        Operation::TaskSetMetadata => run(workspace, sender, set_task_metadata, request),
        Operation::TaskMoveLane => run(workspace, sender, move_task_lane, request),
        Operation::TaskSetStatus => run(workspace, sender, set_task_status, request),
        Operation::TaskShow => run(workspace, sender, show_task, request),
        Operation::TaskTake => run(workspace, sender, take_task, request),
        Operation::TaskUpdate => run(workspace, sender, update_task, request),
        Operation::TokenCreate => run(workspace, sender, create_token, request),
        Operation::TokenList => run(workspace, sender, list_tokens, request),
        Operation::TokenRevoke => run(workspace, sender, revoke_token, request),
        Operation::WorkspaceShow => run(workspace, sender, show_workspace, request),
        Operation::WorkspaceUpdate => run(workspace, sender, update_workspace, request),
    }
}

fn run<Q: FromFields>(
    workspace: &TestWorkspace,
    sender: &Sender,
    steps: Steps<Q>,
    request: &Value,
) -> Result<Value, ErrorBody> {
    common::run(workspace, sender, steps, request).map(|reply| serde_json::to_value(reply).unwrap())
}
