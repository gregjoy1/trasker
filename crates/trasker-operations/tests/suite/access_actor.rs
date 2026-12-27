//! The operations for actors.

use serde_json::{Value, json};
use trasker_domain::{
    Timestamp,
    access::{Level, Scope},
    events::{EventData, EventType},
};
use trasker_operations::{
    Answer, Context, Sender,
    access::{
        CreateActor, UpdateActor, create_actor, deactivate_actor, list_actors, list_tokens,
        reactivate_actor, show_actor, update_actor,
    },
    events::list_events,
    fields::{FromFields, ResponseTo},
    flow::list_lanes,
    store::Store,
};
use trasker_protocol::{Actor, ActorKind, ActorState, ErrorBody, ErrorClass, Origin};

use crate::common::{NOW, TestWorkspace, all_events, read, stored_changes};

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

/// Makes an actor as the human.
fn create(workspace: &TestWorkspace, request: &Value) -> Result<Actor, ErrorBody> {
    run(workspace, &workspace.human(), create_actor, request)
}

fn show(workspace: &TestWorkspace, sender: &Sender, actor: &str) -> Actor {
    run(workspace, sender, show_actor, &json!({"actor": actor})).unwrap()
}

/// The types of the events after the first ones.
fn types_after(workspace: &TestWorkspace, before: usize) -> Vec<EventType> {
    all_events(workspace)[before..]
        .iter()
        .map(|event| event.data.event_type())
        .collect()
}

#[test]
fn a_new_human_gets_work_on_the_workspace_and_a_new_agent_nothing() {
    let workspace = TestWorkspace::new();
    let before = all_events(&workspace).len();
    let anna = create(
        &workspace,
        &json!({"handle": "anna", "kind": "human", "display_name": "Anna Lee"}),
    )
    .unwrap();

    assert_eq!(
        anna,
        Actor {
            id: anna.id,
            handle: "anna".to_owned(),
            display_name: "Anna Lee".to_owned(),
            kind: ActorKind::Human,
            origin: Some(Origin::Internal),
            state: Some(ActorState::Active),
        }
    );
    assert_eq!(
        types_after(&workspace, before),
        [EventType::ActorCreated, EventType::GrantGiven]
    );

    let last = all_events(&workspace).pop().unwrap();
    let EventData::GrantGiven(grant) = &last.data else {
        panic!("the last event must be the first grant");
    };

    assert_eq!(grant.actor().as_uuid(), anna.id);
    assert_eq!(
        (grant.level(), grant.scope()),
        (Level::Work, Scope::Workspace)
    );

    let reader = workspace.test.store.reader().unwrap();

    assert_eq!(
        reader.grants(grant.actor()).unwrap(),
        std::slice::from_ref(grant)
    );

    let before = all_events(&workspace).len();
    let builder = create(&workspace, &json!({"handle": "builder", "kind": "agent"})).unwrap();

    assert_eq!(builder.display_name, "builder");
    assert_eq!(builder.kind, ActorKind::Agent);
    assert_eq!(types_after(&workspace, before), [EventType::ActorCreated]);
}

#[test]
fn a_handle_never_belongs_to_a_second_actor() {
    let workspace = TestWorkspace::new();

    create(&workspace, &json!({"handle": "anna", "kind": "human"})).unwrap();

    let before = all_events(&workspace).len();

    for handle in ["anna", "greg", "agent", "system"] {
        let refused = create(&workspace, &json!({"handle": handle, "kind": "agent"})).unwrap_err();

        assert_eq!(refused.class, ErrorClass::Refused);
        assert_eq!(refused.code, "name_taken");
        assert_eq!(refused.details["object"], "actor");
        assert_eq!(refused.details["handle"], handle);
    }

    assert_eq!(all_events(&workspace).len(), before);
}

