//! The operations that show, change, archive and restore a lane.

#![warn(clippy::wildcard_enum_match_arm)]

use serde_json::{Value, json};
use trasker_domain::access::{Level, Scope};
use trasker_operations::{
    Sender,
    access::{give_grant, revoke_grant},
    collaboration::{add_artifact, add_comment, ask_question},
    events::list_events,
    flow::{archive_lane, list_lanes, restore_lane, show_lane, update_lane},
    work::{
        add_relation, create_label, create_task, list_labels, list_relations, list_tasks,
        remove_relation, set_task_status, show_task, take_task,
    },
};
use trasker_protocol::{ErrorClass, Lane, Operation, Task};

use crate::{
    common::{TestWorkspace, all_events, full, human, read, refused, run, stored_changes},
    send::send,
};

fn add_task(workspace: &TestWorkspace, request: &Value) -> Task {
    full(human(workspace, create_task, request))
}

/// Makes the lanes `ENG` and `OPS`. `ENG` has the label `ui` and the closed tasks
/// `ENG-1`, which has the label, and `ENG-2`. `OPS` has the open task `OPS-1` and
/// the closed `OPS-2`.
fn with_tasks() -> TestWorkspace {
    let workspace = TestWorkspace::new();

    for lane in ["ENG", "OPS"] {
        workspace.add_lane(lane);
    }

    human(
        &workspace,
        create_label,
        &json!({"name": "ui", "lane": "ENG"}),
    );

    for request in [
        json!({"lane": "ENG", "title": "One", "status": "Done", "labels": ["ui"],
               "external_ref": "mail 1"}),
        json!({"lane": "ENG", "title": "Two", "status": "Canceled"}),
        json!({"lane": "OPS", "title": "Open"}),
        json!({"lane": "OPS", "title": "Closed", "status": "Done"}),
    ] {
        add_task(&workspace, &request);
    }

    workspace
}

fn archive(workspace: &TestWorkspace) -> Lane {
    human(workspace, archive_lane, &json!({"lane": "ENG"}))
}

fn keys(workspace: &TestWorkspace, sender: &Sender, request: &Value) -> Vec<String> {
    let page = run(workspace, sender, list_lanes, request).unwrap();

    page.items.into_iter().map(|lane| lane.key).collect()
}

