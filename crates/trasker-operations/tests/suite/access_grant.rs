//! The operations for grants, and what a revoked grant leaves.

use std::{
    sync::{Barrier, Mutex},
    thread,
};

use serde_json::{Value, json};
use trasker_domain::{
    access::{Handle, Level, Scope},
    events::{EventData, EventType},
};
use trasker_operations::{
    Answer, Context, RandomIdentifiers, Sender, SystemClock,
    access::{GiveGrant, RevokeGrant, give_grant, list_grants, revoke_grant},
    events::list_events,
    fields::{FromFields, ResponseTo},
    store::Store,
    work::{create_task, release_task, show_task, take_task},
};
use trasker_protocol::{ErrorBody, ErrorClass, Grant, TaskOrKey};

use crate::common::{TestWorkspace, all_events, change_store, read, stored_changes};

const MISSING: &str = "01900000-0000-7000-8000-000000000000";

fn run<Q: FromFields>(
    workspace: &TestWorkspace,
    sender: &Sender,
    steps: fn(Context<'_>, &Sender, Q) -> Answer<ResponseTo<Q>>,
    request: &Value,
) -> Result<ResponseTo<Q>, ErrorBody> {
    steps(workspace.context(), sender, read(request).unwrap())
        .result
        .map_err(|error| error.body())
}

/// Gives a grant as the human. Without a lane, it is for the whole workspace.
fn give(workspace: &TestWorkspace, actor: &str, level: &str, lane: Option<&str>) -> Grant {
    let request = request(actor, level, lane);

    run(workspace, &workspace.human(), give_grant, &request).unwrap()
}

fn request(actor: &str, level: &str, lane: Option<&str>) -> Value {
    json!({"actor": actor, "level": level, "lane": lane, "whole_workspace": lane.is_none()})
}

fn revoke(
    workspace: &TestWorkspace,
    sender: &Sender,
    grant: &impl ToString,
) -> Result<Grant, ErrorBody> {
    let request = json!({"grant": grant.to_string()});

    run(workspace, sender, revoke_grant, &request)
}

/// The grants that the caller can list, such as `agent read ENG`.
fn listed(workspace: &TestWorkspace, sender: &Sender) -> Vec<String> {
    let page = run(workspace, sender, list_grants, &json!({})).unwrap();

    page.items.iter().map(text).collect()
}

fn text(grant: &Grant) -> String {
    let grant = serde_json::to_value(grant).unwrap();
    let scope = grant["scope"]["key"].as_str().unwrap_or("workspace");

    format!(
        "{} {} {scope}",
        grant["actor"]["handle"].as_str().unwrap(),
        grant["level"].as_str().unwrap()
    )
}

/// The types of the events of one grant that the caller can read.
fn events_of(workspace: &TestWorkspace, sender: &Sender, grant: &Grant) -> Vec<String> {
    let request = json!({"type": "grant"});
    let page = run(workspace, sender, list_events, &request).unwrap();

    page.items
        .into_iter()
        .filter(|event| event.subject.id == grant.id)
        .map(|event| event.event_type)
        .collect()
}

#[test]
fn an_admin_gives_each_level_on_a_lane_and_on_the_workspace() {
    let workspace = TestWorkspace::new();

    workspace.add_lane("ENG");

    for lane in [Some("ENG"), None] {
        for level in ["submit", "read", "comment", "work", "admin"] {
            let grant = give(&workspace, "agent", level, lane);

            assert_eq!(
                text(&grant),
                format!("agent {level} {}", lane.unwrap_or("workspace"))
            );
            assert!(!grant.revoked);
        }
    }

    let reader = workspace.test.store.reader().unwrap();
    let agent = workspace.actor(&Handle::first_agent());
    let last = reader.grants(agent).unwrap().pop().unwrap();

    assert_eq!(
        (last.level(), last.scope()),
        (Level::Admin, Scope::Workspace)
    );
    assert_eq!(
        all_events(&workspace).pop().unwrap().data,
        EventData::GrantGiven(last)
    );
}

#[test]
fn a_grant_needs_exactly_one_scope() {
    for (scope, field) in [
        (json!({}), "lane"),
        (json!({"whole_workspace": false}), "lane"),
        (json!({"lane": "ENG", "whole_workspace": true}), "lane"),
        (json!({"whole_workspace": "yes"}), "whole_workspace"),
    ] {
        let mut request = scope;

        request["actor"] = "agent".into();
        request["level"] = "read".into();

        let mistakes = read::<GiveGrant>(&request).unwrap_err();

        assert_eq!(Vec::from_iter(mistakes.fields()), [field], "{request}");
    }

    let mistakes = read::<GiveGrant>(&json!({"level": "owner"})).unwrap_err();

    assert_eq!(
        Vec::from_iter(mistakes.fields()),
        ["actor", "lane", "level"]
    );
    assert!(read::<RevokeGrant>(&json!({"grant": "agent"})).is_err());
}

#[test]
fn a_grant_needs_admin_in_its_scope() {
    let workspace = TestWorkspace::new();
    let agent = workspace.agent();
    let eng = workspace.add_lane("ENG");

    workspace.add_lane("OPS");

    let try_give = |lane| {
        run(
            &workspace,
            &agent,
            give_grant,
            &request("greg", "read", lane),
        )
        .map_err(|error| error.code)
    };

    assert_eq!(try_give(Some("ENG")).unwrap_err(), "not_found");
    workspace.give_agent(Level::Work, Scope::Workspace);

    for lane in [Some("ENG"), None] {
        assert_eq!(try_give(lane).unwrap_err(), "access_denied");
    }

    workspace.give_agent(Level::Admin, eng);

    let given = try_give(Some("ENG")).unwrap();

    assert_eq!(try_give(Some("OPS")).unwrap_err(), "access_denied");
    assert_eq!(try_give(None).unwrap_err(), "access_denied");
    assert!(revoke(&workspace, &agent, &given.id).unwrap().revoked);

    // It sees its own grant for the workspace, but only an admin there ends it.
    let own = give(&workspace, "agent", "work", None);
    let denied = revoke(&workspace, &agent, &own.id).unwrap_err();

    assert_eq!(denied.code, "access_denied");
    assert_eq!(denied.details["scope"], json!({"type": "workspace"}));
    workspace.give_agent(Level::Admin, Scope::Workspace);
    try_give(None).unwrap();
}

#[test]
fn a_second_equal_grant_changes_nothing_and_a_different_level_is_a_second_grant() {
    let workspace = TestWorkspace::new();

    workspace.add_lane("ENG");

    let read = give(&workspace, "agent", "read", Some("ENG"));
    let before = all_events(&workspace);

    assert_eq!(give(&workspace, "agent", "read", Some("ENG")), read);
    assert_eq!(all_events(&workspace), before);

    let submit = give(&workspace, "agent", "submit", Some("ENG"));

    assert_ne!(submit.id, read.id);
    assert_eq!(
        listed(&workspace, &workspace.agent()),
        ["agent read ENG", "agent submit ENG"]
    );

    // The sum of both stays after one of them ends.
    revoke(&workspace, &workspace.human(), &read.id).unwrap();
    assert_eq!(listed(&workspace, &workspace.agent()), ["agent submit ENG"]);
    assert_ne!(give(&workspace, "agent", "read", Some("ENG")).id, read.id);
}

#[test]
fn the_list_has_the_grants_of_the_caller_and_of_the_scopes_that_it_administers() {
    let workspace = TestWorkspace::new();
    let (_, builder) = workspace.add_actor("builder", "agent", &json!({}));

    for lane in ["OPS", "ENG"] {
        workspace.add_lane(lane);
        give(&workspace, "builder", "read", Some(lane));
    }

    assert_eq!(listed(&workspace, &workspace.agent()), [""; 0]);
    give(&workspace, "agent", "admin", Some("ENG"));
    give(&workspace, "agent", "work", None);

    let of_builder = ["builder read ENG", "builder read OPS"];

    assert_eq!(listed(&workspace, &builder), of_builder);
    assert_eq!(
        listed(&workspace, &workspace.agent()),
        [
            "agent work workspace",
            "agent admin ENG",
            "builder read ENG"
        ]
    );

    let all = listed(&workspace, &workspace.human());

    assert_eq!(all.len(), 5);
    assert_eq!(all.last().unwrap(), "greg admin workspace");

    let mut request = json!({"limit": 2});
    let mut in_pages = Vec::new();

    loop {
        let page = run(&workspace, &workspace.human(), list_grants, &request).unwrap();

        assert!(page.items.len() <= 2);
        in_pages.extend(page.items.iter().map(text));

        match page.next_cursor {
            Some(cursor) => request["after"] = cursor.into(),
            None => break,
        }
    }

    assert_eq!(in_pages, all);
}

#[test]
fn a_hidden_grant_looks_like_a_missing_one() {
    let workspace = TestWorkspace::new();

    workspace.add_actor("builder", "agent", &json!({}));

    for lane in ["ENG", "OPS"] {
        workspace.add_lane(lane);
    }

    let hidden = give(&workspace, "builder", "read", Some("OPS"));

    give(&workspace, "agent", "admin", Some("ENG"));
    // To read the lane is not sufficient to read its grants.
    give(&workspace, "agent", "work", Some("OPS"));

    let missing = revoke(&workspace, &workspace.agent(), &MISSING).unwrap_err();
    let refused = revoke(&workspace, &workspace.agent(), &hidden.id).unwrap_err();

    assert_eq!(missing.class, ErrorClass::NotFound);
    assert_eq!(missing.details["object"], "grant");
    assert_eq!(
        serde_json::to_string(&refused).unwrap(),
        serde_json::to_string(&missing)
            .unwrap()
            .replace(MISSING, &hidden.id.to_string())
    );
}

#[test]
fn a_revoke_keeps_both_events_for_the_actor_and_the_admins_of_the_scope() {
    let workspace = TestWorkspace::new();
    let human = workspace.human();
    let (_, builder) = workspace.add_actor("builder", "agent", &json!({}));
    let (_, other) = workspace.add_actor("other", "agent", &json!({}));

    workspace.add_lane("ENG");
    give(&workspace, "agent", "admin", Some("ENG"));
    give(&workspace, "other", "work", None);

    let grant = give(&workspace, "builder", "read", Some("ENG"));
    let revoked = revoke(&workspace, &human, &grant.id).unwrap();

    assert_eq!(
        revoked,
        Grant {
            revoked: true,
            ..grant.clone()
        }
    );

    for reader in [&builder, &workspace.agent(), &human] {
        assert_eq!(
            events_of(&workspace, reader, &grant),
            ["grant.given", "grant.revoked"]
        );
    }

    assert_eq!(events_of(&workspace, &other, &grant), [""; 0]);

    // The event says which access ended.
    let request = json!({"type": "grant.revoked", "lane": "ENG"});
    let event = &run(&workspace, &human, list_events, &request)
        .unwrap()
        .items[0];
    let changes = serde_json::to_value(&event.changes).unwrap();

    assert_eq!(
        changes["actor"],
        json!({"old": {"id": grant.actor.id}, "new": null})
    );
    assert_eq!(changes["level"], json!({"old": "read", "new": null}));
    assert_eq!(
        changes["scope"],
        json!({"old": {"type": "lane", "id": event.lanes[0].id}, "new": null})
    );
    assert_eq!(
        serde_json::from_str::<Value>(&stored_changes(&workspace, "grant.revoked")).unwrap(),
        json!({
            "actor": {"old": grant.actor.id, "new": null},
            "level": {"old": "read", "new": null},
            "scope": {"old": "lane", "new": null},
            "lane": {"old": event.lanes[0].id, "new": null},
        })
    );

    // A second revoke changes nothing.
    let before = all_events(&workspace);

    assert_eq!(revoke(&workspace, &human, &grant.id).unwrap(), revoked);
    assert_eq!(all_events(&workspace), before);

    // Its actor no longer sees the lane, so the grant could show the key.
    let hidden = revoke(&workspace, &builder, &grant.id).unwrap_err();

    assert_eq!(hidden.code, "not_found");
}

#[test]
fn a_holder_loses_its_access_with_the_next_command_and_keeps_the_task() {
    let workspace = TestWorkspace::new();
    let (human, agent) = (workspace.human(), workspace.agent());

    workspace.add_lane("ENG");

    let grant = give(&workspace, "agent", "work", Some("ENG"));
    let request = json!({"lane": "ENG", "title": "One"});

    run(&workspace, &human, create_task, &request).unwrap();

    let take = run(&workspace, &agent, take_task, &json!({"task": "ENG-1"}));
    let Ok(TaskOrKey::Task(held)) = take else {
        panic!("{take:?}");
    };

    revoke(&workspace, &human, &grant.id).unwrap();

    let release = json!({
        "task": "ENG-1",
        "expected_assignee": held.assignee.as_ref().unwrap().handle,
        "expected_assignee_session": held.assignee_session,
        "expected_taken_at": held.taken_at,
    });
    let show = json!({"task": "ENG-1"});

    assert_eq!(
        run(&workspace, &agent, release_task, &release)
            .unwrap_err()
            .code,
        "not_found"
    );
    assert_eq!(
        run(&workspace, &agent, show_task, &show).unwrap_err().code,
        "not_found"
    );
    assert_eq!(
        run(&workspace, &human, show_task, &show).unwrap().assignee,
        held.assignee
    );
    run(&workspace, &human, release_task, &release).unwrap();
}

#[test]
fn the_last_active_workspace_admin_keeps_its_grant() {
    let workspace = TestWorkspace::new();
    let human = workspace.human();
    let own = run(&workspace, &human, list_grants, &json!({}))
        .unwrap()
        .items
        .remove(0);
    let before = all_events(&workspace);
    let refused = revoke(&workspace, &human, &own.id).unwrap_err();

    assert_eq!(refused.class, ErrorClass::Refused);
    assert_eq!(refused.code, "last_one");
    assert_eq!(refused.details["object"], "grant");
    assert_eq!(all_events(&workspace), before);

    // An admin of a lane, or a different level, is not sufficient.
    workspace.add_lane("ENG");
    give(&workspace, "agent", "admin", Some("ENG"));
    give(&workspace, "agent", "work", None);
    assert_eq!(
        revoke(&workspace, &human, &own.id).unwrap_err().code,
        "last_one"
    );

    let second = give(&workspace, "agent", "admin", None);
    // No operation can deactivate an actor yet.
    let set_state = |state: &str| {
        change_store(
            &workspace,
            &format!("UPDATE actors SET state = '{state}' WHERE handle = 'agent'"),
        );
    };

    set_state("deactivated");
    assert_eq!(
        revoke(&workspace, &human, &own.id).unwrap_err().code,
        "last_one"
    );
    set_state("active");

    // The caller sees its own grant in the reply, also if this command ends its
    // access.
    assert!(revoke(&workspace, &human, &own.id).unwrap().revoked);
    assert_eq!(
        revoke(&workspace, &workspace.agent(), &second.id)
            .unwrap_err()
            .code,
        "last_one"
    );
}

#[test]
fn two_parallel_revokes_cannot_remove_the_last_two_admins() {
    for own in [true, false] {
        for _ in 0..10 {
            let workspace = TestWorkspace::new();

            give(&workspace, "agent", "admin", None);

            let grants = run(&workspace, &workspace.human(), list_grants, &json!({}))
                .unwrap()
                .items;
            let [of_agent, of_human] = &grants[..] else {
                panic!("{grants:?}");
            };
            // Each one ends its own access, or that of the other one.
            let targets = if own {
                [of_agent.id, of_human.id]
            } else {
                [of_human.id, of_agent.id]
            };
            let store: &dyn Store = &workspace.test.store;
            let start = Barrier::new(2);
            let results = Mutex::new(Vec::new());

            thread::scope(|scope| {
                for (sender, grant) in [workspace.agent(), workspace.human()]
                    .into_iter()
                    .zip(targets)
                {
                    let (start, results) = (&start, &results);

                    scope.spawn(move || {
                        let context = Context {
                            store,
                            clock: &SystemClock,
                            ids: &RandomIdentifiers,
                        };
                        let request = read(&json!({"grant": grant.to_string()})).unwrap();

                        start.wait();

                        let result = revoke_grant(context, &sender, request).result;
                        let code = result.map_or_else(|error| error.body().code, |_| "done".into());

                        results.lock().unwrap().push(code);
                    });
                }
            });

            let mut results = results.into_inner().unwrap();

            results.sort();
            // If the first one ended the access of the second one, the second one
            // cannot see the grant.
            assert_eq!(
                results,
                if own {
                    ["done", "last_one"]
                } else {
                    ["done", "not_found"]
                }
            );
        }
    }
}

#[test]
fn an_unknown_actor_and_the_system_actor_get_no_grant() {
    let workspace = TestWorkspace::new();
    let human = workspace.human();
    let try_give = |actor| {
        run(
            &workspace,
            &human,
            give_grant,
            &request(actor, "admin", None),
        )
        .unwrap_err()
    };
    let unknown = try_give("nobody");

    assert_eq!(unknown.code, "not_found");
    assert_eq!(unknown.details["object"], "actor");

    let system = try_give("system");

    assert_eq!(system.code, "invalid_value");
    assert_eq!(system.details["mistakes"][0]["field"], "actor");
    assert!(
        all_events(&workspace)
            .iter()
            .all(|event| event.data.event_type() != EventType::GrantRevoked)
    );
}