#[test]
fn a_wrong_request_names_each_mistake() {
    for (request, problem) in [
        (
            json!({"handle": "Anna", "kind": "system", "origin": "internal"}),
            "handle must start with a lowercase letter; kind must be one of these: human, agent; \
             origin must be one of these: external",
        ),
        (json!({}), "handle is missing; kind is missing"),
        (
            json!({"handle": "anna", "kind": "human", "display_name": ""}),
            "display_name must not be empty",
        ),
    ] {
        assert_eq!(
            read::<CreateActor>(&request).unwrap_err().to_string(),
            problem
        );
    }

    for (request, problem) in [
        (
            json!({"actor": "anna", "display_name": null}),
            "display_name cannot be removed",
        ),
        (
            json!({"actor": "anna", "handle": "anne"}),
            "handle is not known",
        ),
        (
            json!({"actor": "anna", "origin": "external"}),
            "origin is not known",
        ),
    ] {
        assert_eq!(
            read::<UpdateActor>(&request).unwrap_err().to_string(),
            problem
        );
    }
}

#[test]
fn an_update_changes_only_the_display_name() {
    let workspace = TestWorkspace::new();
    let human = workspace.human();
    let request = json!({"handle": "importer", "kind": "agent", "origin": "external"});
    let importer = create(&workspace, &request).unwrap();
    let update = |actor: &str, values: Value| {
        let mut request = values;

        request["actor"] = actor.into();
        run(&workspace, &human, update_actor, &request).unwrap()
    };
    let changed = update("importer", json!({"display_name": "Mail"}));

    assert_eq!(
        changed,
        Actor {
            display_name: "Mail".to_owned(),
            ..importer.clone()
        }
    );
    assert_eq!(
        stored_changes(&workspace, "actor.updated"),
        r#"{"display_name":{"old":"importer","new":"Mail"}}"#
    );

    let events = run(
        &workspace,
        &human,
        list_events,
        &json!({"subject": "importer", "type": "actor.updated"}),
    )
    .unwrap()
    .items;

    assert_eq!(
        serde_json::to_value(&events[0].changes).unwrap(),
        json!({"display_name": {"old": "importer", "new": "Mail"}})
    );

    let before = all_events(&workspace).len();

    assert_eq!(update("importer", json!({"display_name": "Mail"})), changed);
    assert_eq!(update("importer", json!({})), changed);
    assert_eq!(all_events(&workspace).len(), before);

    let id = importer.id.to_string();

    assert_eq!(
        update(&id, json!({"display_name": "Post"})).display_name,
        "Post"
    );
    assert_eq!(show(&workspace, &human, &id).display_name, "Post");
}

#[test]
fn only_a_workspace_admin_creates_or_changes_an_actor() {
    let workspace = TestWorkspace::new();
    let agent = workspace.agent();
    let lane = workspace.add_lane("ENG");
    let create = json!({"handle": "anna", "kind": "human"});
    // Not even its own name.
    let update = json!({"actor": "agent", "display_name": "Builder"});
    let own = json!({"actor": "agent"});
    let assert_denied = || {
        let before = all_events(&workspace).len();

        for refused in [
            run(&workspace, &agent, create_actor, &create),
            run(&workspace, &agent, update_actor, &update),
            run(&workspace, &agent, deactivate_actor, &own),
            run(&workspace, &agent, reactivate_actor, &own),
        ] {
            let refused = refused.unwrap_err();

            assert_eq!(refused.code, "access_denied");
            assert_eq!(refused.details["level"], "admin");
            assert_eq!(refused.details["scope"], json!({"type": "workspace"}));
        }

        assert_eq!(all_events(&workspace).len(), before);
    };

    assert_denied();
    workspace.give_agent(Level::Admin, lane);
    workspace.give_agent(Level::Work, Scope::Workspace);
    assert_denied();

    workspace.give_agent(Level::Admin, Scope::Workspace);
    run(&workspace, &agent, create_actor, &create).unwrap();
    run(&workspace, &agent, update_actor, &update).unwrap();
}

