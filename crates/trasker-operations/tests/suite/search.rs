//! The search for objects by their words.

use rusqlite::Connection;
use serde_json::{Value, json};
use trasker_domain::{Timestamp, access::Level};
use trasker_operations::Sender;
use trasker_protocol::{ErrorBody, Operation};

use crate::{
    common::{
        NOW, TestWorkspace, assert_search_is_complete, change_store, path, refused, with_version,
    },
    send::send,
};

const NOTHING: [String; 0] = [];

fn human(workspace: &TestWorkspace, operation: Operation, request: &Value) -> Value {
    send(workspace, &workspace.human(), operation, request).unwrap()
}

fn search(workspace: &TestWorkspace, sender: &Sender, request: &Value) -> Result<Value, ErrorBody> {
    send(workspace, sender, Operation::Search, request)
}

/// A short name for each found object, in the order of the results.
fn names(page: &Value) -> Vec<String> {
    let rows = page["items"].as_array().unwrap();

    rows.iter()
        .map(|row| {
            let text = |value: &Value| value.as_str().map(ToOwned::to_owned);
            let name = text(&row["key"])
                .or_else(|| text(&row["name"]))
                .or_else(|| text(&row["title"]))
                .or_else(|| text(&row["task"]["key"]));

            format!("{} {}", row["type"].as_str().unwrap(), name.unwrap())
        })
        .collect()
}

fn found(workspace: &TestWorkspace, sender: &Sender, text: &str) -> Vec<String> {
    names(&search(workspace, sender, &json!({"text": text})).unwrap())
}

fn create_task(workspace: &TestWorkspace, lane: &str, title: &str, description: Option<&str>) {
    human(
        workspace,
        Operation::TaskCreate,
        &json!({"lane": lane, "title": title, "description": description}),
    );
}

/// One object of each type in and around `ENG-1`. Each one has the word `invoice`.
fn with_each_object() -> TestWorkspace {
    let workspace = TestWorkspace::new();
    let human = |operation, request| human(&workspace, operation, &request);

    workspace.add_lane("ENG");
    workspace.add_actor("reader", "agent", &json!({}));
    human(
        Operation::GrantGive,
        json!({"actor": "reader", "level": "comment", "lane": "ENG"}),
    );
    create_task(&workspace, "ENG", "Export", Some("Send the invoice"));
    human(
        Operation::CommentAdd,
        json!({"task": "ENG-1", "body": "The invoice\n  is\twrong", "origin": "external"}),
    );
    human(
        Operation::QuestionAsk,
        json!({"task": "ENG-1", "asked_actor": "reader", "body": "Which invoice?"}),
    );
    human(
        Operation::ProjectCreate,
        json!({"name": "Invoice 2.0", "description": "A new look"}),
    );
    human(
        Operation::ArtifactAdd,
        json!({"task": "ENG-1", "title": "Invoice as PDF", "uri": "https://example.com",
               "usage": "output"}),
    );

    workspace
}

#[test]
fn a_search_finds_each_type_of_object_and_names_it() {
    let workspace = with_each_object();
    let page = search(&workspace, &workspace.human(), &json!({"text": "INVOICE"})).unwrap();

    assert_eq!(
        names(&page),
        [
            "artifact Invoice as PDF",
            "project Invoice 2.0",
            "question ENG-1",
            "comment ENG-1",
            "task ENG-1",
        ],
        "titles first, and then the newest"
    );
    assert_eq!(page["next_cursor"], Value::Null);

    let rows = &page["items"];

    assert_eq!(rows[0]["parent"]["type"], "task");
    assert_eq!(rows[0]["excerpt"], Value::Null);
    assert_eq!(rows[1]["excerpt"], "A new look");
    assert_eq!(rows[3]["excerpt"], "The invoice is wrong");
    assert_eq!(rows[3]["origin"], "external");
    assert_eq!(rows[4]["title"], "Export");
    assert_eq!(rows[4]["origin"], "internal");

    for (row, operation, field) in [
        (0, Operation::ArtifactShow, "artifact"),
        (1, Operation::ProjectShow, "project"),
        (2, Operation::QuestionShow, "question"),
        (4, Operation::TaskShow, "task"),
    ] {
        human(&workspace, operation, &json!({field: rows[row]["id"]}));
    }
}

#[test]
fn a_search_does_not_find_metadata_or_links() {
    let workspace = with_each_object();

    human(
        &workspace,
        Operation::TaskSetMetadata,
        &json!({"task": "ENG-1", "metadata": {"plan.name": "giraffe"}}),
    );

    for text in ["giraffe", "plan", "example"] {
        assert_eq!(found(&workspace, &workspace.human(), text), NOTHING);
    }
}

