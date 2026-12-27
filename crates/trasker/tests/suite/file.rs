//! The files of artifacts, through both programs.

use std::{
    fs::{self, File},
    io::{Read, Write},
    os::unix::net::UnixListener,
    path::PathBuf,
    thread,
    time::Duration,
};

use serde_json::Value;

use crate::{
    client_home::{ClientHome, Finished, finish},
    home::{Server, output},
    lost_reply::{self, LossySocket},
    task::{as_human, create, with_lane},
};

/// Not UTF-8, with control characters, and larger than one part of a transfer.
fn picture() -> Vec<u8> {
    (0..300_000_u32)
        .map(|number| (number % 251).to_le_bytes()[0])
        .collect()
}

/// A server with the task `ENG-1`, and a file on the computer of the caller.
fn with_file(name: &str, contents: &[u8]) -> (ClientHome, Server, String) {
    let (client, server) = with_lane();
    let path = client.home.path(name);

    create(&client, &[]);
    fs::write(&path, contents).unwrap();

    (client, server, path.to_str().unwrap().to_owned())
}

fn add_arguments(file: &str) -> [&str; 10] {
    [
        "artifact", "add", "Report", "--task", "ENG-1", "--file", file, "--usage", "output",
        "--json",
    ]
}

fn add(client: &ClientHome, file: &str) -> Value {
    as_human(client, &add_arguments(file)).json()
}

fn download(client: &ClientHome, artifact: &Value, output: &str) -> Finished {
    let id = artifact["id"].as_str().unwrap();

    as_human(client, &["artifact", "download", id, "--output", output])
}

/// The names in a new empty directory.
fn new_directory(client: &ClientHome) -> (PathBuf, impl Fn() -> Vec<String>) {
    let path = client.home.path("downloads");

    fs::create_dir(&path).unwrap();

    let directory = path.clone();

    (path, move || {
        fs::read_dir(&directory)
            .unwrap()
            .map(|entry| entry.unwrap().file_name().into_string().unwrap())
            .collect()
    })
}

#[test]
fn a_human_downloads_exactly_the_file_that_was_added() {
    let (client, _server, file) = with_file("screen.PNG", &picture());
    let added = add(&client, &file);

    assert_eq!(added["file_name"], "screen.PNG");
    assert_eq!(added["media_type"], "image/png");
    assert_eq!(added["size"], 300_000);
    assert_eq!(added["uri"], Value::Null);

    let id = added["id"].as_str().unwrap();
    let hash = added["content_hash"].as_str().unwrap();
    let shown = as_human(&client, &["artifact", "show", id]).success();

    assert!(
        shown.contains(&format!(
            "  File: screen.PNG\n  Media type: image/png\n  Size: 300000 bytes\n  SHA-256: \
             {hash}\n  Usage: output\n"
        )),
        "{shown}"
    );

    // The tracker has its own copy.
    fs::remove_file(&file).unwrap();

    let (directory, names) = new_directory(&client);
    let path = directory.join("copy");
    let path = path.to_str().unwrap();

    assert_eq!(
        download(&client, &added, path).success(),
        format!("Saved 300000 bytes in {path}\n")
    );
    assert_eq!(fs::read(path).unwrap(), picture());

    // It never replaces a file.
    fs::write(path, "mine").unwrap();
    download(&client, &added, path).assert_error(2, "output_exists");
    assert_eq!(fs::read_to_string(path).unwrap(), "mine");
    assert_eq!(names(), ["copy"]);

    let written = output(
        client
            .command(&["artifact", "download", id, "--output", "-", "--as", "human"])
            .env("TRASKER_WORKSPACE", "personal"),
    );

    assert!(written.status.success());
    assert_eq!(written.stdout, picture());
    assert_eq!(written.stderr, b"");
}

#[test]
fn a_download_needs_an_output_and_never_uses_the_name_of_the_file() {
    let (client, _server, file) = with_file("report", b"text");
    let arguments = [
        &add_arguments(&file)[..],
        &[
            "--file-name",
            "../../report.sh",
            "--media-type",
            "text/x-sh",
        ],
    ]
    .concat();
    let added = as_human(&client, &arguments).json();
    let id = added["id"].as_str().unwrap();

    assert_eq!(added["file_name"], "../../report.sh");
    assert_eq!(added["media_type"], "text/x-sh");
    as_human(&client, &["artifact", "download", id]).assert_error(2, "invalid_value");

    // A directory is not a place for a file with the name of the artifact.
    let (directory, names) = new_directory(&client);

    download(&client, &added, directory.to_str().unwrap()).assert_error(2, "output_exists");
    assert_eq!(names(), [""; 0]);

    // The text output has no control characters, so the server refuses them.
    let hostile = [&add_arguments(&file)[..], &["--file-name", "a\r\nX: b"]].concat();
    let refused = as_human(&client, &hostile);

    refused.assert_error_json(2, "invalid_value");
}

