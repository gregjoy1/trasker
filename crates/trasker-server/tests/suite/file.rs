//! Uploads and downloads over the socket, with the exact bytes of HTTP.

use std::{
    fs::{self, File},
    io::{Read, Write},
    os::unix::net::UnixStream,
    time::{Duration, SystemTime},
};

use serde_json::{Value, json};

use crate::home::{Home, Server, wait_until};

const HTML: &str = "<script>alert(1)</script>";

/// A server with the task `ENG-1`, and the secret of the human.
fn serve() -> (Home, Server, String) {
    let home = Home::new();

    home.init("personal");

    let server = home.serve("personal");
    let human = home.secret("personal", "human");
    let post = |path, body: Value| {
        assert_eq!(server.post(path, &human, &body.to_string()).status, 200);
    };

    post("/v1/lanes/create", json!({"key": "ENG", "name": "A lane"}));
    post("/v1/tasks/create", json!({"lane": "ENG", "title": "Fix"}));

    (home, server, human)
}

/// Sends the start of an upload that has this size.
fn start_upload(home: &Home, secret: &str, size: usize, start: &str) -> UnixStream {
    let mut stream = UnixStream::connect(home.socket("personal")).unwrap();

    stream
        .set_read_timeout(Some(Duration::from_secs(30)))
        .unwrap();
    write!(
        stream,
        "POST /v1/uploads HTTP/1.1\r\nHost: test\r\nConnection: close\r\nAuthorization: Bearer \
         {secret}\r\nContent-Length: {size}\r\n\r\n{start}"
    )
    .unwrap();

    stream
}

/// Gives the status with the headers, and the body.
fn read_reply(mut stream: UnixStream) -> (String, String) {
    let mut reply = String::new();

    stream.read_to_string(&mut reply).unwrap();

    let (head, body) = reply.split_once("\r\n\r\n").unwrap();

    (head.to_lowercase(), body.to_owned())
}

fn add(server: &Server, secret: &str, upload: &Value, name: &str, media_type: &str) -> Value {
    let request = json!({
        "task": "ENG-1", "title": "Report", "usage": "output", "upload": upload["id"],
        "content_hash": upload["content_hash"], "file_name": name, "media_type": media_type,
    });
    let reply = server.post("/v1/artifacts/add", secret, &request.to_string());

    assert_eq!(reply.status, 200, "{}", reply.body);

    reply.body
}

fn uploads(home: &Home) -> usize {
    let directory = home.path("data/trasker/personal/data/artifacts/uploads");

    fs::read_dir(directory).unwrap().count()
}

#[test]
fn a_browser_must_save_an_html_file_and_cannot_run_it() {
    let (home, server, human) = serve();
    let (_, upload) = read_reply(start_upload(&home, &human, HTML.len(), HTML));
    let upload: Value = serde_json::from_str(&upload).unwrap();

    assert_eq!(upload["size"], 25);

    let artifact = add(&server, &human, &upload, "../a\"b.html", "text/html");
    let path = format!("/v1/artifacts/{}/content", artifact["id"].as_str().unwrap());
    let mut stream = UnixStream::connect(home.socket("personal")).unwrap();

    write!(
        stream,
        "GET {path} HTTP/1.1\r\nHost: test\r\nConnection: close\r\nAuthorization: Bearer \
         {human}\r\n\r\n"
    )
    .unwrap();

    let (head, body) = read_reply(stream);
    let lines: Vec<_> = head.lines().collect();

    assert_eq!(body, HTML);
    assert_eq!(lines[0], "http/1.1 200 ok");

    for header in [
        "content-type: text/html",
        "content-length: 25",
        "content-disposition: attachment; filename*=utf-8''a%22b.html",
        "x-content-type-options: nosniff",
    ] {
        assert!(lines.contains(&header), "{header} is not in {head}");
    }
}

