//! The search for objects by their words.

use crate::task::{as_human, create, with_lane};

#[test]
fn a_human_finds_old_work_by_its_words() {
    let (client, _server) = with_lane();
    let search = |arguments: &[&str]| as_human(&client, &[&["search"], arguments].concat());

    assert_eq!(search(&["login"]).success(), "Nothing found.\n");

    create(&client, &["--description", "The page\nis empty"]);
    as_human(
        &client,
        &["task", "set-status", "ENG-1", "--type", "canceled"],
    )
    .success();
    as_human(
        &client,
        &["grant", "give", "agent", "comment", "--lane", "ENG"],
    )
    .success();
    as_human(&client, &["project", "create", "Login 2.0"]).success();
    as_human(&client, &["project", "archive", "Login 2.0"]).success();

    let id = |arguments: &[&str]| {
        as_human(&client, &[arguments, &["--json"]].concat()).json()["id"]
            .as_str()
            .unwrap()
            .to_owned()
    };
    let artifact = id(&[
        "artifact",
        "add",
        "Photo of the login",
        "--task",
        "ENG-1",
        "--uri",
        "https://example.com",
        "--usage",
        "input",
    ]);
    let comment = id(&[
        "comment",
        "add",
        "ENG-1",
        "No login\nat all",
        "--origin",
        "external",
    ]);
    let question = id(&["question", "ask", "ENG-1", "Which login?", "--to", "agent"]);

    assert_eq!(
        search(&["login"]).success(),
        format!(
            "artifact  {artifact}  on ENG-1  Photo of the login\n\
             project  Login 2.0  (archived)\n\
             task  ENG-1  Fix login\n  The page is empty\n\
             question  {question}  on ENG-1\n  Which login?\n\
             comment  {comment}  on ENG-1\n  No login at all\n  Origin: external\n"
        )
    );

    let page = search(&["login", "--limit", "2", "--json"]).json();
    let after = page["next_cursor"].as_str().unwrap();
    let next = search(&["login", "--limit", "1", "--after", after]).success();

    assert_eq!(next, "task  ENG-1  Fix login\n  The page is empty\n");

    let all = search(&["login", "--limit", "1", "--all", "--json"]).json();

    assert_eq!(all["items"].as_array().unwrap().len(), 5);
    assert_eq!(all["items"][2]["type"], "task");
}

#[test]
fn the_help_says_what_a_search_leaves_out() {
    let (client, _server) = with_lane();
    let help = as_human(&client, &["search", "--help"]).success();

    assert!(
        help.contains("It does not find words in files or in metadata"),
        "{help}"
    );
}
