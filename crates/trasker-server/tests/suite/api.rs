use serde_json::{Value, json};
use trasker_protocol::{Method, Operation};

use crate::home::{Home, Server};

const VERSION: &str = env!("CARGO_PKG_VERSION");

#[test]
fn the_state_of_the_server_needs_no_token() {
    let home = Home::new();

    home.init("personal");

    let reply = home.serve("personal").get("/v1/server");

    assert_eq!(reply.status, 200);
    assert_eq!(
        reply.body,
        serde_json::json!({"version": VERSION, "api_version": 1, "ready": true})
    );
}

#[test]
fn each_other_route_refuses_a_request_without_a_token() {
    let home = Home::new();

    home.init("personal");

    let server = home.serve("personal");

    for (method, path) in [
        ("GET", "/v1/tasks"),
        ("POST", "/v1/tasks/create"),
        ("POST", "/v1/server"),
        ("GET", "/v1/server/stop"),
        ("GET", "/"),
    ] {
        for headers in [
            &[][..],
            &[("Authorization", "Bearer ")],
            &[("Authorization", "Basic abc")],
        ] {
            let reply = server.request(method, path, headers);

            assert_eq!(reply.status, 401, "{method} {path} {headers:?}");
            assert_eq!(reply.error_code(), Some("token_invalid"));
            assert_eq!(reply.body["error"]["class"], "unauthenticated");
        }
    }
}

#[test]
fn an_unknown_path_or_a_wrong_method_names_the_routes() {
    let home = Home::new();

    home.init("personal");

    let server = home.serve("personal");

    for (method, path) in [("GET", "/v1/servers"), ("POST", "/v1/server"), ("GET", "/")] {
        let reply = server.request(method, path, &[("Authorization", "Bearer any")]);

        assert_eq!(reply.status, 400, "{method} {path}");
        assert_eq!(reply.error_code(), Some("route_unknown"));
        assert!(message(&reply.body).contains("GET /v1/server"));
    }

    for (method, path) in [
        ("GET", "/v1/lanes/create"),
        ("POST", "/v1/lanes"),
        ("GET", "/v1/lanes/SHOP/tasks"),
    ] {
        let reply = server.request(method, path, &[("Authorization", "Bearer any")]);

        assert_eq!(reply.error_code(), Some("route_unknown"));
        assert_eq!(
            reply.body["error"]["details"]["routes"],
            json!([
                "POST /v1/lanes/{lane}/archive",
                "POST /v1/lanes/create",
                "GET /v1/lanes",
                "POST /v1/lanes/{lane}/restore",
                "GET /v1/lanes/{lane}",
                "POST /v1/lanes/{lane}/update",
            ])
        );
    }
}

#[test]
fn a_different_version_of_the_api_is_refused() {
    let home = Home::new();

    home.init("personal");

    let server = home.serve("personal");

    for path in ["/v2/server", "/v0/tasks", "/v10/tasks/create", "/v2"] {
        let reply = server.get(path);

        assert_eq!(reply.status, 422, "{path}");
        assert_eq!(reply.error_code(), Some("protocol_mismatch"));
        assert_eq!(reply.body["error"]["class"], "refused");
        assert_eq!(
            reply.body["error"]["details"],
            serde_json::json!({"server_version": VERSION, "api_version": 1})
        );
    }
}

#[test]
fn each_reply_has_the_version_of_the_server() {
    let home = Home::new();

    home.init("personal");

    let server = home.serve("personal");

    for path in ["/v1/server", "/v1/tasks", "/v2/tasks", "/"] {
        assert_eq!(
            server.get(path).header("trasker-server-version"),
            Some(VERSION),
            "{path}"
        );
    }
}

fn message(body: &Value) -> &str {
    body["error"]["message"].as_str().unwrap()
}

/// A server with the secrets of its human and its agent.
fn serve() -> (Home, Server, String, String) {
    let home = Home::new();

    home.init("personal");

    let server = home.serve("personal");
    let [human, agent] = ["human", "agent"].map(|name| home.secret("personal", name));

    (home, server, human, agent)
}

