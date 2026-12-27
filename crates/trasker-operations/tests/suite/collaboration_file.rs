//! The files of artifacts: uploads and downloads.

use std::{fs, io::Read};

use serde_json::{Value, json};
use trasker_domain::{ArtifactId, access::Level, collaboration::FileLimit};
use trasker_operations::{
    Answer, OperationError, Sender,
    collaboration::{
        AddArtifact, ReceivedFile, ShowArtifact, add_artifact, archive_artifact, list_artifacts,
        read_artifact_file, show_artifact,
    },
    events::list_events,
    fields::Fields,
    work::create_task,
};
use trasker_protocol::{Artifact, ErrorBody, ErrorClass, Operation, Upload};
use uuid::Uuid;

use crate::{
    common::{TestWorkspace, all_events, change_store, human, read, refused, run, stored_changes},
    history::assert_events_explain,
};

pub(crate) const HTML: &str = "<script>alert(1)</script>";

/// The tasks `ENG-1` and `ENG-2`. The agent has `work` on their lane.
pub(crate) fn with_tasks() -> TestWorkspace {
    let workspace = TestWorkspace::new();

    workspace.add_lane("ENG");
    workspace.give_agent(Level::Work, workspace.lane_scope("ENG"));

    for title in ["Fix login", "Add a cart"] {
        human(
            &workspace,
            create_task,
            &json!({"lane": "ENG", "title": title}),
        );
    }

    workspace
}

fn send_file(
    workspace: &TestWorkspace,
    sender: &Sender,
    limit: u64,
    declared_size: Option<u64>,
    parts: &[&str],
) -> Result<Upload, ErrorBody> {
    let receive = || {
        let limit = FileLimit::new(limit);
        let mut file = ReceivedFile::start(workspace.context(), sender, limit, declared_size)?;

        for part in parts {
            file.write(part.as_bytes())?;
        }

        file.finish()
    };

    receive().map_err(|error: OperationError| error.body())
}

pub(crate) fn upload(workspace: &TestWorkspace, contents: &str) -> Upload {
    send_file(workspace, &workspace.agent(), 1_000, None, &[contents]).unwrap()
}

pub(crate) fn new(upload: &Upload) -> Value {
    json!({
        "task": "ENG-1",
        "title": "Report",
        "usage": "output",
        "upload": upload.id,
        "content_hash": upload.content_hash,
        "file_name": "report.html",
        "media_type": "text/html",
    })
}

pub(crate) fn add(workspace: &TestWorkspace, contents: &str) -> Artifact {
    let request = new(&upload(workspace, contents));

    run(workspace, &workspace.agent(), add_artifact, &request).unwrap()
}

pub(crate) fn download(
    workspace: &TestWorkspace,
    sender: &Sender,
    artifact: Uuid,
) -> Result<String, ErrorBody> {
    let request = ShowArtifact {
        artifact: ArtifactId::new(artifact),
    };
    let mut found = read_artifact_file(workspace.context(), sender, request)
        .result
        .map_err(|error| error.body())?;
    let mut contents = String::new();

    found.reader.read_to_string(&mut contents).unwrap();
    assert_eq!(found.file.size, contents.len() as u64);

    Ok(contents)
}

/// Adds the file `HTML` as the agent. `parent` has the field that names the parent.
pub(crate) fn add_file(workspace: &TestWorkspace, parent: &Value) -> Uuid {
    let mut request = new(&upload(workspace, HTML));

    request.as_object_mut().unwrap().remove("task");
    request
        .as_object_mut()
        .unwrap()
        .extend(parent.as_object().unwrap().clone());

    run(workspace, &workspace.agent(), add_artifact, &request)
        .unwrap()
        .id
}

/// The number of files with this place in the artifact store.
pub(crate) fn count(workspace: &TestWorkspace, place: &str) -> usize {
    let directory = workspace.test.directory.path().join("artifacts");

    fs::read_dir(directory.join(place)).unwrap().count()
}

#[test]
fn an_artifact_has_the_attributes_and_the_contents_of_its_file() {
    let workspace = with_tasks();
    let sent = upload(&workspace, HTML);

    assert_eq!(sent.size, 25);

    let added = run(&workspace, &workspace.agent(), add_artifact, &new(&sent)).unwrap();

    assert_eq!(added.uri, None);
    assert_eq!(added.file_name.as_deref(), Some("report.html"));
    assert_eq!(added.media_type.as_deref(), Some("text/html"));
    assert_eq!(added.size, Some(25));
    assert_eq!(added.content_hash.as_ref(), Some(&sent.content_hash));

    let request = json!({"artifact": added.id});

    assert_eq!(human(&workspace, show_artifact, &request), added);
    assert_eq!(
        download(&workspace, &workspace.agent(), added.id).unwrap(),
        HTML
    );
    assert_eq!(count(&workspace, "uploads"), 0);

    // An archived artifact keeps its file.
    human(&workspace, archive_artifact, &request);
    assert_eq!(
        download(&workspace, &workspace.agent(), added.id).unwrap(),
        HTML
    );
    assert_events_explain(&workspace.test.store, &[].into());
}