#[test]
fn a_change_keeps_the_other_values_and_its_event_has_only_the_new_ones() {
    let workspace = TestWorkspace::new();

    workspace.add_lane("ENG");

    let update = |request: Value| {
        let mut request = request;

        request["lane"] = "ENG".into();
        human(&workspace, update_lane, &request)
    };
    let old = human(&workspace, show_lane, &json!({"lane": "ENG"}));
    let triage = old.statuses[0].id;
    let todo = old.default_status.as_ref().unwrap().id;
    let changed = update(json!({"default_status": "triage"}));

    assert_eq!(changed.default_status.as_ref().unwrap().id, triage);
    assert_eq!(
        changed,
        Lane {
            default_status: changed.default_status.clone(),
            ..old
        }
    );
    assert_eq!(
        stored_changes(&workspace, "lane.updated"),
        format!(r#"{{"default_status":{{"old":"{todo}","new":"{triage}"}}}}"#)
    );
    assert_eq!(
        add_task(&workspace, &json!({"lane": "ENG", "title": "New"}))
            .status
            .name,
        "Triage"
    );

    let changed = update(json!({"name": "Engineering", "description": "Code"}));

    assert_eq!(changed.name, "Engineering");
    assert_eq!(changed.description.as_deref(), Some("Code"));

    let events = all_events(&workspace);

    // The same values, or none.
    assert_eq!(
        update(json!({"name": "Engineering", "default_status": triage.to_string()})),
        changed
    );
    assert_eq!(update(json!({})), changed);
    assert_eq!(all_events(&workspace), events);

    assert_eq!(update(json!({"description": null})).description, None);

    let page = human(&workspace, list_events, &json!({"type": "lane.updated"}));
    let in_reply: Vec<_> = page
        .items
        .iter()
        .map(|event| serde_json::to_value(&event.changes).unwrap())
        .collect();

    assert_eq!(
        in_reply,
        [
            json!({"default_status": {
                "old": {"id": todo.to_string()},
                "new": {"id": triage.to_string()},
            }}),
            json!({
                "name": {"old": "A lane", "new": "Engineering"},
                "description": {"old": null, "new": "Code"},
            }),
            json!({"description": {"old": "Code", "new": null}}),
        ]
    );
}

#[test]
fn a_change_cannot_give_a_new_key_or_remove_a_necessary_value() {
    for (request, wrong) in [
        (json!({"lane": "ENG", "key": "WEB"}), "key"),
        (json!({"lane": "ENG", "name": null}), "name"),
        (
            json!({"lane": "ENG", "default_status": null}),
            "default_status",
        ),
    ] {
        let mistakes = read::<trasker_operations::flow::UpdateLane>(&request).unwrap_err();

        assert_eq!(Vec::from_iter(mistakes.fields()), [wrong]);
    }
}

#[test]
fn the_default_status_must_be_an_open_status_of_the_lane() {
    let workspace = TestWorkspace::new();

    workspace.add_lane("ENG");
    workspace.add_lane("OPS");

    let of_ops = human(&workspace, show_lane, &json!({"lane": "OPS"})).statuses[0].id;
    let events = all_events(&workspace);
    let update = |status: &str| {
        let request = json!({"lane": "ENG", "default_status": status});

        run(&workspace, &workspace.human(), update_lane, &request)
    };

    for closed in ["Done", "canceled"] {
        let error = refused(update(closed), "invalid_value");

        assert_eq!(error.details["mistakes"][0]["field"], "default_status");
    }

    for unknown in ["Waiting", &of_ops.to_string()] {
        let error = refused(update(unknown), "not_found");

        assert_eq!(error.details["object"], "status");
    }

    assert_eq!(all_events(&workspace), events);
}

#[test]
fn a_caller_with_only_submit_sees_a_part_of_the_lane() {
    let workspace = TestWorkspace::new();
    let eng = workspace.add_lane("ENG");
    let request = json!({"lane": "ENG", "description": "Secret"});
    let full = human(&workspace, update_lane, &request);
    let show = |lane: &str| {
        run(
            &workspace,
            &workspace.agent(),
            show_lane,
            &json!({"lane": lane}),
        )
    };
    let hidden = refused(show("ENG"), "not_found");
    let missing = refused(show("NONE"), "not_found");

    assert_eq!(hidden.message.replace("ENG", "NONE"), missing.message);

    workspace.give_agent(Level::Submit, eng);

    let part = Lane {
        description: None,
        default_status: None,
        archived: None,
        ..full.clone()
    };

    assert_eq!(show("ENG").unwrap(), part);
    archive(&workspace);
    assert_eq!(show("ENG").unwrap(), part);

    workspace.give_agent(Level::Read, eng);
    assert_eq!(show(&full.id.to_string()).unwrap().archived, Some(true));
    human(&workspace, restore_lane, &json!({"lane": "ENG"}));
    assert_eq!(show("ENG").unwrap(), full);
}

#[test]
fn a_change_of_a_lane_needs_admin_on_it() {
    let workspace = TestWorkspace::new();
    let eng = workspace.add_lane("ENG");
    let ops = workspace.add_lane("OPS");
    let agent = workspace.agent();
    let try_all = |lane: &str| {
        let request = json!({"lane": lane});

        [
            run(&workspace, &agent, update_lane, &request),
            run(&workspace, &agent, archive_lane, &request),
            run(&workspace, &agent, restore_lane, &request),
        ]
    };

    workspace.give_agent(Level::Admin, ops);

    for hidden in try_all("ENG") {
        refused(hidden, "not_found");
    }

    workspace.give_agent(Level::Submit, eng);
    workspace.give_agent(Level::Work, Scope::Workspace);

    // The access comes before the rules.
    for is_archived in [false, true] {
        if is_archived {
            archive(&workspace);
        }

        for denied in try_all("ENG") {
            let denied = refused(denied, "access_denied");

            assert_eq!(denied.details["level"], "admin");
            assert_eq!(denied.details["scope"]["key"], "ENG");
        }
    }

    for permitted in try_all("OPS") {
        assert!(permitted.is_ok(), "{permitted:?}");
    }
}

#[test]
fn a_lane_with_open_tasks_cannot_be_archived() {
    let workspace = with_tasks();
    let request = json!({"lane": "OPS"});
    let events = all_events(&workspace);
    let error = refused(
        run(&workspace, &workspace.human(), archive_lane, &request),
        "in_use",
    );

    assert_eq!(error.class, ErrorClass::Refused);
    assert_eq!(error.details["name"], "OPS");
    assert_eq!(error.details["open_tasks"], 1);
    assert_eq!(all_events(&workspace), events);

    let version = human(&workspace, show_task, &json!({"task": "OPS-1"})).version;

    human(
        &workspace,
        set_task_status,
        &json!({"task": "OPS-1", "version": version, "status": "Done"}),
    );
    assert_eq!(
        human(&workspace, archive_lane, &request).archived,
        Some(true)
    );
}

#[test]
fn an_archive_and_a_restore_have_one_event_each() {
    let workspace = with_tasks();
    let old = human(&workspace, show_lane, &json!({"lane": "ENG"}));
    let count = all_events(&workspace).len();
    let archived = archive(&workspace);

    assert_eq!(
        archived,
        Lane {
            archived: Some(true),
            ..old.clone()
        }
    );
    // A second time, nothing changes.
    assert_eq!(archive(&workspace), archived);

    for _ in 0..2 {
        assert_eq!(
            human(&workspace, restore_lane, &json!({"lane": "ENG"})),
            old
        );
    }

    let types: Vec<_> = all_events(&workspace)
        .split_off(count)
        .iter()
        .map(|event| event.data.event_type().name())
        .collect();

    assert_eq!(types, ["lane.archived", "lane.restored"]);
    assert_eq!(
        stored_changes(&workspace, "lane.archived"),
        r#"{"archived":{"old":false,"new":true}}"#
    );

    let label = human(&workspace, list_labels, &json!({"name": "ui"}));

    assert!(!label.items[0].archived);

    let request = json!({"lane": "ENG", "title": "Three", "labels": ["ui"]});

    assert_eq!(add_task(&workspace, &request).key, "ENG-3");
}

#[test]
fn only_a_request_for_archived_lanes_lists_them() {
    let workspace = with_tasks();
    let agent = workspace.agent();

    workspace.give_agent(Level::Submit, workspace.lane_scope("ENG"));
    archive(&workspace);

    let human = workspace.human();
    let all = json!({"archived": true});

    assert_eq!(keys(&workspace, &human, &json!({})), ["OPS"]);
    assert_eq!(keys(&workspace, &human, &all), ["ENG", "OPS"]);
    assert_eq!(keys(&workspace, &agent, &json!({})), [""; 0]);
    assert_eq!(keys(&workspace, &agent, &all), ["ENG"]);

    let request = json!({"archived": true, "limit": 1});
    let cursor = run(&workspace, &human, list_lanes, &request)
        .unwrap()
        .next_cursor
        .unwrap();

    refused(
        run(&workspace, &human, list_lanes, &json!({"after": cursor})),
        "cursor_mismatch",
    );
}

#[test]
fn the_closed_tasks_of_an_archived_lane_stay_readable() {
    let workspace = with_tasks();

    archive(&workspace);

    for (request, keys) in [
        (
            json!({"lane": "ENG", "closed": true}),
            &["ENG-1", "ENG-2"][..],
        ),
        (json!({"status_type": "canceled"}), &["ENG-2"]),
        (json!({"label": "ui", "closed": true}), &["ENG-1"]),
    ] {
        let page = human(&workspace, list_tasks, &request);
        let found: Vec<_> = page.items.iter().map(|task| task.key.as_str()).collect();

        assert_eq!(found, keys, "{request}");
    }

    let shown = human(&workspace, show_task, &json!({"task": "ENG-1"}));

    assert_eq!(shown.labels[0].name, "ui");
    human(&workspace, list_relations, &json!({"task": "ENG-1"}));
    human(&workspace, list_events, &json!({"lane": "ENG"}));
}

/// The requests of an operation that would change the archived lane `ENG` or its
/// contents. A new operation does not compile without them.
#[expect(
    clippy::too_many_lines,
    reason = "it is a list with one entry for each operation"
)]
fn changes_of(
    operation: Operation,
    label: &str,
    status: &str,
    comment: &str,
    question: &str,
    artifact: &str,
) -> Vec<Value> {
    match operation {
        // Queries.
        Operation::ActorList
        | Operation::ActorShow
        | Operation::ArtifactList
        | Operation::ArtifactShow
        | Operation::CommentList
        | Operation::EventList
        | Operation::GrantList
        | Operation::LabelList
        | Operation::LaneList
        | Operation::LaneShow
        | Operation::ProjectList
        | Operation::ProjectShow
        | Operation::QuestionList
        | Operation::QuestionShow
        | Operation::RelationList
        | Operation::Search
        | Operation::SummaryShow
        | Operation::TaskList
        | Operation::TaskShow
        | Operation::TokenList
        | Operation::WorkspaceShow
        // They do not change a lane that is archived already.
        | Operation::ActorCreate
        | Operation::ActorDeactivate
        | Operation::ActorReactivate
        | Operation::ActorUpdate
        | Operation::LaneArchive
        | Operation::LaneCreate
        // A project belongs to no lane.
        | Operation::ProjectArchive
        | Operation::ProjectCreate
        | Operation::ProjectRestore
        | Operation::ProjectSetStatus
        | Operation::ProjectUpdate
        | Operation::TokenCreate
        | Operation::TokenRevoke
        | Operation::WorkspaceUpdate
        // They change who can read the lane, and not the lane.
        | Operation::GrantGive
        | Operation::GrantRevoke
        // It ends the archive.
        | Operation::LaneRestore => Vec::new(),
        Operation::ArtifactAdd => [("task", "ENG-1"), ("comment", comment)]
            .map(|(parent, id)| {
                json!({parent: id, "title": "New", "uri": "https://example.com", "usage": "input"})
            })
            .into(),
        Operation::ArtifactArchive | Operation::ArtifactRestore => {
            vec![json!({"artifact": artifact})]
        }
        Operation::CommentAdd => vec![json!({"task": "ENG-1", "body": "Text"})],
        Operation::CommentEdit | Operation::CommentReply => {
            vec![json!({"comment": comment, "body": "Text"})]
        }
        Operation::QuestionAccept => vec![json!({"question": question, "reply": comment})],
        Operation::QuestionWithdraw => vec![json!({"question": question})],
        Operation::QuestionAsk => {
            vec![json!({"task": "ENG-1", "asked_actor": "agent", "body": "Text"})]
        }
        Operation::QuestionReply => vec![json!({"question": question, "body": "Text"})],
        Operation::LabelArchive | Operation::LabelRestore => vec![json!({"label": label})],
        Operation::LabelCreate => vec![json!({"name": "new", "lane": "ENG"})],
        Operation::LabelUpdate => vec![json!({"label": label, "name": "new"})],
        Operation::LaneUpdate => vec![json!({"lane": "ENG"}), json!({"lane": "ENG", "name": "New"})],
        Operation::RelationAdd => vec![
            json!({"task": "ENG-1", "type": "relates_to", "other": "ENG-2"}),
            // These need `work` on the blocked task.
            json!({"task": "ENG-1", "type": "blocked_by", "other": "OPS-1"}),
            json!({"task": "OPS-1", "type": "blocks", "other": "ENG-1"}),
        ],
        Operation::RelationRemove => {
            vec![json!({"task": "ENG-1", "type": "duplicates", "other": "ENG-2"})]
        }
        Operation::StatusArchive | Operation::StatusRestore => vec![json!({"status": status})],
        Operation::StatusCreate => {
            vec![json!({"name": "Execute", "type": "active", "lane": "ENG"})]
        }
        Operation::StatusReorder => vec![json!({"lane": "ENG", "statuses": ["Todo"]})],
        Operation::StatusUpdate => vec![json!({"status": status, "name": "New"})],
        Operation::TaskAssign => {
            vec![json!({"task": "ENG-1", "assignee": "greg", "expected_assignee": null})]
        }
        Operation::TaskCreate => vec![
            json!({"lane": "ENG", "title": "New"}),
            json!({"lane": "ENG", "title": "New", "status": "Done"}),
            // These need `work` on the other task.
            json!({"lane": "OPS", "title": "New", "status": "Done", "parent": "ENG-1"}),
            json!({"lane": "OPS", "title": "New", "blocks": ["ENG-1"]}),
        ],
        Operation::TaskMoveLane => vec![
            json!({"task": "ENG-1", "version": 1, "lane": "OPS"}),
            json!({"task": "OPS-2", "version": 1, "lane": "ENG"}),
        ],
        Operation::TaskNext => vec![json!({"lane": "ENG"}), json!({"lane": ["OPS", "ENG"]})],
        Operation::TaskRelease => vec![json!({"task": "ENG-1", "expected_assignee": null})],
        Operation::TaskSetMetadata => {
            vec![json!({"task": "ENG-1", "metadata": {"test.run": 1}})]
        }
        // No newer version helps, so the old one is not the error.
        Operation::TaskSetStatus => vec![json!({"task": "ENG-1", "version": 1, "status": "Todo"})],
        Operation::TaskTake => vec![json!({"task": "ENG-1"})],
        Operation::TaskUpdate => {
            let version = 1;

            vec![
                json!({"task": "ENG-1", "version": version, "title": "New"}),
                json!({"task": "OPS-2", "version": version, "parent": "ENG-1"}),
            ]
        }
    }
}

