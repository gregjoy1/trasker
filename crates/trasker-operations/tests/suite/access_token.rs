//! The operations for tokens.

use std::fs;

use serde_json::{Value, json};
use trasker_domain::{
    Timestamp,
    access::{Level, Scope},
};
use trasker_operations::{
    Answer, Context, OperationError, Sender,
    access::{
        CreateToken, ListTokens, RevokeToken, SecretHash, create_token, list_tokens, revoke_token,
        show_workspace,
    },
    events::list_events,
    fields::{Fields, FromFields, ResponseTo},
};
use trasker_protocol::{CreatedToken, ErrorBody, ErrorClass, Operation, Token, TokenKind};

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

fn list(workspace: &TestWorkspace, sender: &Sender) -> Vec<Token> {
    run(workspace, sender, list_tokens, &json!({}))
        .unwrap()
        .items
}

fn revoke(workspace: &TestWorkspace, sender: &Sender, token: &str) -> Result<Token, ErrorBody> {
    run(workspace, sender, revoke_token, &json!({"token": token}))
}

/// Says if a command of this sender operates.
fn operates(workspace: &TestWorkspace, sender: &Sender) -> bool {
    match run(workspace, sender, show_workspace, &json!({})) {
        Ok(_) => true,
        Err(error) => {
            assert_eq!(error.code, "token_invalid");
            false
        }
    }
}

#[test]
fn only_the_reply_to_the_command_contains_the_secret() {
    let workspace = TestWorkspace::new();
    let request =
        json!({"actor": "agent", "name": "Mail", "expires_at": "2027-02-01T09:00:00+01:00"});
    let CreatedToken { token, secret } =
        run(&workspace, &workspace.human(), create_token, &request).unwrap();

    assert_eq!(
        token,
        Token {
            id: token.id,
            name: "Mail".to_owned(),
            actor: token.actor.clone(),
            kind: TokenKind::Agent,
            created_at: "2027-01-15T08:00:00.000Z".to_owned(),
            expires_at: Some("2027-02-01T08:00:00.000Z".to_owned()),
            revoked_at: None,
            is_usable: true,
        }
    );
    assert_eq!(token.actor.handle, "agent");
    assert!(!format!("{secret:?}").contains(secret.expose()));

    let own = Sender::of_query(SecretHash::of(secret.expose()));

    assert!(operates(&workspace, &own));
    assert_eq!(list(&workspace, &own).last(), Some(&token));

    let events = run(
        &workspace,
        &own,
        list_events,
        &json!({"subject": token.id.to_string()}),
    )
    .unwrap();

    assert_eq!(events.items.len(), 1);
    assert_eq!(
        Vec::from_iter(events.items[0].changes.keys()),
        [
            "actor",
            "created_at",
            "expires_at",
            "kind",
            "name",
            "revoked_at"
        ]
    );
    assert_eq!(events.items[0].changes["name"].new, "Mail");
    assert_eq!(
        events.items[0].changes["expires_at"].new,
        "2027-02-01T08:00:00.000Z"
    );

    for file in fs::read_dir(workspace.test.directory.path()).unwrap() {
        let contents = fs::read(file.unwrap().path()).unwrap();

        assert!(!contains(&contents, secret.expose()));
    }
}

fn contains(contents: &[u8], text: &str) -> bool {
    contents
        .windows(text.len())
        .any(|part| part == text.as_bytes())
}

#[test]
fn the_admin_can_select_the_other_kind_and_the_system_gets_no_token() {
    let workspace = TestWorkspace::new();

    for (actor, values, kind, name) in [
        ("greg", json!({}), TokenKind::Human, "human"),
        ("agent", json!({}), TokenKind::Agent, "agent"),
        ("greg", json!({"kind": "agent"}), TokenKind::Agent, "agent"),
        ("agent", json!({"kind": "human"}), TokenKind::Human, "human"),
    ] {
        let (token, _) = workspace.add_token(actor, &values);

        assert_eq!((token.kind, token.name.as_str()), (kind, name));
    }

    let before = all_events(&workspace).len();

    for request in [
        json!({"actor": "system"}),
        json!({"actor": "system", "kind": "human"}),
    ] {
        let refused = run(&workspace, &workspace.human(), create_token, &request).unwrap_err();

        assert_eq!(refused.code, "invalid_value");
        assert_eq!(refused.details["mistakes"][0]["field"], "actor");
        assert_eq!(
            refused.message,
            "The request is wrong: actor is the tracker itself, and it can have no tokens. Select \
             a different actor. Correct it."
        );
    }

    let unknown = json!({"actor": "nobody"});
    let refused = run(&workspace, &workspace.human(), create_token, &unknown).unwrap_err();

    assert_eq!(refused.code, "not_found");
    assert_eq!(all_events(&workspace).len(), before);
}