fn get(server: &Server, path: &str, secret: &str) -> crate::home::Reply {
    server.request(
        "GET",
        path,
        &[("Authorization", &format!("Bearer {secret}"))],
    )
}

#[test]
fn a_command_replies_with_the_object_in_the_form_of_its_query() {
    let (_home, server, human, _) = serve();
    let created = server.post(
        "/v1/lanes/create",
        &human,
        r#"{"key": "SHOP", "name": "Shop", "session": "worker 1"}"#,
    );
    let listed = get(&server, "/v1/lanes", &human);

    assert_eq!((created.status, listed.status), (200, 200));
    assert_eq!(created.body["key"], "SHOP");
    assert_eq!(created.body["description"], Value::Null);
    assert_eq!(created.body["default_status"]["name"], "Todo");
    assert_eq!(created.body["statuses"][3]["type"], "active");
    assert_eq!(
        listed.body,
        json!({"items": [created.body], "next_cursor": null})
    );
    assert_eq!(listed.header("trasker-grants"), None);
}

#[test]
fn a_query_gives_its_position_and_a_command_does_not() {
    let (_home, server, human, _) = serve();
    let position = || {
        let reply = get(&server, "/v1/lanes", &human);
        let (history, event) = reply
            .header("trasker-position")
            .unwrap()
            .split_once(':')
            .unwrap();

        (history.to_owned(), event.parse::<i64>().unwrap())
    };
    let before = position();
    let created = server.post(
        "/v1/lanes/create",
        &human,
        r#"{"key": "SHOP", "name": "Shop"}"#,
    );
    let after = position();

    assert_eq!(created.header("trasker-position"), None);
    assert_eq!(after, (before.0, before.1 + 8));
}

#[test]
fn an_unknown_field_or_parameter_is_refused_with_all_other_mistakes() {
    let (_home, server, human, _) = serve();
    let fields = |reply: &crate::home::Reply| -> Vec<String> {
        assert_eq!(reply.status, 400);
        assert_eq!(reply.error_code(), Some("invalid_value"));

        reply.body["error"]["details"]["mistakes"]
            .as_array()
            .unwrap()
            .iter()
            .map(|mistake| mistake["field"].as_str().unwrap().to_owned())
            .collect()
    };

    assert_eq!(
        fields(&server.post(
            "/v1/lanes/create",
            &human,
            r#"{"key": "shop", "nmae": "Shop", "session": " a"}"#,
        )),
        ["session", "key", "name", "nmae"]
    );
    assert_eq!(
        fields(&get(
            &server,
            "/v1/lanes?lane=SHOP&session=a&lane=ENG",
            &human
        )),
        ["lane", "session"]
    );

    for body in ["", "[]", "{", "7"] {
        let reply = server.post("/v1/lanes/create", &human, body);

        assert_eq!(reply.error_code(), Some("invalid_value"), "{body}");
    }

    assert_eq!(get(&server, "/v1/lanes", &human).body["items"], json!([]));
}

#[test]
fn a_body_above_the_limit_is_refused() {
    let (_home, server, human, _) = serve();
    let limit = 4 * 1_024 * 1_024;
    let start = r#"{"key": "SHOP", "name": ""#;
    let body = |size: usize| format!("{start}{}\"}}", "a".repeat(size - start.len() - 2));
    let permitted = server.post("/v1/lanes/create", &human, &body(limit));
    let refused = server.post("/v1/lanes/create", &human, &body(limit + 1));

    // The body is accepted, and the name in it is not.
    assert_eq!(
        permitted.body["error"]["details"]["mistakes"][0]["field"],
        "name"
    );
    assert_eq!(refused.status, 400);
    assert_eq!(refused.error_code(), Some("too_large"));
    assert_eq!(
        refused.body["error"]["details"],
        json!({"limit": limit, "actual": limit + 1})
    );
}