#[test]
fn no_command_changes_an_archived_lane_or_its_contents() {
    let workspace = with_tasks();
    let labels = human(&workspace, list_labels, &json!({"name": "ui"}));
    let label = labels.items[0].id.to_string();
    let lane = human(&workspace, show_lane, &json!({"lane": "ENG"}));
    let status = lane.statuses[0].id.to_string();
    let comment = json!({"task": "ENG-1", "body": "Before"});
    let comment = human(&workspace, add_comment, &comment).id.to_string();
    let question = json!({"task": "ENG-1", "asked_actor": "agent", "body": "Before?"});

    workspace.give_agent(Level::Comment, workspace.lane_scope("ENG"));

    let question = human(&workspace, ask_question, &question)
        .row
        .id
        .to_string();
    let artifact =
        json!({"task": "ENG-1", "title": "Before", "uri": "https://example.com", "usage": "input"});
    let artifact = human(&workspace, add_artifact, &artifact).id.to_string();

    human(
        &workspace,
        add_relation,
        &json!({"task": "ENG-1", "type": "duplicates", "other": "ENG-2"}),
    );
    archive(&workspace);

    let events = all_events(&workspace);
    let send_all = || {
        Operation::ALL
            .into_iter()
            .flat_map(|operation| {
                changes_of(operation, &label, &status, &comment, &question, &artifact)
                    .into_iter()
                    .map(move |request| (operation, request))
            })
            .map(|(operation, request)| {
                let result = send(&workspace, &workspace.human(), operation, &request);

                (format!("{operation:?} {request}"), result)
            })
            .collect::<Vec<_>>()
    };

    for (command, result) in send_all() {
        let error = result.expect_err(&command);

        assert_eq!(error.class, ErrorClass::Refused);
        assert_eq!(error.code, "archived", "{command}: {error:?}");
        assert_eq!(error.details["object"], "lane");
        assert_eq!(error.details["name"], "ENG");
    }

    assert_eq!(all_events(&workspace), events);

    human(&workspace, restore_lane, &json!({"lane": "ENG"}));

    for (command, result) in send_all() {
        let is_of_lane = result
            .err()
            .is_some_and(|error| error.code == "archived" && error.details["object"] == "lane");

        assert!(!is_of_lane, "{command} after the restore");
    }
}