#[test]
fn a_wrong_request_names_each_mistake() {
    assert_eq!(
        read::<CreateToken>(&json!({"name": "", "kind": "system", "expires_at": "2027-01-01"}))
            .unwrap_err()
            .to_string(),
        "actor is missing; name must not be empty; kind must be one of these: human, agent; \
         expires_at must be a time with an offset, such as 2026-12-31T17:00:00+01:00"
    );
    // Many tokens can have the same name.
    assert_eq!(
        read::<RevokeToken>(&json!({"token": "agent"}))
            .unwrap_err()
            .to_string(),
        "token must be the identifier of a token"
    );
}

/// The reply to a repeat could not contain the secret.
#[test]
fn only_the_command_that_makes_a_token_refuses_a_request_id() {
    let token = TestWorkspace::new().human().token;
    let fields = |operation, request: Value| {
        let mut fields = Fields::new(request.as_object().unwrap().clone());
        let sender = Sender::of_command(token, operation, &mut fields);

        (sender, fields)
    };
    let (sender, refused) = fields(
        Operation::TokenCreate,
        json!({"actor": "agent", "request_id": "one"}),
    );
    let mistakes = refused.read::<CreateToken>().unwrap_err();

    assert!(sender.request.is_none());
    assert_eq!(Vec::from_iter(mistakes.fields()), ["request_id"]);

    let (sender, accepted) = fields(
        Operation::TokenRevoke,
        json!({"token": MISSING, "request_id": "one"}),
    );

    assert!(accepted.read::<RevokeToken>().is_ok());
    assert!(sender.request.is_some());
}

#[test]
fn an_actor_sees_its_own_tokens_and_an_admin_all() {
    let workspace = TestWorkspace::new();
    let (_, mail) = workspace.add_actor("mail", "agent", &json!({}));
    let seen = |sender: &Sender| {
        list(&workspace, sender)
            .into_iter()
            .map(|token| token.actor.handle)
            .collect::<Vec<_>>()
    };

    // `admin` on a lane, and `work` on everything, are not sufficient.
    workspace.give_agent(Level::Admin, workspace.add_lane("ENG"));
    workspace.give_agent(Level::Work, Scope::Workspace);

    assert_eq!(seen(&workspace.human()), ["greg", "agent", "mail"]);
    assert_eq!(seen(&workspace.agent()), ["agent"]);
    assert_eq!(seen(&mail), ["mail"]);

    workspace.give_agent(Level::Admin, Scope::Workspace);
    assert_eq!(seen(&workspace.agent()), ["greg", "agent", "mail"]);
}

#[test]
fn the_list_comes_in_pages_from_the_oldest_token() {
    let mut workspace = TestWorkspace::new();

    for number in 1..=3 {
        workspace.set_time(Timestamp::from_unix_millis(NOW.unix_millis() + number));
        workspace.add_token("agent", &json!({"name": format!("{number}")}));
    }

    let mut request = json!({"limit": 2});
    let mut pages = Vec::new();

    loop {
        let page = run(&workspace, &workspace.agent(), list_tokens, &request).unwrap();
        let names: Vec<_> = page.items.into_iter().map(|token| token.name).collect();

        pages.push(names);

        match page.next_cursor {
            Some(cursor) => request["after"] = cursor.into(),
            None => break,
        }
    }

    assert_eq!(pages, [["agent", "1"], ["2", "3"]]);
    assert!(read::<ListTokens>(&json!({"limit": 0})).is_err());
}

