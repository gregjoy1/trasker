//! The operations for lanes, and the steps that all operations share.

use rusqlite::Connection;
use serde_json::{Value, json};
use trasker_domain::{
    LaneId, Name, Summary,
    access::{Level, Scope, TokenKind},
    events::{Event, EventData},
    flow::LaneKey,
};
use trasker_operations::{
    Answer, Credentials, OperationError,
    access::SecretHash,
    fields::{Fields, Mistakes},
    flow::{CreateLane, ListLanes, create_lane, list_lanes},
    store::Store,
};
use trasker_protocol::{ErrorClass, Lane, Page, StatusType};

use crate::common::{NOW, TestWorkspace, path};

fn create(workspace: &TestWorkspace, credentials: &Credentials, key: &str) -> Answer<Lane> {
    create_with(workspace, credentials, key, false)
}

fn create_with(
    workspace: &TestWorkspace,
    credentials: &Credentials,
    key: &str,
    local_agent_works: bool,
) -> Answer<Lane> {
    let request = CreateLane {
        key: LaneKey::new(key).unwrap(),
        name: Name::new("Shop").unwrap(),
        description: Some(Summary::new("The web shop").unwrap()),
        local_agent_works,
    };

    create_lane(workspace.context(), credentials, request)
}

fn list(workspace: &TestWorkspace, credentials: &Credentials) -> Answer<Page<Lane>> {
    list_lanes(workspace.context(), credentials, ListLanes {})
}

fn keys(answer: Answer<Page<Lane>>) -> Vec<String> {
    let page = answer.result.unwrap();

    assert_eq!(page.next_cursor, None);

    page.items.into_iter().map(|lane| lane.key).collect()
}

fn all_events(workspace: &TestWorkspace) -> Vec<Event> {
    let reader = workspace.test.store.reader().unwrap();

    reader
        .events_after(trasker_domain::events::EventNumber::START, 1_000)
        .unwrap()
}

/// Runs a change that no operation can make yet.
fn change_store(workspace: &TestWorkspace, sql: &str) {
    Connection::open(path(&workspace.test.directory))
        .unwrap()
        .execute_batch(sql)
        .unwrap();
}

#[test]
fn a_new_lane_has_the_default_statuses_and_starts_in_todo() {
    let workspace = TestWorkspace::new();
    let lane = create(&workspace, &workspace.human(), "SHOP")
        .result
        .unwrap();
    let statuses: Vec<_> = lane
        .statuses
        .iter()
        .map(|status| (status.name.as_str(), status.status_type))
        .collect();

    assert_eq!(lane.key, "SHOP");
    assert_eq!(lane.name, "Shop");
    assert_eq!(lane.description.as_deref(), Some("The web shop"));
    assert_eq!(lane.default_status.as_ref().unwrap().name, "Todo");
    assert_eq!(
        statuses,
        [
            ("Triage", StatusType::Triage),
            ("Backlog", StatusType::Backlog),
            ("Todo", StatusType::Todo),
            ("In Progress", StatusType::Active),
            ("In Review", StatusType::Review),
            ("Done", StatusType::Done),
            ("Canceled", StatusType::Canceled),
        ]
    );

    let page = list(&workspace, &workspace.human()).result.unwrap();

    assert_eq!(page.items, [lane]);
}

#[test]
fn the_events_of_a_new_lane_have_all_its_values_and_its_cause() {
    let workspace = TestWorkspace::new();
    let before = all_events(&workspace).len();

    create(&workspace, &workspace.human(), "SHOP")
        .result
        .unwrap();

    let events = all_events(&workspace).split_off(before);
    let reader = workspace.test.store.reader().unwrap();
    let lane = reader
        .lane_by_key(&LaneKey::new("SHOP").unwrap())
        .unwrap()
        .unwrap();
    let mut expected = vec![EventData::LaneCreated(lane.clone())];

    expected.extend(
        reader
            .lane_statuses(lane.id())
            .unwrap()
            .into_iter()
            .map(EventData::StatusCreated),
    );
    assert_eq!(expected.len(), 1 + 7);

    let token = reader
        .token_by_hash(&workspace.human().token)
        .unwrap()
        .unwrap();

    for event in &events {
        assert_eq!(event.data.lanes(), [lane.id()]);
        assert_eq!(event.occurred_at, NOW);
        assert_eq!(event.cause.actor, token.actor());
        assert_eq!(event.cause.token, Some((token.id(), TokenKind::Human)));
        assert_eq!(event.cause.session, workspace.human().session);
    }

    let data: Vec<_> = events.into_iter().map(|event| event.data).collect();

    assert_eq!(data, expected);
}

