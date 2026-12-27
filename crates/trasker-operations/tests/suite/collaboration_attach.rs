//! Artifacts that come with a new task or a new question.

use serde_json::{Value, json};
use trasker_domain::access::Level;
use trasker_operations::{
    collaboration::{ask_question, list_artifacts},
    events::list_events,
    fields::{FromFields, ResponseTo},
    work::{CreateTask, create_task},
};
use trasker_protocol::{Artifact, Choice, TaskOrKey};

use crate::{
    collaboration_clean_up::{DAY, after, clean_up},
    collaboration_file::{HTML, count, download, upload, with_tasks},
    common::{
        Steps, TestWorkspace, all_events, change_store, full, human, read, refused, run,
        run_with_request_id, types,
    },
    history::assert_events_explain,
    repeat::send,
};

fn link(title: &str) -> Value {
    json!({"title": title, "uri": "https://example.com/7", "usage": "input"})
}

/// A file that the agent sent now.
fn file(workspace: &TestWorkspace, title: &str, contents: &str) -> Value {
    let upload = upload(workspace, contents);

    json!({
        "title": title,
        "usage": "output",
        "kind": "report",
        "upload": upload.id,
        "content_hash": upload.content_hash,
        "file_name": "report.html",
        "media_type": "text/html",
    })
}

fn new_task(artifacts: &[Value]) -> Value {
    json!({"lane": "ENG", "title": "Third", "artifacts": artifacts})
}

fn new_question(artifacts: &[Value]) -> Value {
    json!({
        "task": "ENG-1",
        "asked_actor": "greg",
        "body": "Which one, @greg?",
        "artifacts": artifacts,
    })
}

fn artifacts_of(workspace: &TestWorkspace, parent: &Value) -> Vec<Artifact> {
    human(workspace, list_artifacts, parent).items
}

fn titles(artifacts: &[Artifact]) -> Vec<&str> {
    artifacts
        .iter()
        .map(|artifact| artifact.title.as_str())
        .collect()
}

/// The types of the events that came after the first ones.
fn new_event_types(workspace: &TestWorkspace, old: usize) -> Vec<String> {
    let events = human(workspace, list_events, &json!({"limit": 200})).items;

    types(&events)[old..]
        .iter()
        .map(|&t| t.to_owned())
        .collect()
}

#[test]
fn a_new_task_comes_with_its_links_and_files() {
    let workspace = with_tasks();
    let old = all_events(&workspace).len();
    let request = new_task(&[link("Pull request"), file(&workspace, "Report", HTML)]);
    let task =
        full(run_with_request_id(&workspace, &workspace.agent(), create_task, &request).unwrap());
    let artifacts = artifacts_of(&workspace, &json!({"task": task.key}));

    assert_eq!(task.artifact_count, 2);
    assert_eq!(titles(&artifacts), ["Pull request", "Report"]);
    assert_eq!(artifacts[0].uri.as_deref(), Some("https://example.com/7"));
    assert_eq!(artifacts[1].kind.as_deref(), Some("report"));
    assert_eq!(
        download(&workspace, &workspace.agent(), artifacts[1].id).unwrap(),
        HTML
    );
    assert_eq!(count(&workspace, "uploads"), 0);
    assert_eq!(
        new_event_types(&workspace, old),
        ["task.created", "artifact.added", "artifact.added"]
    );
    assert_events_explain(&workspace.test.store, &[].into());
}

#[test]
fn if_one_artifact_is_refused_nothing_is_saved_and_no_upload_is_used() {
    let workspace = with_tasks();
    let events = all_events(&workspace);
    let good = file(&workspace, "Report", HTML);
    let mut missing = good.clone();

    missing["upload"] = "01900000-0000-7000-8000-000000000000".into();

    let artifacts = [good.clone(), missing];

    for error in [
        refused(
            run(
                &workspace,
                &workspace.agent(),
                create_task,
                &new_task(&artifacts),
            ),
            "not_found",
        ),
        refused(
            run(
                &workspace,
                &workspace.agent(),
                ask_question,
                &new_question(&artifacts),
            ),
            "not_found",
        ),
    ] {
        assert_eq!(error.details["object"], "upload");
    }

    // The caller can correct the command and use the same upload.
    change_store(
        &workspace,
        "CREATE TRIGGER no_link BEFORE INSERT ON artifacts WHEN NEW.uri IS NOT NULL
         BEGIN SELECT RAISE(ABORT, 'a part of the test'); END",
    );
    refused(
        run(
            &workspace,
            &workspace.agent(),
            create_task,
            &new_task(&[link("Pull request")]),
        ),
        "storage_failed",
    );
    assert_eq!(all_events(&workspace), events);
    assert_eq!(count(&workspace, "uploads"), 1);

    let request = new_question(&[good]);

    run(&workspace, &workspace.agent(), ask_question, &request).unwrap();
}