#[test]
fn each_actor_knows_the_names_of_all_and_only_its_own_other_values() {
    let workspace = TestWorkspace::new();
    let (_, importer) = workspace.add_actor("importer", "agent", &json!({"origin": "external"}));
    let list = |sender: &Sender| {
        run(&workspace, sender, list_actors, &json!({}))
            .unwrap()
            .items
    };
    let all = list(&workspace.human());
    let handles: Vec<_> = all.iter().map(|actor| actor.handle.as_str()).collect();

    assert_eq!(handles, ["agent", "greg", "importer", "system"]);
    assert_eq!(all[2].origin, Some(Origin::External));
    assert!(
        all.iter()
            .all(|actor| actor.state == Some(ActorState::Active))
    );

    // None of the two has a grant.
    for (sender, own) in [(workspace.agent(), "agent"), (importer, "importer")] {
        let expected: Vec<_> = all
            .iter()
            .cloned()
            .map(|actor| {
                if actor.handle == own {
                    return actor;
                }

                Actor {
                    origin: None,
                    state: None,
                    ..actor
                }
            })
            .collect();

        assert_eq!(list(&sender), expected);

        for actor in &expected {
            assert_eq!(show(&workspace, &sender, &actor.handle), *actor);
            assert_eq!(show(&workspace, &sender, &actor.id.to_string()), *actor);
        }
    }
}

#[test]
fn the_list_comes_in_pages_by_handle() {
    let workspace = TestWorkspace::new();

    for handle in ["zoe", "anna", "ann"] {
        create(&workspace, &json!({"handle": handle, "kind": "human"})).unwrap();
    }

    let mut request = json!({"limit": 2});
    let mut pages = Vec::new();

    loop {
        let page = run(&workspace, &workspace.agent(), list_actors, &request).unwrap();
        let handles: Vec<_> = page.items.into_iter().map(|actor| actor.handle).collect();

        pages.push(handles);

        match page.next_cursor {
            Some(cursor) => request["after"] = cursor.into(),
            None => break,
        }
    }

    assert_eq!(
        pages,
        [["agent", "ann"], ["anna", "greg"], ["system", "zoe"]]
    );
}

#[test]
fn an_unknown_actor_is_not_found() {
    let workspace = TestWorkspace::new();

    for actor in ["anna", MISSING] {
        let request = json!({"actor": actor, "display_name": "Anna"});

        for error in [
            run(
                &workspace,
                &workspace.agent(),
                show_actor,
                &json!({"actor": actor}),
            ),
            run(&workspace, &workspace.human(), update_actor, &request),
            run(
                &workspace,
                &workspace.human(),
                deactivate_actor,
                &json!({"actor": actor}),
            ),
            run(
                &workspace,
                &workspace.human(),
                reactivate_actor,
                &json!({"actor": actor}),
            ),
        ] {
            let error = error.unwrap_err();

            assert_eq!(error.code, "not_found");
            assert_eq!(error.details["object"], "actor");
            assert_eq!(error.details["name"], actor);
        }
    }
}

/// Otherwise an importer with much access could make an actor that hides where
/// its texts come from.
#[test]
fn the_actors_of_an_external_actor_are_external() {
    let workspace = TestWorkspace::new();
    let (importer, sender) =
        workspace.add_actor("importer", "agent", &json!({"origin": "external"}));

    workspace.give(importer, Level::Admin, Scope::Workspace);

    let request = json!({"handle": "helper", "kind": "agent"});
    let helper = run(&workspace, &sender, create_actor, &request).unwrap();

    assert_eq!(helper.origin, Some(Origin::External));
}