#[test]
fn the_other_routes_of_files_follow_the_rules_of_the_api() {
    let (_home, server, human) = serve();
    let authorization = format!("Bearer {human}");
    let headers = [("Authorization", authorization.as_str())];
    let id = "01900000-0000-7000-8000-000000000000";

    for (method, path, code) in [
        ("GET", "/v1/uploads", "route_unknown"),
        ("POST", "/v1/uploads?name=a", "invalid_value"),
        ("GET", &format!("/v1/artifacts/{id}/content"), "not_found"),
        (
            "GET",
            &format!("/v1/artifacts/{id}/content?name=a"),
            "invalid_value",
        ),
        ("GET", "/v1/artifacts/report/content", "invalid_value"),
    ] {
        let reply = server.request(method, path, &headers);

        assert_eq!(reply.error_code(), Some(code), "{method} {path}");

        let without_token = server.request(method, path, &[]);

        assert_eq!(without_token.error_code(), Some("token_invalid"), "{path}");
    }
}

#[test]
fn a_file_above_the_limit_is_refused_with_the_limit() {
    let (home, _server, human) = serve();
    // The server reads no body here.
    let (head, body) = read_reply(start_upload(&home, &human, 104_857_601, ""));
    let error: Value = serde_json::from_str(&body).unwrap();

    assert!(head.starts_with("http/1.1 400"), "{head}");
    assert_eq!(error["error"]["code"], "too_large");
    assert_eq!(
        error["error"]["details"],
        json!({"limit": 104_857_600, "actual": 104_857_601})
    );
    assert_eq!(uploads(&home), 0);
}

#[test]
fn an_upload_in_progress_delays_no_write_and_a_lost_one_leaves_nothing() {
    let (home, server, human) = serve();
    let mut open = start_upload(&home, &human, HTML.len(), &HTML[..10]);
    let lost = start_upload(&home, &human, HTML.len(), &HTML[..10]);

    wait_until("both uploads started", || uploads(&home) == 2);

    // Neither of them can end now, so this write does not wait for them.
    let task = json!({"lane": "ENG", "title": "Another caller"}).to_string();

    assert_eq!(server.post("/v1/tasks/create", &human, &task).status, 200);

    drop(lost);
    wait_until("the lost upload is gone", || uploads(&home) == 1);

    open.write_all(&HTML.as_bytes()[10..]).unwrap();

    let (head, upload) = read_reply(open);

    assert!(head.starts_with("http/1.1 200"), "{head}");
    add(
        &server,
        &human,
        &serde_json::from_str(&upload).unwrap(),
        "a",
        "b",
    );
    assert_eq!(uploads(&home), 0);
}

#[test]
fn a_started_server_removes_unused_files_and_survives_a_failure() {
    let home = Home::new();

    home.init("personal");

    let artifacts = home.path("data/trasker/personal/data/artifacts");
    let [actor, first, second, third] =
        [1, 2, 3, 4].map(|number| format!("01900000-0000-7000-8000-00000000000{number}"));
    let hash = |digit: &str| digit.repeat(64);
    let new = format!("uploads/{actor}.{first}.{}", hash("a"));
    let old = format!("uploads/{actor}.{second}.{}", hash("a"));
    let abandoned = format!("uploads/{actor}.{third}.part");
    let unused = format!("files/{}", hash("b"));
    // A directory cannot be removed like a file.
    let fault = format!("files/{}", hash("c"));

    fs::create_dir_all(artifacts.join("uploads")).unwrap();
    fs::create_dir_all(artifacts.join(&fault)).unwrap();

    for name in [&new, &old, &abandoned, &unused] {
        fs::write(artifacts.join(name), "report").unwrap();
    }

    let two_days = Duration::from_hours(48);

    File::open(artifacts.join(&old))
        .unwrap()
        .set_modified(SystemTime::now() - two_days)
        .unwrap();

    let server = home.serve("personal");

    // This line is the last step of the clean-up.
    wait_until("the clean-up ended", || {
        server
            .log()
            .contains("the clean-up of unused files is not complete")
    });

    for (name, exists) in [
        (&new, true),
        (&old, false),
        (&abandoned, false),
        (&unused, false),
        (&fault, true),
    ] {
        assert_eq!(artifacts.join(name).exists(), exists, "{name}");
    }

    assert!(server.log().contains(&fault), "{}", server.log());
    assert!(server.is_ready());
}