#[test]
fn the_events_have_the_attributes_of_the_file() {
    let workspace = with_tasks();
    let added = add(&workspace, HTML);
    let event = &human(&workspace, list_events, &json!({"subject": added.id})).items[0];
    let stored: Value =
        serde_json::from_str(&stored_changes(&workspace, "artifact.added")).unwrap();

    for (field, value) in [
        ("uri", Value::Null),
        ("file_name", "report.html".into()),
        ("media_type", "text/html".into()),
        ("size", 25.into()),
        ("content_hash", json!(added.content_hash)),
    ] {
        assert_eq!(event.changes[field].new, value, "{field}");
        assert_eq!(stored[field], json!({"old": null, "new": value}));
    }
}

#[test]
fn a_request_has_a_link_or_a_complete_file() {
    let hash = "ab".repeat(32);
    let mistakes = |values: Value| {
        let mut request = json!({"task": "ENG-1", "title": "Report", "usage": "output"});

        request
            .as_object_mut()
            .unwrap()
            .extend(values.as_object().unwrap().clone());

        match read::<AddArtifact>(&request) {
            Ok(_) => String::new(),
            Err(mistakes) => {
                let fields = mistakes.fields().into_iter();

                fields.collect::<Vec<_>>().join(" ")
            }
        }
    };
    let id = "01900000-0000-7000-8000-000000000000";
    let link = json!({"uri": "https://example.com"});
    let file =
        json!({"upload": id, "content_hash": hash, "file_name": "a", "media_type": "text/plain"});
    let with = |object: &Value, field: &str, value: Value| {
        let mut object = object.clone();

        object[field] = value;
        object
    };

    for (values, expected) in [
        (link.clone(), ""),
        (file.clone(), ""),
        (json!({}), "uri"),
        (with(&file, "uri", "https://example.com".into()), "uri"),
        (with(&link, "file_name", "a".into()), "file_name"),
        (with(&file, "upload", Value::Null), "uri"),
        (json!({"upload": id}), "content_hash file_name media_type"),
        (with(&file, "upload", "../a".into()), "upload"),
        (with(&file, "content_hash", "../a".into()), "content_hash"),
        (with(&file, "file_name", "a\r\nX: b".into()), "file_name"),
        (
            with(&file, "file_name", "a".repeat(256).into()),
            "file_name",
        ),
        (with(&file, "media_type", "a\nb".into()), "media_type"),
    ] {
        assert_eq!(mistakes(values.clone()), expected, "{values}");
    }
}

#[test]
fn only_the_actor_that_sent_a_file_can_use_it_and_only_one_time() {
    let workspace = with_tasks();
    let sent = upload(&workspace, HTML);
    let request = new(&sent);
    let missing = |result| {
        let mut error = refused(result, "not_found");

        assert_eq!(error.details["object"], "upload");
        // The error for an upload that never existed is the same.
        error.message = error
            .message
            .replace(&error.details["name"].to_string(), "");
        error.details["name"].take();
        error
    };
    let mut never = request.clone();

    never["upload"] = json!("01900000-0000-7000-8000-000000000000");

    let never = missing(run(&workspace, &workspace.agent(), add_artifact, &never));
    let of_other = missing(run(&workspace, &workspace.human(), add_artifact, &request));

    assert_eq!(never.class, of_other.class);
    assert_eq!(never.details, of_other.details);

    let mut wrong_hash = request.clone();

    wrong_hash["content_hash"] = "ab".repeat(32).into();
    missing(run(
        &workspace,
        &workspace.agent(),
        add_artifact,
        &wrong_hash,
    ));

    run(&workspace, &workspace.agent(), add_artifact, &request).unwrap();
    missing(run(&workspace, &workspace.agent(), add_artifact, &request));
}

#[test]
fn a_refused_command_does_not_use_the_upload() {
    let workspace = with_tasks();
    let older = add(&workspace, "old");
    let mut request = new(&upload(&workspace, HTML));

    human(&workspace, archive_artifact, &json!({"artifact": older.id}));
    request["replaces"] = json!(older.id);
    refused(
        run(&workspace, &workspace.agent(), add_artifact, &request),
        "archived",
    );

    request["replaces"] = Value::Null;
    run(&workspace, &workspace.agent(), add_artifact, &request).unwrap();
}

#[test]
fn the_same_contents_are_stored_one_time() {
    let workspace = with_tasks();
    let first = add(&workspace, HTML);
    let second = add(&workspace, HTML);

    assert_ne!(first.id, second.id);
    assert_eq!(first.content_hash, second.content_hash);
    assert_eq!(count(&workspace, "files"), 1);

    for artifact in [&first, &second] {
        assert_eq!(
            download(&workspace, &workspace.agent(), artifact.id).unwrap(),
            HTML
        );
    }
}