#[test]
fn only_a_workspace_admin_makes_or_stops_a_token() {
    let workspace = TestWorkspace::new();
    let agent = workspace.agent();
    let own = list(&workspace, &agent)[0].id.to_string();
    let of_human = list(&workspace, &workspace.human())[0].id.to_string();

    workspace.give_agent(Level::Admin, workspace.add_lane("ENG"));
    workspace.give_agent(Level::Work, Scope::Workspace);

    let before = all_events(&workspace).len();
    let created = run(&workspace, &agent, create_token, &json!({"actor": "agent"}));

    for refused in [
        created.map(|_| ()).unwrap_err(),
        revoke(&workspace, &agent, &own).unwrap_err(),
    ] {
        assert_eq!(refused.code, "access_denied");
        assert_eq!(refused.details["level"], "admin");
        assert_eq!(refused.details["scope"], json!({"type": "workspace"}));
    }

    let hidden = revoke(&workspace, &agent, &of_human).unwrap_err();
    let missing = revoke(&workspace, &agent, MISSING).unwrap_err();

    assert_eq!(hidden.class, ErrorClass::NotFound);
    assert_eq!(
        serde_json::to_string(&hidden).unwrap(),
        serde_json::to_string(&missing)
            .unwrap()
            .replace(MISSING, &of_human)
    );
    assert_eq!(all_events(&workspace).len(), before);

    workspace.give_agent(Level::Admin, Scope::Workspace);
    run(&workspace, &agent, create_token, &json!({"actor": "greg"})).unwrap();
    revoke(&workspace, &agent, &of_human).unwrap();
    assert!(!operates(&workspace, &workspace.human()));
}

#[test]
fn a_revoked_token_does_not_operate_and_a_second_revoke_changes_nothing() {
    let mut workspace = TestWorkspace::new();
    let (token, sender) = workspace.add_token("agent", &json!({"name": "Mail"}));
    let id = token.id.to_string();

    assert!(operates(&workspace, &sender));

    let revoked = revoke(&workspace, &workspace.human(), &id).unwrap();

    assert_eq!(
        revoked,
        Token {
            revoked_at: Some("2027-01-15T08:00:00.000Z".to_owned()),
            is_usable: false,
            ..token
        }
    );
    assert!(!operates(&workspace, &sender));
    assert!(operates(&workspace, &workspace.agent()));
    assert_eq!(
        stored_changes(&workspace, "token.revoked"),
        r#"{"revoked_at":{"old":null,"new":1800000000000}}"#
    );

    // The actor of the token can also read why its token stopped.
    let request = json!({"subject": id, "type": "token.revoked"});
    let events = run(&workspace, &workspace.agent(), list_events, &request).unwrap();

    assert_eq!(
        serde_json::to_value(&events.items[0].changes).unwrap(),
        json!({"revoked_at": {"old": null, "new": "2027-01-15T08:00:00.000Z"}})
    );

    let before = all_events(&workspace).len();

    workspace.set_time(Timestamp::from_unix_millis(NOW.unix_millis() + 1));
    assert_eq!(revoke(&workspace, &workspace.human(), &id), Ok(revoked));
    assert_eq!(all_events(&workspace).len(), before);
}

#[test]
fn the_last_usable_token_of_the_workspace_admins_stays() {
    let mut workspace = TestWorkspace::new();
    let first = list(&workspace, &workspace.human())[0].id.to_string();
    let assert_refused = |workspace: &TestWorkspace| {
        let before = all_events(workspace).len();
        let refused = revoke(workspace, &workspace.human(), &first).unwrap_err();

        assert_eq!(
            (refused.class, refused.code.as_str()),
            (ErrorClass::Refused, "last_one")
        );
        assert_eq!(refused.details["object"], "token");
        assert!(refused.message.contains("First make a new token"));
        assert!(operates(workspace, &workspace.human()));
        assert_eq!(all_events(workspace).len(), before);
    };

    // The agent has a token, and is no admin.
    assert_refused(&workspace);

    let (second, _) = workspace.add_token("greg", &json!({}));

    workspace.add_token("greg", &json!({"expires_at": "2027-01-15T08:00:00.001Z"}));
    workspace.set_time(Timestamp::from_unix_millis(NOW.unix_millis() + 1));
    workspace.revoke_token(&second.id.to_string());
    assert_refused(&workspace);

    // An actor that was an admin before does not count.
    workspace.give_agent(Level::Admin, Scope::Workspace);
    workspace.revoke_all_of_agent();
    assert_refused(&workspace);

    // The token of a different admin is sufficient.
    workspace.give_agent(Level::Admin, Scope::Workspace);

    let revoked = revoke_token(
        workspace.context(),
        &workspace.human(),
        read(&json!({"token": first})).unwrap(),
    );

    assert!(!revoked.result.unwrap().is_usable);

    let refused = list_tokens(
        workspace.context(),
        &workspace.human(),
        ListTokens::default(),
    );

    assert!(matches!(
        refused.result,
        Err(OperationError::TokenInvalid(_))
    ));
}