/// The words can be in the title and in the description, in any order.
#[test]
fn an_object_must_have_all_words() {
    let workspace = with_each_object();
    let found = |text| found(&workspace, &workspace.human(), text);

    assert_eq!(found("invoice export"), ["task ENG-1"]);
    assert_eq!(found("invoice giraffe"), NOTHING);
    assert_eq!(found("invoic"), NOTHING, "only full words match");
}

#[test]
fn each_text_is_a_correct_search() {
    let workspace = TestWorkspace::new();
    let found = |text: &str| found(&workspace, &workspace.human(), text);

    workspace.add_lane("ENG");
    create_task(
        &workspace,
        "ENG",
        "One",
        Some("Crème AND brûlée OR git.branch_name: NEAR(\"it's\", 5) *"),
    );

    for text in [
        "creme",
        "AND",
        "OR brulee",
        "NOT",
        "\"creme\"",
        "\"creme",
        "cre\"me",
        "NEAR(",
        "NEAR(\"it's\" 5)",
        "*",
        "creme *",
        "* - creme",
        "creme*",
        "^creme",
        "-creme",
        "body:creme",
        "{title body} : creme",
        "title : creme",
        "(creme",
        "creme)",
        "creme + brulee",
        "git.branch",
        "branch_name",
        "'; DROP TABLE tasks",
        "\\",
        "\u{1}creme",
        "\n\tcreme\r\n",
        "🦀",
        " ",
        "?",
    ] {
        let has_all_words = ![
            "NOT",
            "*",
            "cre\"me",
            "body:creme",
            "{title body} : creme",
            "title : creme",
            "'; DROP TABLE tasks",
            "\\",
            "🦀",
            " ",
            "?",
        ]
        .contains(&text);

        assert_eq!(found(text).len(), usize::from(has_all_words), "{text:?}");
    }

    assert_eq!(found(&"creme ".repeat(166)), ["task ENG-1"]);
}

#[test]
fn an_edit_changes_what_a_search_finds() {
    let workspace = with_each_object();
    let found = |text| found(&workspace, &workspace.human(), text);
    let edit = json!({"title": "Import", "description": null});

    human(
        &workspace,
        Operation::TaskUpdate,
        &with_version(&workspace, "ENG-1", edit),
    );

    assert_eq!(found("export"), NOTHING);
    assert!(!found("invoice").contains(&"task ENG-1".to_owned()));
    assert_eq!(found("import"), ["task ENG-1"]);
}

#[test]
fn a_failed_edit_does_not_change_the_index() {
    let workspace = with_each_object();
    let edit = with_version(&workspace, "ENG-1", json!({"title": "Import"}));

    change_store(
        &workspace,
        "CREATE TRIGGER refuse BEFORE INSERT ON events
         BEGIN SELECT RAISE(ABORT, 'refused by the test'); END",
    );
    refused(
        send(&workspace, &workspace.human(), Operation::TaskUpdate, &edit),
        "storage_failed",
    );

    assert_eq!(found(&workspace, &workspace.human(), "import"), NOTHING);
    assert_eq!(
        found(&workspace, &workspace.human(), "export"),
        ["task ENG-1"]
    );
    assert_search_is_complete(&Connection::open(path(&workspace.test.directory)).unwrap());
}

/// An archive hides an object in lists. Old work is what a search looks for.
#[test]
fn a_search_marks_an_archived_object() {
    let workspace = with_each_object();
    let request = json!({"text": "invoice"});
    let page = search(&workspace, &workspace.human(), &request).unwrap();

    for (row, operation, field) in [
        (0, Operation::ArtifactArchive, "artifact"),
        (1, Operation::ProjectArchive, "project"),
    ] {
        assert_eq!(page["items"][row]["archived"], false);
        human(
            &workspace,
            operation,
            &json!({field: page["items"][row]["id"]}),
        );
    }

    let after = search(&workspace, &workspace.human(), &request).unwrap();

    assert_eq!(names(&after), names(&page));
    assert_eq!(after["items"][0]["archived"], true);
    assert_eq!(after["items"][1]["archived"], true);
}

#[test]
fn a_search_finds_only_what_the_caller_can_read() {
    let workspace = with_each_object();
    let of_agent = |text| found(&workspace, &workspace.agent(), text);
    let project = workspace.project_scope("Invoice 2.0");
    let lane = workspace.lane_scope("ENG");

    assert_eq!(of_agent("invoice"), NOTHING);

    workspace.give_agent(Level::Submit, lane);
    workspace.give_agent(Level::Submit, project);
    assert_eq!(of_agent("invoice"), NOTHING, "submit shows no text");

    workspace.give_agent(Level::Read, project);
    assert_eq!(of_agent("invoice"), ["project Invoice 2.0"]);

    workspace.revoke_all_of_agent();
    workspace.give_agent(Level::Read, lane);
    assert_eq!(
        of_agent("invoice"),
        [
            "artifact Invoice as PDF",
            "question ENG-1",
            "comment ENG-1",
            "task ENG-1",
        ]
    );
}