fn assert_clean_up_after_refusal<Q: FromFields>(steps: Steps<Q>, request: fn(&[Value]) -> Value) {
    let workspace = with_tasks();
    let mut missing = file(&workspace, "Missing", HTML);

    missing["upload"] = "01900000-0000-7000-8000-000000000000".into();

    let request = request(&[file(&workspace, "Report", "report"), missing]);

    refused(
        run(&workspace, &workspace.agent(), steps, &request).map(|_| ()),
        "not_found",
    );

    // The caller has one day to correct the command.
    clean_up(&workspace, after(DAY - 60_000));
    assert_eq!(count(&workspace, "uploads"), 2);

    clean_up(&workspace, after(DAY));
    assert_eq!(count(&workspace, "uploads"), 0);
    assert_eq!(count(&workspace, "files"), 0);
}

#[test]
fn the_clean_up_removes_the_uploads_of_a_refused_command() {
    assert_clean_up_after_refusal(create_task, new_task);
    assert_clean_up_after_refusal(ask_question, new_question);
}

#[test]
fn a_mistake_names_the_place_of_its_artifact() {
    let id = "01900000-0000-7000-8000-000000000000";
    let file = json!({
        "title": "a", "usage": "input", "upload": id, "content_hash": "ab".repeat(32),
        "file_name": "a", "media_type": "text/plain",
    });
    let mistakes = |artifacts: Value| {
        let request = json!({"lane": "ENG", "title": "a", "artifacts": artifacts});
        let mistakes = read::<CreateTask>(&request).unwrap_err();

        Vec::from_iter(mistakes.fields()).join(" ")
    };

    for (artifacts, expected) in [
        (json!({"title": "a"}), "artifacts"),
        (json!([1]), "artifacts.0"),
        (
            json!([link("a"), {"title": "", "uri": "a"}]),
            "artifacts.1.title artifacts.1.usage",
        ),
        (
            json!([{"title": "a", "usage": "input", "uri": "a", "replaces": id}]),
            "artifacts.0.replaces",
        ),
        (json!([file, file]), "artifacts.1.upload"),
        (json!(vec![link("a"); 201]), "artifacts"),
    ] {
        assert_eq!(mistakes(artifacts), expected);
    }
}

#[test]
fn a_caller_with_only_submit_creates_a_task_with_artifacts_and_gets_only_the_key() {
    let workspace = with_tasks();
    let (sender_id, sender) = workspace.add_actor("importer", "agent", &json!({}));

    workspace.give(sender_id, Level::Submit, workspace.lane_scope("ENG"));

    let reply = run(
        &workspace,
        &sender,
        create_task,
        &new_task(&[link("Email")]),
    )
    .unwrap();

    assert_eq!(
        reply,
        TaskOrKey::Key {
            key: "ENG-3".to_owned()
        }
    );
    assert_eq!(
        titles(&artifacts_of(&workspace, &json!({"task": "ENG-3"}))),
        ["Email"]
    );
}

