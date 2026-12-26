use crate::home::Home;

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
        assert!(
            reply.body["error"]["message"]
                .as_str()
                .unwrap()
                .contains("GET /v1/server")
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
