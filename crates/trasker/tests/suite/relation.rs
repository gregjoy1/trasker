use serde_json::json;

use crate::task::{as_human, create, with_lane};

#[test]
fn a_new_task_names_its_blockers_and_a_command_lists_and_changes_the_links() {
    let (client, _server) = with_lane();
    let run = |arguments: &[&str]| as_human(&client, arguments);

    create(&client, &[]);
    create(&client, &[]);
    create(&client, &["--blocked-by", "eng-1", "--blocked-by", "ENG-2"]);

    let both = "blocked by     ENG-1       Fix login  (open, Todo)\n\
                blocked by     ENG-2       Fix login  (open, Todo)\n";

    assert_eq!(run(&["relation", "list", "eng-3"]).success(), both);
    assert_eq!(
        run(&["relation", "remove", "eng-3", "--blocked-by", "eng-2"]).success(),
        "blocked by     ENG-1       Fix login  (open, Todo)\n"
    );
    assert_eq!(
        run(&["relation", "add", "ENG-2", "--blocks", "ENG-3"]).success(),
        "blocks         ENG-3       Fix login  (open, Todo)\n"
    );

    let linked = run(&["relation", "list", "ENG-1", "--json"]).json();

    assert_eq!(linked["items"][0]["type"], "blocks");
    assert_eq!(linked["items"][0]["task"]["key"], "ENG-3");
    assert_eq!(linked["next_cursor"], json!(null));

    run(&["relation", "add", "ENG-3", "--blocks", "ENG-1"]).assert_error(1, "loop");

    // The loop changed nothing.
    assert_eq!(run(&["relation", "list", "ENG-3"]).success(), both);
}

#[test]
fn a_key_in_a_description_links_the_two_tasks() {
    let (client, _server) = with_lane();

    create(&client, &[]);
    create(&client, &["--description", "Look at #eng-1 first."]);

    assert_eq!(
        as_human(&client, &["relation", "list", "ENG-2"]).success(),
        "mentions       ENG-1       Fix login  (open, Todo)\n"
    );
    assert_eq!(
        as_human(&client, &["relation", "list", "ENG-1"]).success(),
        "mentioned by   ENG-2       Fix login  (open, Todo)\n"
    );
}

#[test]
fn a_command_changes_exactly_one_relation() {
    let (client, _server) = with_lane();

    create(&client, &[]);

    for flags in [
        &[][..],
        &["--blocks", "ENG-2", "--blocks", "ENG-3"],
        &["--blocks", "ENG-2", "--relates-to", "ENG-2"],
    ] {
        for operation in ["add", "remove"] {
            let arguments = [&["relation", operation, "ENG-1"], flags].concat();

            as_human(&client, &arguments).assert_error(2, "invalid_value");
        }
    }

    // An empty shell variable is not a task.
    as_human(&client, &["relation", "add", "ENG-1", "--blocks", ""])
        .assert_error(2, "invalid_value");
    assert_eq!(
        as_human(&client, &["relation", "list", "ENG-1"]).success(),
        "No links.\n"
    );
}
