//! The filters and the orders of `trasker task list` and `trasker task next`.

use crate::{
    client_home::{ClientHome, finish},
    task::{as_human, create, titles, with_lane},
};

/// Makes a task with this title.
fn add(client: &ClientHome, title: &str, flags: &[&str]) {
    let command = ["task", "create", title, "--lane", "ENG"];

    as_human(client, &[&command, flags].concat()).success();
}

fn list(client: &ClientHome, flags: &[&str]) -> String {
    let listed = as_human(client, &[&["task", "list", "--json"], flags].concat()).json();

    titles(&listed).join(", ")
}

#[test]
fn each_filter_of_the_command_line_reaches_the_server() {
    let (client, _server) = with_lane();

    as_human(&client, &["project", "create", "Launch"]).success();
    add(&client, "parent", &["--priority", "high"]);
    add(
        &client,
        "sub-task",
        &["--parent", "ENG-1", "--label", "ready-for-agent"],
    );
    add(
        &client,
        "deep",
        &["--parent", "ENG-2", "--metadata", "ci.run=a b&c"],
    );
    add(
        &client,
        "review",
        &[
            "--type",
            "review",
            "--metadata-json",
            "ci.run=7",
            "--project",
            "launch",
        ],
    );
    add(
        &client,
        "done",
        &["--type", "done", "--due-at", "2026-12-31"],
    );
    add(&client, "blocked", &["--blocked-by", "ENG-1"]);

    let take = ["task", "take", "eng-3", "--session", "one", "--json"];
    let taken = as_human(&client, &take).json();
    let human = taken["assignee"]["handle"].as_str().unwrap();

    for (flags, expected) in [
        (&["--type", "done", "--type", "review"][..], "review, done"),
        (&["--status", "in review"], "review"),
        (&["--parent", "eng-1"], "sub-task"),
        (&["--below", "eng-1"], "sub-task, deep"),
        (&["--label", "Ready-for-agent"], "sub-task"),
        (
            &["--without-label", "ready-for-agent", "--type", "todo"],
            "parent, deep, blocked",
        ),
        (&["--metadata", "ci.run=a b&c"], "deep"),
        (&["--metadata-json", "ci.run=7"], "review"),
        (&["--project", "LAUNCH"], "review"),
        (&["--assignee", human], "deep"),
        (&["--assignee-session", "one"], "deep"),
        (&["--held"], "deep"),
        (&["--unheld", "--below", "ENG-1"], "sub-task"),
        (&["--priority", "high", "--priority", "low"], "parent"),
        (&["--blocked"], "blocked"),
        // `ENG-1` and `ENG-2` have open sub-tasks.
        (&["--ready"], ""),
        (&["--waits-for-review"], "review"),
        (
            &["--created-after", "2020-01-01", "--type", "review"],
            "review",
        ),
        (&["--created-before", "2020-01-01"], ""),
        (
            &["--updated-after", "2020-01-01", "--type", "review"],
            "review",
        ),
        (&["--updated-before", "2020-01-01"], ""),
        (&["--due-after", "2026-12-30", "--closed"], "done"),
        (
            &["--sort", "created_at", "--reverse", "--closed"],
            "blocked, done, review, deep, sub-task, parent",
        ),
    ] {
        assert_eq!(list(&client, flags), expected, "{flags:?}");
    }

    let next = ["task", "next", "--session", "two", "--below", "ENG-1"];

    assert_eq!(as_human(&client, &next).code, Some(3));

    let next = ["task", "next", "--session", "two", "--type", "review"];

    assert!(
        as_human(&client, &next)
            .success()
            .starts_with("ENG-4  review\n")
    );

    let text = as_human(&client, &["task", "list", "--blocked"]).success();

    assert!(text.ends_with("blocked  (Todo, blocked)\n"), "{text}");
    as_human(&client, &["task", "list", "--sort", "title"]).assert_error(2, "invalid_value");
    as_human(&client, &["task", "list", "--metadata", "ci.run"]).assert_error(2, "invalid_value");
}

/// A date is a full day, so the day itself is not after it and not before it.
#[test]
fn a_date_in_a_filter_excludes_that_day_in_the_time_zone_of_the_user() {
    let (client, _server) = with_lane();

    create(&client, &["--due-at", "2026-12-31T00:30:00+01:00"]);

    let count = |zone: &str, flag: &str, date: &str| {
        let arguments = ["task", "list", "--as", "human", "--json", flag, date];
        let listed = finish(
            client
                .command(&arguments)
                .env("TRASKER_WORKSPACE", "personal")
                .env("TZ", zone),
        );

        listed.json()["items"].as_array().unwrap().len()
    };

    for (zone, day_before, day, day_after) in [
        ("Europe/Paris", "2026-12-30", "2026-12-31", "2027-01-01"),
        ("America/New_York", "2026-12-29", "2026-12-30", "2026-12-31"),
    ] {
        assert_eq!(count(zone, "--due-after", day_before), 1);
        assert_eq!(count(zone, "--due-after", day), 0);
        assert_eq!(count(zone, "--due-before", day), 0);
        assert_eq!(count(zone, "--due-before", day_after), 1);
    }
}