#[test]
fn a_new_lane_gives_the_local_agent_work_only_on_request() {
    let workspace = TestWorkspace::new();

    create(&workspace, &workspace.human(), "ENG")
        .result
        .unwrap();
    assert_eq!(keys(list(&workspace, &workspace.agent())), [""; 0]);

    let lane = create_with(&workspace, &workspace.human(), "SHOP", true)
        .result
        .unwrap();
    let last = all_events(&workspace).pop().unwrap();
    let reader = workspace.test.store.reader().unwrap();
    let agent = reader
        .token_by_hash(&workspace.agent().token)
        .unwrap()
        .unwrap()
        .actor();
    let grants = reader.grants(agent).unwrap();
    let [grant] = &grants[..] else {
        panic!("the agent must have one grant");
    };

    assert_eq!(grant.level(), Level::Work);
    assert_eq!(grant.scope(), Scope::Lane(LaneId::new(lane.id)));
    assert_eq!(last.data, EventData::GrantGiven(grant.clone()));
    assert_eq!(keys(list(&workspace, &workspace.agent())), ["SHOP"]);
}

#[test]
fn an_event_records_the_kind_of_the_token_and_not_of_the_actor() {
    let workspace = TestWorkspace::new();

    workspace.give_agent(Level::Admin, Scope::Workspace);

    for (kind, name) in [(TokenKind::Agent, "agent"), (TokenKind::Human, "human")] {
        change_store(
            &workspace,
            &format!("UPDATE tokens SET kind = '{name}' WHERE name = 'agent'"),
        );
        create(&workspace, &workspace.agent(), &name.to_uppercase())
            .result
            .unwrap();

        let last = all_events(&workspace).pop().unwrap();

        assert_eq!(last.cause.token.unwrap().1, kind);
    }
}

#[test]
fn a_key_is_never_used_again() {
    let workspace = TestWorkspace::new();

    create(&workspace, &workspace.human(), "SHOP")
        .result
        .unwrap();

    let before = all_events(&workspace);
    let error = create(&workspace, &workspace.human(), "SHOP")
        .result
        .unwrap_err();
    let body = error.body();

    assert!(matches!(error, OperationError::LaneKeyTaken(_)));
    assert_eq!(
        (body.class, body.code.as_str()),
        (ErrorClass::Refused, "name_taken")
    );
    assert_eq!(all_events(&workspace), before);
}

/// After an error, the caller can repeat the command. Thus an error must never
/// come from a command that is saved.
#[test]
fn a_command_whose_reply_cannot_be_read_saves_nothing() {
    let workspace = TestWorkspace::new();
    let before = all_events(&workspace).len();

    change_store(
        &workspace,
        "CREATE TRIGGER damage AFTER INSERT ON statuses BEGIN
             UPDATE statuses SET type = 'wrong' WHERE id = NEW.id;
         END",
    );

    let error = create(&workspace, &workspace.human(), "SHOP")
        .result
        .unwrap_err();

    assert!(matches!(error, OperationError::Store(_)), "{error}");
    assert_eq!(all_events(&workspace).len(), before);

    change_store(&workspace, "DROP TRIGGER damage");
    create(&workspace, &workspace.human(), "SHOP")
        .result
        .unwrap();
}

#[test]
fn a_new_lane_needs_admin_on_the_workspace() {
    let workspace = TestWorkspace::new();
    let lane = create(&workspace, &workspace.human(), "SHOP")
        .result
        .unwrap();
    let before = keys(list(&workspace, &workspace.human()));

    workspace.give_agent(Level::Work, Scope::Workspace);
    workspace.give_agent(Level::Admin, Scope::Lane(LaneId::new(lane.id)));

    // The key exists, but the access comes before the rules.
    for key in ["ENG", "SHOP"] {
        let error = create(&workspace, &workspace.agent(), key)
            .result
            .unwrap_err();
        let body = error.body();

        assert_eq!(
            (body.class, body.code.as_str()),
            (ErrorClass::Denied, "access_denied")
        );
        assert_eq!(body.details["level"], "admin");
        assert_eq!(body.details["scope"], json!({"type": "workspace"}));
        assert!(body.message.contains("admin on the workspace"));

        for suggestion in ["--as", "human", "token"] {
            assert!(!body.message.contains(suggestion), "{}", body.message);
        }
    }

    assert_eq!(keys(list(&workspace, &workspace.human())), before);

    workspace.give_agent(Level::Admin, Scope::Workspace);
    assert!(create(&workspace, &workspace.agent(), "ENG").result.is_ok());
}