#[test]
fn an_admin_gives_and_takes_away_access_to_an_archived_lane() {
    let workspace = with_tasks();
    let agent = workspace.agent();
    let (_, reviewer) = workspace.add_actor("reviewer", "agent", &json!({}));

    workspace.give_agent(Level::Admin, workspace.lane_scope("ENG"));
    archive(&workspace);

    let show = || run(&workspace, &reviewer, show_task, &json!({"task": "ENG-1"}));
    let give = |sender: &Sender, level: &str| {
        run(
            &workspace,
            sender,
            give_grant,
            &json!({"actor": "reviewer", "lane": "ENG", "level": level}),
        )
    };
    let revoke = |sender: &Sender, grant: &str| {
        run(&workspace, sender, revoke_grant, &json!({"grant": grant}))
    };

    refused(show(), "not_found");

    // An admin of only this lane is sufficient.
    let grant = give(&agent, "work").unwrap().id.to_string();

    show().unwrap();
    refused(give(&reviewer, "read"), "access_denied");
    refused(revoke(&reviewer, &grant), "access_denied");
    refused(
        run(&workspace, &reviewer, take_task, &json!({"task": "ENG-1"})),
        "archived",
    );

    assert!(revoke(&agent, &grant).unwrap().revoked);
    refused(show(), "not_found");
}