#[test]
fn a_state_changes_with_one_event_and_a_repeat_changes_nothing() {
    let workspace = TestWorkspace::new();
    let human = workspace.human();
    let active = show(&workspace, &human, "agent");
    let request = json!({"actor": "agent"});
    let deactivate = || run(&workspace, &human, deactivate_actor, &request).unwrap();
    let reactivate = || run(&workspace, &human, reactivate_actor, &request).unwrap();
    let before = all_events(&workspace).len();
    let deactivated = Actor {
        state: Some(ActorState::Deactivated),
        ..active.clone()
    };

    assert_eq!(reactivate(), active);
    assert_eq!(all_events(&workspace).len(), before);

    for _ in 0..2 {
        assert_eq!(deactivate(), deactivated);
        assert_eq!(
            types_after(&workspace, before),
            [EventType::ActorDeactivated]
        );
    }

    let listed = run(&workspace, &human, list_actors, &json!({})).unwrap();

    assert_eq!(listed.items[0], deactivated);

    for _ in 0..2 {
        assert_eq!(reactivate(), active);
        assert_eq!(
            types_after(&workspace, before),
            [EventType::ActorDeactivated, EventType::ActorReactivated]
        );
    }

    for (event_type, old, new) in [
        ("actor.deactivated", "active", "deactivated"),
        ("actor.reactivated", "deactivated", "active"),
    ] {
        let changes = json!({"state": {"old": old, "new": new}});
        let request = json!({"subject": "agent", "type": event_type});
        // The actor can also read why its tokens stopped.
        let events = run(&workspace, &workspace.agent(), list_events, &request).unwrap();

        assert_eq!(
            serde_json::to_value(&events.items[0].changes).unwrap(),
            changes
        );
        assert_eq!(
            serde_json::from_str::<Value>(&stored_changes(&workspace, event_type)).unwrap(),
            changes
        );
    }
}

#[test]
fn a_deactivated_actor_has_no_access_until_an_admin_reactivates_it() {
    let mut workspace = TestWorkspace::new();
    let lane = workspace.add_lane("ENG");
    let ops = workspace.add_lane("OPS");

    workspace.give_agent(Level::Work, lane);

    let (_, second) = workspace.add_token("agent", &json!({}));
    let (stopped, revoked) = workspace.add_token("agent", &json!({}));
    let limit = json!({"expires_at": "2027-01-15T08:00:00.001Z"});
    let (_, expired) = workspace.add_token("agent", &limit);
    let lanes = |workspace: &TestWorkspace, sender: &Sender| {
        run(workspace, sender, list_lanes, &json!({}))
            .map(|page| {
                page.items
                    .into_iter()
                    .map(|lane| lane.key)
                    .collect::<Vec<_>>()
            })
            .map_err(|error| error.code)
    };
    let invalid = Err("token_invalid".to_owned());

    workspace.deactivate("agent");

    for sender in [&workspace.agent(), &second, &revoked, &expired] {
        assert_eq!(lanes(&workspace, sender), invalid);
    }

    let tokens = run(&workspace, &workspace.human(), list_tokens, &json!({}));

    for token in tokens.unwrap().items {
        assert_eq!(token.is_usable, token.actor.handle == "greg");
    }

    // An admin can also change the access while the actor is deactivated.
    workspace.revoke_token(&stopped.id.to_string());
    workspace.revoke_all_of_agent();
    workspace.give_agent(Level::Read, ops);
    workspace.set_time(Timestamp::from_unix_millis(NOW.unix_millis() + 1));
    assert_eq!(lanes(&workspace, &second), invalid);
    workspace.reactivate("agent");

    for sender in [&workspace.agent(), &second] {
        assert_eq!(lanes(&workspace, sender), Ok(vec!["OPS".to_owned()]));
    }

    for sender in [&revoked, &expired] {
        assert_eq!(lanes(&workspace, sender), invalid);
    }
}

#[test]
fn the_system_actor_cannot_be_deactivated() {
    let workspace = TestWorkspace::new();
    let human = workspace.human();
    let before = all_events(&workspace).len();
    let request = json!({"actor": "system"});
    let refused = run(&workspace, &human, deactivate_actor, &request).unwrap_err();

    assert_eq!(refused.code, "invalid_value");
    assert_eq!(refused.details["mistakes"][0]["field"], "actor");
    assert_eq!(all_events(&workspace).len(), before);
    assert_eq!(
        show(&workspace, &human, "system").state,
        Some(ActorState::Active)
    );
}