/// The file is in its place before the save, so the opposite fault, an artifact
/// without its file, is not possible.
#[test]
fn a_save_that_fails_leaves_only_an_unused_file() {
    let workspace = with_tasks();
    let request = new(&upload(&workspace, HTML));
    let events = all_events(&workspace);

    change_store(
        &workspace,
        "CREATE TRIGGER no_artifact BEFORE INSERT ON artifacts
         BEGIN SELECT RAISE(ABORT, 'a part of the test'); END",
    );
    refused(
        run(&workspace, &workspace.agent(), add_artifact, &request),
        "storage_failed",
    );

    assert_eq!(all_events(&workspace), events);
    assert_eq!(count(&workspace, "files"), 1);
    assert_eq!(count(&workspace, "uploads"), 0);
}

#[test]
fn a_file_above_the_limit_is_refused_and_removed() {
    let workspace = with_tasks();
    let agent = workspace.agent();
    let send = |declared, parts: &[&str]| send_file(&workspace, &agent, 10, declared, parts);

    assert_eq!(send(Some(10), &["12345", "67890"]).unwrap().size, 10);

    let uploads = count(&workspace, "uploads");

    for (declared, parts, actual) in [
        (Some(11), &[][..], json!(11)),
        (None, &["12345", "67890", "1"], Value::Null),
        // A sender that gives a wrong size.
        (Some(1), &["12345678901"], Value::Null),
    ] {
        let error = refused(send(declared, parts), "too_large");

        assert_eq!(error.class, ErrorClass::Invalid);
        assert_eq!(error.details["limit"], 10);
        assert_eq!(error.details["actual"], actual);
        assert!(error.message.contains("10 bytes"), "{}", error.message);
        assert_eq!(count(&workspace, "uploads"), uploads);
    }
}

#[test]
fn only_a_valid_token_can_send_a_file() {
    let workspace = with_tasks();
    let (token, sender) = workspace.add_token("agent", &json!({}));

    send_file(&workspace, &sender, 10, None, &["a"]).unwrap();
    workspace.revoke_token(&token.id.to_string());
    refused(
        send_file(&workspace, &sender, 10, None, &["a"]),
        "token_invalid",
    );
}

#[test]
fn a_download_needs_read_on_the_parent() {
    let workspace = with_tasks();
    let added = add(&workspace, HTML);
    let (reader, reader_sender) = workspace.add_actor("reader", "agent", &json!({}));
    let show = |sender: &Sender, id: &Value| {
        run(&workspace, sender, show_artifact, &json!({"artifact": id})).unwrap_err()
    };

    // `submit` shows the lane, but not its tasks.
    for level in [None, Some(Level::Submit)] {
        if let Some(level) = level {
            workspace.give(reader, level, workspace.lane_scope("ENG"));
        }

        let hidden = refused(download(&workspace, &reader_sender, added.id), "not_found");

        assert_eq!(hidden, show(&reader_sender, &json!(added.id)));
    }

    workspace.give(reader, Level::Read, workspace.lane_scope("ENG"));
    assert_eq!(
        download(&workspace, &reader_sender, added.id).unwrap(),
        HTML
    );

    // After a move, the new lane decides.
    workspace.add_lane("OPS");
    workspace.move_task("ENG-1", "OPS");
    refused(download(&workspace, &reader_sender, added.id), "not_found");
}

#[test]
fn a_link_has_no_file_to_download() {
    let workspace = with_tasks();
    let link = json!({
        "task": "ENG-1", "title": "Link", "usage": "input", "uri": "https://example.com",
    });
    let link = human(&workspace, add_artifact, &link);
    let error = refused(
        download(&workspace, &workspace.agent(), link.id),
        "invalid_value",
    );

    assert!(error.message.contains("is a link"), "{}", error.message);
}

/// The repeat of a caller that lost all replies sends the file again, so its upload
/// has a different identifier.
#[test]
fn a_repeat_with_a_new_upload_of_the_same_file_adds_nothing() {
    let workspace = with_tasks();
    let add = |contents: &str, request_id: &str| -> Answer<Artifact> {
        let mut request = new(&upload(&workspace, contents));

        request["request_id"] = request_id.into();

        let mut fields = Fields::new(request.as_object().unwrap().clone());
        let sender =
            Sender::of_command(workspace.agent().token, Operation::ArtifactAdd, &mut fields);

        add_artifact(workspace.context(), &sender, fields.read().unwrap())
    };
    let first = add(HTML, "one");
    let second = add(HTML, "one");

    assert!(!first.is_repeat());
    assert!(second.is_repeat());
    assert_eq!(first.result.unwrap(), second.result.unwrap());

    let list = human(&workspace, list_artifacts, &json!({"task": "ENG-1"}));

    assert_eq!(list.items.len(), 1);

    // A different file is a different command.
    refused(
        add("other", "one").result.map_err(|error| error.body()),
        "request_id_reused",
    );
}
