//! The operations that make, show and rename a workspace.

use serde_json::{Value, json};
use trasker_domain::{
    access::{ActorKind, Handle, Level, Scope, TokenKind, WorkspaceName},
    events::{EventData, EventNumber},
};
use trasker_operations::{
    OperationError, Sender,
    access::{
        InitializeError, SecretHash, UpdateWorkspace, initialize, show_workspace, update_workspace,
    },
    events::list_events,
    store::Store,
};
use trasker_protocol::{ErrorBody, ErrorClass, Workspace};

use crate::common::{
    FixedClock, FixedIdentifiers, NOW, TestWorkspace, all_events, empty, initialize_store,
    initialized, read,
};

fn show(workspace: &TestWorkspace, sender: &Sender) -> Workspace {
    show_workspace(workspace.context(), sender, read(&json!({})).unwrap())
        .result
        .unwrap()
}

fn rename(workspace: &TestWorkspace, sender: &Sender, name: &str) -> Result<Workspace, ErrorBody> {
    let request = read(&json!({"name": name})).unwrap();

    update_workspace(workspace.context(), sender, request)
        .result
        .map_err(|error| error.body())
}

fn handle(text: &str) -> Handle {
    Handle::new(text).unwrap()
}

#[test]
fn a_new_workspace_has_its_first_actors_and_tokens() {
    let test = empty();
    let secrets = initialize_store(&test.store);
    let reader = test.store.reader().unwrap();

    assert_eq!(
        reader.workspace().unwrap().unwrap().name().as_str(),
        "personal"
    );

    for (name, kind) in [
        ("system", ActorKind::System),
        ("greg", ActorKind::Human),
        ("agent", ActorKind::Agent),
    ] {
        let actor = reader.actor_by_handle(&handle(name)).unwrap().unwrap();

        assert_eq!(actor.kind(), kind, "{name}");
    }

    for (secret, token_name, actor_name, kind) in [
        (&secrets.human, "human", "greg", TokenKind::Human),
        (&secrets.agent, "agent", "agent", TokenKind::Agent),
    ] {
        let hash = SecretHash::of(secret.expose());
        let token = reader.token_by_hash(&hash).unwrap().unwrap();
        let actor = reader.actor_by_handle(&handle(actor_name)).unwrap();

        assert_eq!(token.name().as_str(), token_name);
        assert_eq!(token.kind(), kind);
        assert_eq!(token.created_at(), NOW);
        assert_eq!(Some(token.actor()), actor.map(|actor| actor.id()));
    }

    assert_ne!(secrets.human.expose(), secrets.agent.expose());
}

#[test]
fn only_the_human_has_a_grant() {
    let test = initialized();
    let reader = test.store.reader().unwrap();
    let grants = |name: &str| {
        let actor = reader.actor_by_handle(&handle(name)).unwrap().unwrap();

        reader.grants(actor.id()).unwrap()
    };

    let [grant] = &grants("greg")[..] else {
        panic!("the human must have one grant");
    };

    assert_eq!(grant.level(), Level::Admin);
    assert_eq!(grant.scope(), Scope::Workspace);
    assert_eq!(grants("agent"), []);
    assert_eq!(grants("system"), []);
}

#[test]
fn a_new_workspace_has_the_starter_labels() {
    let test = initialized();
    let labels = test.store.reader().unwrap().labels().unwrap();
    let names: Vec<&str> = labels.iter().map(|label| label.name().as_str()).collect();

    assert_eq!(
        names,
        [
            "ready-for-agent",
            "wayfinder:map",
            "wayfinder:research",
            "wayfinder:prototype",
            "wayfinder:grilling",
            "wayfinder:task",
        ]
    );
}

#[test]
fn each_object_has_an_event_with_all_its_values() {
    let test = initialized();
    let reader = test.store.reader().unwrap();
    let events = reader.events_after(EventNumber::START, 100).unwrap();
    let mut labels = Vec::new();
    let mut tokens = 0;

    for event in &events {
        match &event.data {
            EventData::WorkspaceInitialized(workspace) => {
                assert_eq!(Some(workspace), reader.workspace().unwrap().as_ref());
            }
            EventData::ActorCreated(actor) => {
                let stored = reader.actor_by_handle(actor.handle()).unwrap();

                assert_eq!(Some(actor), stored.as_ref());
            }
            EventData::GrantGiven(grant) => {
                assert_eq!(
                    std::slice::from_ref(grant),
                    reader.grants(grant.actor()).unwrap()
                );
            }
            EventData::TokenCreated(token) => {
                assert_eq!(token.created_at(), NOW);
                tokens += 1;
            }
            EventData::LabelCreated(label) => labels.push(label.clone()),
            other => panic!("a new workspace does not have {other:?}"),
        }
    }

    assert_eq!(events.len(), 1 + 3 + 1 + 2 + 6);
    assert_eq!(tokens, 2);
    assert_eq!(labels, reader.labels().unwrap());
}