/// The rule of an archive comes after the search for the `external_ref`, so an
/// importer can repeat its work.
#[test]
fn a_repeated_import_into_an_archived_lane_finds_the_first_task() {
    let workspace = with_tasks();

    archive(&workspace);

    let request = json!({"lane": "ENG", "title": "Other", "external_ref": "mail 1"});

    assert_eq!(add_task(&workspace, &request).title, "One");
}

#[test]
fn a_task_of_a_different_lane_can_name_one_in_an_archived_lane() {
    let workspace = with_tasks();

    archive(&workspace);

    for (task, relation, other) in [
        ("OPS-1", "relates_to", "ENG-1"),
        ("ENG-1", "duplicates", "OPS-1"),
        ("OPS-1", "blocked_by", "ENG-1"),
        ("ENG-2", "blocks", "OPS-1"),
        ("OPS-1", "spawned_from", "ENG-1"),
    ] {
        let request = json!({"task": task, "type": relation, "other": other});

        human(&workspace, add_relation, &request);
        human(&workspace, remove_relation, &request);
    }

    let request = json!({
        "lane": "OPS",
        "title": "New",
        "description": "See #ENG-1",
        "blocked_by": ["ENG-2"],
        "relates_to": ["ENG-1"],
    });
    let task = add_task(&workspace, &request);
    let links = human(&workspace, list_relations, &json!({"task": task.key}));
    let links: Vec<_> = links
        .items
        .iter()
        .map(|link| serde_json::to_value(link).unwrap()["type"].clone())
        .collect();

    assert_eq!(links.len(), 3, "{links:?}");
    assert!(links.contains(&json!("mentions")));
}

#[test]
fn work_only_in_the_archived_lane_does_not_permit_a_relation() {
    let workspace = with_tasks();
    let agent = workspace.agent();
    let request = json!({"task": "OPS-1", "type": "relates_to", "other": "ENG-1"});

    workspace.give_agent(Level::Work, workspace.lane_scope("ENG"));
    workspace.give_agent(Level::Read, workspace.lane_scope("OPS"));
    human(&workspace, add_relation, &request);
    archive(&workspace);

    refused(
        run(&workspace, &agent, remove_relation, &request),
        "archived",
    );
    refused(run(&workspace, &agent, add_relation, &request), "archived");

    workspace.give_agent(Level::Work, workspace.lane_scope("OPS"));
    run(&workspace, &agent, remove_relation, &request).unwrap();
}