#[test]
fn each_class_has_its_status() {
    let (_home, server, human, agent) = serve();
    let create = |secret: &str| {
        server.post(
            "/v1/lanes/create",
            secret,
            r#"{"key": "SHOP", "name": "Shop"}"#,
        )
    };

    assert_eq!(create(&human).status, 200);

    for (secret, status, class, code) in [
        ("wrong", 401, "unauthenticated", "token_invalid"),
        (&agent, 403, "denied", "access_denied"),
        (&human, 422, "refused", "name_taken"),
    ] {
        let reply = create(secret);

        assert_eq!(reply.status, status);
        assert_eq!(reply.body["error"]["class"], class);
        assert_eq!(reply.error_code(), Some(code));
        assert!(reply.body["error"]["details"].is_object());
        assert!(!message(&reply.body).contains(secret));
    }

    let task = r#"{"lane": "SHOP", "title": "Fix login"}"#;

    assert_eq!(server.post("/v1/tasks/create", &human, task).status, 200);

    let old = server.post("/v1/tasks/SHOP-1/update", &human, r#"{"version": 1}"#);

    assert_eq!(old.status, 409);
    assert_eq!(old.body["error"]["class"], "conflict");
    assert_eq!(old.error_code(), Some("version_conflict"));
}

#[test]
fn each_reply_to_an_actor_without_grants_says_so() {
    let (_home, server, _, agent) = serve();
    let refused = server.post(
        "/v1/lanes/create",
        &agent,
        r#"{"key": "SHOP", "name": "Shop"}"#,
    );

    for reply in [refused, get(&server, "/v1/lanes", &agent)] {
        assert_eq!(reply.header("trasker-grants"), Some("none"));
    }
}

#[test]
fn a_failed_store_gives_its_cause_only_to_the_log() {
    let (home, server, human, _) = serve();
    let store = home.path("data/trasker/personal/data/store.sqlite3");

    rusqlite::Connection::open(store)
        .unwrap()
        .execute_batch(
            "CREATE TRIGGER refuse BEFORE INSERT ON events
             BEGIN SELECT RAISE(ABORT, 'refused by the test'); END",
        )
        .unwrap();

    let reply = server.post(
        "/v1/lanes/create",
        &human,
        r#"{"key": "SHOP", "name": "Shop"}"#,
    );

    assert_eq!(reply.status, 503);
    assert_eq!(reply.error_code(), Some("storage_failed"));
    assert!(!reply.body.to_string().contains("refused by the test"));
    assert!(server.log().contains("refused by the test"));
    assert_eq!(get(&server, "/v1/lanes", &human).body["items"], json!([]));
}

#[test]
fn a_damaged_store_gives_an_error_that_the_log_explains() {
    let (home, server, human, _) = serve();
    let store = home.path("data/trasker/personal/data/store.sqlite3");

    rusqlite::Connection::open(store)
        .unwrap()
        .execute_batch("UPDATE grants SET level = 'emperor'")
        .unwrap();

    let reply = get(&server, "/v1/lanes", &human);
    let id = reply.body["error"]["details"]["id"].as_str().unwrap();

    assert_eq!(reply.status, 500);
    assert_eq!(reply.error_code(), Some("internal_error"));
    assert!(message(&reply.body).contains(id));
    assert!(server.log().contains(id));
}

/// Makes the lane `ENG`.
fn add_lane(server: &Server, human: &str) {
    let reply = server.post(
        "/v1/lanes/create",
        human,
        r#"{"key": "ENG", "name": "Engineering"}"#,
    );

    assert_eq!(reply.status, 200);
}

#[test]
fn the_path_names_one_task() {
    let (_home, server, human, _) = serve();

    add_lane(&server, &human);

    let created = server.post(
        "/v1/tasks/create",
        &human,
        r#"{"lane": "ENG", "title": "Fix login"}"#,
    );
    let id = created.body["id"].as_str().unwrap();

    assert_eq!(created.status, 200);
    assert_eq!(created.body["key"], "ENG-1");
    assert_eq!(created.body["lane"]["key"], "ENG");
    assert_eq!(created.body["status"]["type"], "todo");
    // Each field is always present.
    assert_eq!(created.body.get("due_at"), Some(&Value::Null));

    for name in ["ENG-1", id, "%45NG-1"] {
        let shown = get(&server, &format!("/v1/tasks/{name}"), &human);

        assert_eq!(shown.status, 200);
        assert_eq!(shown.body, created.body);
        assert!(shown.header("trasker-position").is_some());
    }
}

#[test]
fn a_hidden_task_and_a_missing_one_get_the_same_reply() {
    let (_home, server, human, agent) = serve();

    add_lane(&server, &human);

    let missing = get(&server, "/v1/tasks/ENG-1", &agent);

    server.post(
        "/v1/tasks/create",
        &human,
        r#"{"lane": "ENG", "title": "Fix login"}"#,
    );

    let hidden = get(&server, "/v1/tasks/ENG-1", &agent);

    assert_eq!((missing.status, hidden.status), (404, 404));
    assert_eq!(missing.error_code(), Some("not_found"));
    assert_eq!(missing.body["error"]["class"], "not_found");
    assert_eq!(hidden.body, missing.body);
}

#[test]
fn a_wrong_name_in_the_path_is_a_mistake_of_its_field() {
    let (_home, server, human, _) = serve();
    let mistakes = |path: &str| {
        let reply = get(&server, path, &human);

        assert_eq!(reply.status, 400, "{path}");
        assert_eq!(reply.error_code(), Some("invalid_value"));

        reply.body["error"]["details"]["mistakes"].clone()
    };
    let wrong = json!({"field": "task", "problem": "must be a task key, such as ENG-12"});

    for name in ["ENG", "eng-1", "ENG-1%2F2", "ENG-0"] {
        assert_eq!(mistakes(&format!("/v1/tasks/{name}")), json!([wrong]));
    }

    assert_eq!(
        mistakes("/v1/tasks/ENG-1?task=ENG-2&open=yes"),
        json!([
            {"field": "task", "problem": "is a part of the path, so remove it"},
            {"field": "open", "problem": "is not known"},
        ])
    );

    for path in ["/v1/tasks/%ff", "/v1/tasks/ENG-1/2", "/v1/tasks/create"] {
        let reply = get(&server, path, &human);

        assert_eq!(reply.error_code(), Some("route_unknown"), "{path}");
        assert_eq!(
            reply.body["error"]["details"]["routes"],
            json!([
                "POST /v1/tasks/{task}/assign",
                "POST /v1/tasks/create",
                "GET /v1/tasks",
                "POST /v1/tasks/{task}/move-lane",
                "POST /v1/tasks/next",
                "POST /v1/tasks/{task}/release",
                "POST /v1/tasks/{task}/set-metadata",
                "POST /v1/tasks/{task}/set-status",
                "GET /v1/tasks/{task}",
                "POST /v1/tasks/{task}/take",
                "POST /v1/tasks/{task}/update"
            ])
        );
    }
}

#[test]
fn a_request_with_three_format_mistakes_reports_all_three() {
    let (_home, server, human, _) = serve();
    let reply = server.post(
        "/v1/tasks/create",
        &human,
        &json!({
            "lane": "ENG",
            "title": "a".repeat(201),
            "priority": "highest",
            "due_at": "2026-12-31T17:00:00",
        })
        .to_string(),
    );
    let mistakes = &reply.body["error"]["details"]["mistakes"];
    let fields: Vec<_> = mistakes
        .as_array()
        .unwrap()
        .iter()
        .map(|mistake| mistake["field"].as_str().unwrap())
        .collect();

    assert_eq!(reply.status, 400);
    assert_eq!(fields, ["title", "priority", "due_at"]);
    assert_eq!(
        (&mistakes[0]["limit"], &mistakes[0]["actual"]),
        (&json!(200), &json!(201))
    );
}

/// The query of a path has only texts, and a repeated parameter is a list.
#[test]
fn a_list_reads_its_filters_and_its_page_from_the_query() {
    let home = Home::new();

    home.init("personal");

    let server = home.serve("personal");
    let human = home.secret("personal", "human");

    for key in ["ENG", "OPS", "WEB"] {
        let lane = json!({"key": key, "name": key}).to_string();
        let task = json!({"lane": key, "title": key, "status_type": "done"}).to_string();

        assert_eq!(
            server.post("/v1/lanes/create", &human, &lane).error_code(),
            None
        );
        assert_eq!(
            server.post("/v1/tasks/create", &human, &task).error_code(),
            None
        );
    }

    let titles = |path: &str| -> Vec<String> {
        let reply = get(&server, path, &human);
        let items = reply.body["items"].as_array().unwrap();

        items
            .iter()
            .map(|task| task["title"].as_str().unwrap().to_owned())
            .collect()
    };

    assert_eq!(titles("/v1/tasks?closed=false"), [""; 0]);
    assert_eq!(titles("/v1/tasks?closed=true&limit=2"), ["ENG", "OPS"]);
    assert_eq!(
        titles("/v1/tasks?closed=true&lane=WEB&lane=ENG"),
        ["ENG", "WEB"]
    );
    assert_eq!(
        titles(
            "/v1/tasks?status_type=done&status_type=todo&held=false&sort=created_at&reverse=true"
        ),
        ["WEB", "OPS", "ENG"]
    );
    assert_eq!(titles("/v1/tasks?status=Done&held=true"), [""; 0]);

    let refused = get(
        &server,
        "/v1/tasks?limit=201&closed=yes&lane=eng&after=a",
        &human,
    );
    let mistakes = refused.body["error"]["details"]["mistakes"]
        .as_array()
        .unwrap();
    let fields: Vec<_> = mistakes.iter().map(|mistake| &mistake["field"]).collect();

    assert_eq!(refused.error_code(), Some("invalid_value"));
    assert_eq!(fields, ["lane", "closed", "limit", "after"]);
}

/// A user interface starts a stream from the position of its last read.
#[test]
fn each_query_gives_its_position() {
    let (_home, server, human, _) = serve();

    add_lane(&server, &human);

    let queries = Operation::ALL
        .into_iter()
        .map(Operation::entry)
        .filter(|entry| entry.method == Method::Get);

    for entry in queries {
        // No object has this key, so a route of one object refuses. The server
        // read the store for that too.
        let path = match entry.path {
            "/v1/relations" => "/v1/relations?task=ENG-999".to_owned(),
            "/v1/comments" => "/v1/comments?task=ENG-999".to_owned(),
            "/v1/search" => "/v1/search?text=login".to_owned(),
            "/v1/artifacts" => "/v1/artifacts?task=ENG-999".to_owned(),
            path => path
                .replace("{question}", "01900000-0000-7000-8000-000000000000")
                .replace("{task}", "ENG-999")
                .replace("{actor}", "nobody")
                .replace("{lane}", "NONE")
                .replace("{artifact}", "00000000-0000-0000-0000-000000000999")
                .replace("{project}", "00000000-0000-0000-0000-000000000999"),
        };
        let reply = get(&server, &path, &human);

        assert!(reply.header("trasker-position").is_some(), "{path}");
    }
}

#[test]
fn the_events_after_a_position_come_with_their_filters_in_the_query() {
    let (_home, server, human, _) = serve();
    let start = get(&server, "/v1/lanes", &human);
    let start = start.header("trasker-position").unwrap();

    add_lane(&server, &human);

    let types = |path: &str| -> Vec<String> {
        let reply = get(&server, path, &human);
        let items = reply.body["items"].as_array().unwrap();

        items
            .iter()
            .map(|event| event["type"].as_str().unwrap().to_owned())
            .collect()
    };

    assert_eq!(
        types(&format!("/v1/events?position={start}&limit=2")),
        ["lane.created", "status.created"]
    );
    assert_eq!(
        types(&format!(
            "/v1/events?position={start}&type=lane.*&type=status&newest_first=true&limit=1"
        )),
        ["status.created"]
    );

    let (_, number) = start.split_once(':').unwrap();
    let different = format!("/v1/events?position=01900000-0000-7000-8000-000000000000:{number}");
    let refused = get(&server, &different, &human);

    assert_eq!(refused.status, 409);
    assert_eq!(refused.error_code(), Some("history_changed"));

    let unknown = get(&server, "/v1/events?type=*.created", &human);

    assert_eq!(unknown.status, 400);
    assert_eq!(unknown.error_code(), Some("invalid_value"));
}