#[test]
fn an_actor_without_grants_learns_it_from_each_reply() {
    let workspace = TestWorkspace::new();
    let lane = create(&workspace, &workspace.human(), "SHOP")
        .result
        .unwrap();

    let refused = create(&workspace, &workspace.agent(), "ENG");
    let listed = list(&workspace, &workspace.agent());

    assert!(refused.result.is_err());
    assert!(refused.has_no_grants);
    assert!(listed.has_no_grants);
    assert_eq!(keys(listed), [""; 0]);
    assert!(!list(&workspace, &workspace.human()).has_no_grants);

    workspace.give_agent(Level::Submit, Scope::Lane(LaneId::new(lane.id)));
    assert!(!list(&workspace, &workspace.agent()).has_no_grants);
}

#[test]
fn the_list_has_only_the_lanes_that_the_caller_can_read_by_key() {
    let workspace = TestWorkspace::new();
    let [web, eng, _ops] = ["WEB", "ENG", "OPS"].map(|key| {
        let lane = create(&workspace, &workspace.human(), key).result.unwrap();

        Scope::Lane(LaneId::new(lane.id))
    });

    assert_eq!(
        keys(list(&workspace, &workspace.human())),
        ["ENG", "OPS", "WEB"]
    );

    workspace.give_agent(Level::Read, web);
    assert_eq!(keys(list(&workspace, &workspace.agent())), ["WEB"]);

    workspace.give_agent(Level::Submit, eng);

    let page = list(&workspace, &workspace.agent()).result.unwrap();
    let [eng, web] = &page.items[..] else {
        panic!("the agent must see two lanes");
    };

    assert_eq!((eng.key.as_str(), eng.name.as_str()), ("ENG", "Shop"));
    assert_eq!(eng.statuses.len(), 7);
    assert_eq!(eng.description, None);
    assert_eq!(eng.default_status, None);
    assert!(web.description.is_some() && web.default_status.is_some());
}

#[test]
fn a_token_that_does_not_operate_is_refused() {
    let workspace = TestWorkspace::new();
    let unknown = Credentials {
        token: SecretHash::of("trasker_wrong"),
        session: None,
    };
    let refused = |credentials: &Credentials| {
        let created = create(&workspace, credentials, "ENG");
        let listed = list(&workspace, credentials);

        for error in [created.result.unwrap_err(), listed.result.unwrap_err()] {
            assert!(matches!(error, OperationError::TokenInvalid(_)));
            assert_eq!(error.body().class, ErrorClass::Unauthenticated);
        }
    };

    refused(&unknown);

    for (column, value) in [("revoked_at", "1"), ("expires_at", "1800000000000")] {
        change_store(&workspace, &format!("UPDATE tokens SET {column} = {value}"));
        refused(&workspace.human());
        change_store(&workspace, &format!("UPDATE tokens SET {column} = NULL"));
    }

    change_store(&workspace, "UPDATE actors SET state = 'deactivated'");
    refused(&workspace.human());
}

#[test]
fn a_query_gives_the_position_that_it_read() {
    let workspace = TestWorkspace::new();
    let position = workspace.test.store.reader().unwrap().position().unwrap();

    assert_eq!(
        list(&workspace, &workspace.human()).position,
        Some(position)
    );
}

fn read(request: &Value) -> Result<CreateLane, Mistakes> {
    Fields::new(request.as_object().unwrap().clone()).read()
}

#[test]
fn a_request_gets_all_its_format_mistakes_together() {
    let mistakes = read(&json!({
        "key": "shop",
        "description": 7,
        "local_agent_works": "yes",
        "colour": "red",
        "size": null,
    }))
    .unwrap_err();

    assert_eq!(
        Vec::from_iter(mistakes.fields()),
        [
            "colour",
            "description",
            "key",
            "local_agent_works",
            "name",
            "size"
        ]
    );

    let body = OperationError::from(mistakes).body();

    assert_eq!(
        (body.class, body.code.as_str()),
        (ErrorClass::Invalid, "invalid_value")
    );
    assert_eq!(
        body.details["mistakes"][0],
        json!({"field": "key", "problem": "must start with an uppercase letter"})
    );
}

#[test]
fn a_text_above_its_limit_gives_the_limit_and_the_size() {
    let error = read(&json!({"key": "SHOP", "name": "a".repeat(101)})).unwrap_err();
    let body = OperationError::from(error).body();

    assert_eq!(body.code, "too_large");
    assert_eq!(
        body.details["mistakes"],
        json!([{
            "field": "name",
            "problem": "has 101 characters, and the maximum is 100",
            "limit": 100,
            "actual": 101,
        }])
    );
}

#[test]
fn an_optional_value_can_be_absent_or_null() {
    for request in [
        json!({"key": "SHOP", "name": "Shop"}),
        json!({"key": "SHOP", "name": "Shop", "description": null, "local_agent_works": null}),
    ] {
        let request = read(&request).unwrap();

        assert_eq!(request.description, None);
        assert!(!request.local_agent_works);
    }
}