#[test]
fn the_artifacts_of_an_external_object_are_external() {
    let workspace = with_tasks();
    let mut marked = link("Email");

    marked["origin"] = "external".into();

    let mut request = new_task(&[link("Note"), marked]);
    let origins = |parent: &Value| {
        let artifacts = artifacts_of(&workspace, parent);

        Vec::from_iter(artifacts.iter().map(|artifact| artifact.origin.name()))
    };

    human(&workspace, create_task, &request);
    assert_eq!(origins(&json!({"task": "ENG-3"})), ["internal", "external"]);

    request["origin"] = "external".into();
    human(&workspace, create_task, &request);
    assert_eq!(origins(&json!({"task": "ENG-4"})), ["external", "external"]);

    let mut question = new_question(&[link("Email")]);

    question["origin"] = "external".into();

    let asked = run(&workspace, &workspace.agent(), ask_question, &question).unwrap();

    assert_eq!(origins(&json!({"comment": asked.row.id})), ["external"]);
}

#[test]
fn a_question_comes_with_its_links_and_files() {
    let workspace = with_tasks();
    let old = all_events(&workspace).len();
    let request = new_question(&[link("Prototype"), file(&workspace, "Report", HTML)]);
    let asked =
        run_with_request_id(&workspace, &workspace.agent(), ask_question, &request).unwrap();
    let artifacts = artifacts_of(&workspace, &json!({"comment": asked.row.id}));

    assert_eq!(titles(&artifacts), ["Prototype", "Report"]);
    assert_eq!(
        download(&workspace, &workspace.agent(), artifacts[1].id).unwrap(),
        HTML
    );
    assert_eq!(
        new_event_types(&workspace, old),
        [
            "question.asked",
            "comment.mentioned",
            "artifact.added",
            "artifact.added"
        ]
    );
    assert_events_explain(&workspace.test.store, &[].into());
}

#[test]
fn a_question_with_an_artifact_needs_work_and_one_without_does_not() {
    let workspace = with_tasks();
    let (asker, sender) = workspace.add_actor("asker", "agent", &json!({}));

    workspace.give(asker, Level::Comment, workspace.lane_scope("ENG"));

    let events = all_events(&workspace);
    let ask =
        |artifacts: &[Value]| run(&workspace, &sender, ask_question, &new_question(artifacts));
    let error = refused(ask(&[link("Prototype")]), "access_denied");

    assert_eq!(error.details["level"], "work");
    assert_eq!(error.details["scope"]["key"], "ENG");
    assert_eq!(all_events(&workspace), events);

    ask(&[]).unwrap();
    workspace.give(asker, Level::Work, workspace.lane_scope("ENG"));
    ask(&[link("Prototype")]).unwrap();
}

#[test]
fn a_known_external_ref_adds_no_artifacts_to_the_first_task() {
    let workspace = with_tasks();
    let create = |artifact: Value| {
        let mut request = new_task(&[artifact]);

        request["external_ref"] = "mail-7".into();
        full(run(&workspace, &workspace.agent(), create_task, &request).unwrap())
    };
    let first = create(link("First"));
    let events = all_events(&workspace);
    let second = create(file(&workspace, "Second", HTML));

    assert_eq!(second, first);
    assert_eq!(all_events(&workspace), events);
    // The clean-up removes it.
    assert_eq!(count(&workspace, "uploads"), 1);
    assert_eq!(count(&workspace, "files"), 0);
}

/// Sends the same command two times, each time with a new upload of its file. Then
/// it sends a different file.
fn assert_repeat_adds_nothing<Q: FromFields>(steps: Steps<Q>, request: fn(&[Value]) -> Value)
where
    ResponseTo<Q>: PartialEq + std::fmt::Debug,
{
    let workspace = with_tasks();
    let send = |contents: &str| {
        let mut request = request(&[link("Link"), file(&workspace, "Report", contents)]);

        request["request_id"] = "one".into();
        send(workspace.context(), &workspace.agent(), steps, &request)
    };
    let first = send(HTML);
    let events = all_events(&workspace);
    let second = send(HTML);

    assert!(!first.is_repeat());
    assert!(second.is_repeat());
    assert_eq!(first.result.unwrap(), second.result.unwrap());
    refused(
        send("other").result.map_err(|error| error.body()),
        "request_id_reused",
    );
    assert_eq!(all_events(&workspace), events);
}

#[test]
fn a_repeat_with_new_uploads_of_the_same_files_adds_nothing() {
    assert_repeat_adds_nothing(create_task, new_task);
    assert_repeat_adds_nothing(ask_question, new_question);
}