#[test]
fn the_system_actor_causes_the_events_without_a_token() {
    let test = initialized();
    let reader = test.store.reader().unwrap();
    let system = reader.actor_by_handle(&handle("system")).unwrap().unwrap();
    let events = reader.events_after(EventNumber::START, 100).unwrap();

    assert_ne!(events, []);

    for event in events {
        assert_eq!(event.cause.actor, system.id());
        assert_eq!(event.cause.token, None);
        assert_eq!(event.occurred_at, NOW);
    }
}

#[test]
fn a_store_has_only_one_workspace() {
    let test = initialized();
    let before = test.store.reader().unwrap().position().unwrap();
    let second = initialize(
        &test.store,
        &FixedClock(NOW),
        &FixedIdentifiers::starting_at(1_000),
        WorkspaceName::new("second").unwrap(),
        handle("anna"),
    );

    assert!(matches!(
        second,
        Err(InitializeError::AlreadyInitialized(_))
    ));
    assert_eq!(test.store.reader().unwrap().position().unwrap(), before);
}

#[test]
fn the_human_cannot_have_the_handle_of_another_first_actor() {
    for name in ["agent", "system"] {
        let test = empty();
        let refused = initialize(
            &test.store,
            &FixedClock(NOW),
            &FixedIdentifiers::starting_at(100),
            WorkspaceName::new("personal").unwrap(),
            handle(name),
        );

        assert!(
            matches!(refused, Err(InitializeError::HandleTaken(_))),
            "{name}"
        );
        assert_eq!(test.store.reader().unwrap().workspace().unwrap(), None);
    }
}

#[test]
fn the_store_does_not_contain_a_secret() {
    let test = empty();
    let secrets = initialize_store(&test.store);

    for file in std::fs::read_dir(test.directory.path()).unwrap() {
        let contents = std::fs::read(file.unwrap().path()).unwrap();

        for secret in [&secrets.human, &secrets.agent] {
            let secret = secret.expose().as_bytes();

            assert!(!contents.windows(secret.len()).any(|part| part == secret));
        }
    }
}

#[test]
fn an_actor_without_grants_reads_the_name_and_its_events() {
    let workspace = TestWorkspace::new();
    let agent = workspace.agent();
    let shown = show(&workspace, &agent);

    assert_eq!(shown.name, "personal");
    assert_eq!(shown, show(&workspace, &workspace.human()));

    let renamed = rename(&workspace, &workspace.human(), "work-2").unwrap();

    assert_eq!(
        renamed,
        Workspace {
            name: "work-2".to_owned(),
            ..shown
        }
    );
    assert_eq!(show(&workspace, &agent), renamed);

    let request = read(&json!({"type": "workspace.updated"})).unwrap();
    let events = list_events(workspace.context(), &agent, request);
    let [event] = &events.result.unwrap().items[..] else {
        panic!("a new name must have one event");
    };

    assert_eq!(event.subject.id, renamed.id);
    assert_eq!(event.lanes, []);
    assert_eq!(
        serde_json::to_value(&event.changes).unwrap(),
        json!({"name": {"old": "personal", "new": "work-2"}})
    );
}

#[test]
fn only_a_workspace_admin_changes_the_name() {
    for (level, in_lane) in [
        (None, false),
        (Some(Level::Work), false),
        (Some(Level::Admin), true),
    ] {
        let workspace = TestWorkspace::new();
        let eng = workspace.add_lane("ENG");

        if let Some(level) = level {
            workspace.give_agent(level, if in_lane { eng } else { Scope::Workspace });
        }

        let events = all_events(&workspace);

        // The same name is not an exception.
        for name in ["work", "personal"] {
            let error = rename(&workspace, &workspace.agent(), name).unwrap_err();

            assert_eq!(
                (error.class, error.code.as_str()),
                (ErrorClass::Denied, "access_denied"),
                "{level:?}"
            );
            assert_eq!(error.details["level"], "admin");
            assert_eq!(error.details["scope"], json!({"type": "workspace"}));
        }

        assert_eq!(all_events(&workspace), events);
    }

    let workspace = TestWorkspace::new();

    workspace.give_agent(Level::Admin, Scope::Workspace);

    assert_eq!(
        rename(&workspace, &workspace.agent(), "work").unwrap().name,
        "work"
    );
}

#[test]
fn the_same_name_changes_nothing() {
    let workspace = TestWorkspace::new();
    let events = all_events(&workspace);
    let renamed = rename(&workspace, &workspace.human(), "personal").unwrap();

    assert_eq!(renamed, show(&workspace, &workspace.human()));
    assert_eq!(all_events(&workspace), events);
}

#[test]
fn a_new_name_obeys_the_format() {
    let assert_code = |request: Value, code: &str| {
        let mistakes = read::<UpdateWorkspace>(&request).unwrap_err();

        assert!(mistakes.fields().contains("name"), "{request}");
        assert_eq!(OperationError::from(mistakes).body().code, code);
    };

    for name in ["", "Personal", "2work", "my work", "a--b", "../etc"] {
        assert_code(json!({"name": name}), "invalid_value");
    }

    assert_code(json!({"name": "a".repeat(33)}), "too_large");

    for request in [json!({}), json!({"name": null}), json!({"name": 7})] {
        assert_code(request, "invalid_value");
    }
}