#[test]
fn after_a_move_the_new_lane_decides_who_finds_a_task_and_its_comments() {
    let workspace = with_each_object();
    let (_, reader_of_ops) = workspace.add_actor("ops", "agent", &json!({}));

    workspace.add_lane("OPS");
    workspace.give_agent(Level::Read, workspace.lane_scope("ENG"));
    human(
        &workspace,
        Operation::GrantGive,
        &json!({"actor": "ops", "level": "read", "lane": "OPS"}),
    );

    assert_eq!(found(&workspace, &workspace.agent(), "invoice").len(), 4);
    assert_eq!(found(&workspace, &reader_of_ops, "invoice"), NOTHING);

    workspace.move_task("ENG-1", "OPS");

    assert_eq!(found(&workspace, &workspace.agent(), "invoice"), NOTHING);
    assert_eq!(
        found(&workspace, &reader_of_ops, "invoice"),
        [
            "artifact Invoice as PDF",
            "question OPS-1",
            "comment OPS-1",
            "task OPS-1",
        ]
    );
}

/// Hidden objects are between the visible ones.
#[test]
fn each_page_is_full_and_its_cursor_shows_no_hidden_object() {
    let mut workspace = TestWorkspace::new();

    for lane in ["ENG", "HR"] {
        workspace.add_lane(lane);
    }

    for number in 1..=5 {
        create_task(&workspace, "HR", &format!("Pay {number}"), None);
        create_task(&workspace, "ENG", &format!("Pay {number}"), None);
        create_task(&workspace, "HR", "Other", Some("Pay"));
    }

    workspace.give_agent(Level::Read, workspace.lane_scope("ENG"));

    let pages = || {
        let mut request = json!({"text": "pay", "limit": 2});
        let mut pages = Vec::new();

        loop {
            let page = search(&workspace, &workspace.agent(), &request).unwrap();

            request["after"] = page["next_cursor"].clone();
            pages.push(page);

            if request["after"].is_null() {
                return pages;
            }
        }
    };
    let before = pages();
    let keys: Vec<_> = before.iter().map(names).collect();

    assert_eq!(
        keys,
        [
            vec!["task ENG-5", "task ENG-4"],
            vec!["task ENG-3", "task ENG-2"],
            vec!["task ENG-1"],
        ]
    );

    for number in 1..=20 {
        create_task(&workspace, "HR", &format!("Pay Pay {number}"), None);
    }

    assert_eq!(pages(), before);

    let cursor = &before[0]["next_cursor"];
    let other = json!({"text": "other", "after": cursor});
    let same = json!({"text": " pay\n", "limit": 2, "after": cursor});

    refused(
        search(&workspace, &workspace.agent(), &other),
        "cursor_mismatch",
    );
    assert_eq!(
        search(&workspace, &workspace.agent(), &same).unwrap(),
        before[1]
    );

    // The object at the end of the first page no longer matches.
    let edit = with_version(&workspace, "ENG-4", json!({"title": "Other"}));

    workspace.set_time(Timestamp::from_unix_millis(NOW.unix_millis() + 1_000));
    human(&workspace, Operation::TaskUpdate, &edit);
    assert_eq!(
        search(&workspace, &workspace.agent(), &same).unwrap(),
        before[1]
    );
}

/// A match in the title comes first, also on the next page.
#[test]
fn a_page_can_end_between_the_titles_and_the_other_matches() {
    let workspace = TestWorkspace::new();

    workspace.add_lane("ENG");
    create_task(&workspace, "ENG", "Fix login", None);
    create_task(&workspace, "ENG", "Two", Some("login"));
    create_task(&workspace, "ENG", "Three", Some("login"));

    let mut request = json!({"text": "login", "limit": 1});
    let mut keys = Vec::new();

    loop {
        let page = search(&workspace, &workspace.human(), &request).unwrap();

        keys.extend(names(&page));
        request["after"] = page["next_cursor"].clone();

        if request["after"].is_null() {
            break;
        }
    }

    assert_eq!(keys, ["task ENG-1", "task ENG-3", "task ENG-2"]);
}

#[test]
fn an_excerpt_is_short_and_near_the_words() {
    let workspace = TestWorkspace::new();
    let excerpt = |text| {
        let page = search(&workspace, &workspace.human(), &json!({"text": text})).unwrap();

        page["items"][0]["excerpt"].as_str().unwrap().to_owned()
    };

    workspace.add_lane("ENG");
    create_task(
        &workspace,
        "ENG",
        "Long",
        Some(&format!(
            "{}needle {}",
            "hay ".repeat(500),
            "x".repeat(9_000)
        )),
    );

    let near = excerpt("needle");

    assert!(near.starts_with('…') && near.contains("needle"), "{near}");
    assert_eq!(near.chars().count(), 201);
}