#[test]
fn an_artifact_has_exactly_a_file_or_a_link() {
    let (client, _server, file) = with_file("report", b"text");
    let both = [&add_arguments(&file)[..], &["--uri", "https://example.com"]].concat();

    as_human(&client, &both).assert_error_json(2, "invalid_value");

    let neither: Vec<_> = add_arguments(&file)
        .into_iter()
        .filter(|argument| *argument != "--file" && *argument != file)
        .collect();

    as_human(&client, &neither).assert_error_json(2, "invalid_value");

    let directory = client.home.path("");
    let directory = directory.to_str().unwrap();

    as_human(&client, &add_arguments(directory)).assert_error_json(2, "invalid_value");
}

#[test]
fn a_file_above_the_limit_is_refused_before_it_is_sent() {
    let (client, _server, file) = with_file("large", b"");

    // It has no blocks on the disk.
    File::options()
        .write(true)
        .open(&file)
        .unwrap()
        .set_len(104_857_601)
        .unwrap();

    let refused = as_human(&client, &add_arguments(&file));
    let error: Value = serde_json::from_str(&refused.stderr).unwrap();

    refused.assert_error_json(2, "too_large");
    assert_eq!(error["error"]["details"]["limit"], 104_857_600);
    assert_eq!(error["error"]["details"]["actual"], 104_857_601);
}

/// The server replies before it reads the file, and the client still sees why.
#[test]
fn a_refused_upload_gives_the_error_of_the_server() {
    let (client, _server, file) = with_file("large", b"");

    File::options()
        .write(true)
        .open(&file)
        .unwrap()
        .set_len(20_000_000)
        .unwrap();

    for _ in 0..5 {
        let refused = finish(
            client
                .command(&add_arguments(&file))
                .env("TRASKER_WORKSPACE", "personal")
                .env("TRASKER_TOKEN", "trk_wrong"),
        );

        refused.assert_error_json(1, "token_invalid");
    }
}

fn artifacts(client: &ClientHome) -> usize {
    let list = as_human(client, &["artifact", "list", "--task", "ENG-1", "--json"]).json();

    list["items"].as_array().unwrap().len()
}

#[test]
fn a_lost_reply_does_not_make_two_artifacts() {
    let (client, _server, file) = with_file("report", b"text");
    // The upload, its repeat, the command and its repeat.
    let socket = LossySocket::with(&client, "lossy", |number| number == 0 || number == 2);
    let added = lost_reply::as_human(&client, &socket.address, &add_arguments(&file)).json();

    assert_eq!(added["repeated"], true);
    assert_eq!(socket.connections.try_iter().count(), 4);
    assert_eq!(artifacts(&client), 1);
}

/// The new command sends the file again, and the server knows that it is the same.
#[test]
fn after_two_lost_replies_the_caller_can_add_the_file_with_the_same_request_id() {
    let (client, _server, file) = with_file("report", b"text");
    let socket = LossySocket::new(&client, "lossy", 1..3);
    let lost = lost_reply::as_human(&client, &socket.address, &add_arguments(&file));
    let error: Value = serde_json::from_str(&lost.stderr).unwrap();
    let request_id = error["error"]["details"]["request_id"].as_str().unwrap();

    assert_eq!(error["error"]["code"], "outcome_unknown");

    let again = [&add_arguments(&file)[..], &["--request-id", request_id]].concat();

    assert_eq!(as_human(&client, &again).json()["repeated"], true);
    assert_eq!(artifacts(&client), 1);

    fs::write(&file, "different").unwrap();
    as_human(&client, &again).assert_error_json(2, "request_id_reused");
}

/// The false server sends a part of the file. Then it stops, or it waits.
#[test]
fn an_interrupted_download_leaves_no_file() {
    let client = ClientHome::new();
    let (directory, names) = new_directory(&client);
    let path = directory.join("report");
    let id = "01900000-0000-7000-8000-000000000000";

    for (name, wait) in [
        ("stops", Duration::ZERO),
        ("waits", Duration::from_secs(60)),
    ] {
        let socket = client.home.path(name);
        let listener = UnixListener::bind(&socket).unwrap();

        // The thread ends with the test program.
        thread::spawn(move || {
            let (mut stream, _) = listener.accept().unwrap();

            assert!(stream.read(&mut [0; 10_000]).unwrap() > 0);
            stream
                .write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 1000\r\n\r\nThe start")
                .unwrap();
            thread::sleep(wait);
        });

        let arguments = ["artifact", "download", id, "--timeout", "1", "--output"];
        let failed = finish(
            client
                .command(&[&arguments[..], &[path.to_str().unwrap()]].concat())
                .env("TRASKER_CONNECTION", format!("unix://{}", socket.display()))
                .env("TRASKER_TOKEN", client.home.secret("personal", "human")),
        );

        failed.assert_error(4, "server_unreachable");
        assert_eq!(names(), [""; 0], "{name}");
    }
}

#[test]
fn a_hidden_artifact_looks_missing() {
    let (client, _server, file) = with_file("report", b"text");
    let added = add(&client, &file);
    let output = client.home.path("copy");
    let get = |id: &str| {
        let output = output.to_str().unwrap();
        let finished = client.run(&["artifact", "download", id, "--output", output]);

        finished.assert_error(1, "not_found");
        finished.stderr.replace(id, "")
    };

    assert_eq!(
        get(added["id"].as_str().unwrap()),
        get("01900000-0000-7000-8000-000000000000")
    );
    assert!(!output.exists());
}
