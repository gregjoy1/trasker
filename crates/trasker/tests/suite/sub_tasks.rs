//! The flags for a parent and its sub-tasks.

use serde_json::json;

use crate::task::{as_human, create, with_lane};

#[test]
fn flags_give_and_remove_a_parent() {
    let (client, _server) = with_lane();
    let show = || as_human(&client, &["task", "show", "ENG-2", "--json"]).json();
    let update =
        |flags: &[&str]| as_human(&client, &[&["task", "update", "ENG-2"], flags].concat());

    create(&client, &[]);

    let created = create(&client, &["--parent", "eng-1"]);

    assert_eq!(created["parent"]["key"], "ENG-1");
    assert!(
        as_human(&client, &["task", "show", "ENG-2"])
            .success()
            .contains("\n  Parent: ENG-1 (Fix login)\n")
    );

    // An empty shell variable must not remove the parent.
    update(&["--parent", ""]).assert_error(2, "invalid_value");
    update(&["--parent", "ENG-1", "--clear", "parent"]).assert_error(2, "invalid_value");
    assert_eq!(show(), created);

    update(&["--clear", "parent"]).success();
    assert_eq!(show()["parent"], json!(null));

    update(&["--parent", "eng-1"]).success();
    assert_eq!(show()["parent"]["key"], "ENG-1");
    assert_eq!(
        as_human(&client, &["relation", "list", "ENG-2"]).success(),
        "sub task of    ENG-1       Fix login  (open, Todo)\n"
    );
    assert_eq!(
        as_human(&client, &["relation", "list", "ENG-1"]).success(),
        "parent of      ENG-2       Fix login  (open, Todo)\n"
    );
}

#[test]
fn a_flag_cancels_the_sub_tasks_too() {
    let (client, _server) = with_lane();

    create(&client, &[]);
    create(&client, &["--parent", "ENG-1"]);

    let cancel = ["task", "set-status", "ENG-1", "Canceled"];

    as_human(&client, &cancel).assert_error(1, "sub_tasks_open");
    as_human(&client, &[&cancel[..], &["--cancel-sub-tasks"]].concat()).success();
    assert!(
        as_human(&client, &["task", "show", "ENG-2"])
            .success()
            .contains("Status: Canceled (canceled)")
    );
}
