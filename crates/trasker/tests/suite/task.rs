use std::{fs, path::Path};

use serde_json::{Value, json};

use crate::{
    client::{capture, http_reply},
    client_home::{ClientHome, Finished, finish},
    home::Server,
    init::{AS_HUMAN, directory, git, repository, run_in},
};

/// A server with the lane `ENG`.
pub(crate) fn with_lane() -> (ClientHome, Server) {
    let client = ClientHome::new();
    let server = client.serve();

    add_lane(&client, "ENG");

    (client, server)
}

fn add_lane(client: &ClientHome, key: &str) {
    as_human(client, &["lane", "create", "A lane", "--key", key]).success();
}

pub(crate) fn as_human(client: &ClientHome, arguments: &[&str]) -> Finished {
    client.run(&[arguments, &["--as", "human"]].concat())
}

/// Creates a task in `ENG`, and gives its JSON.
pub(crate) fn create(client: &ClientHome, flags: &[&str]) -> Value {
    let arguments = ["task", "create", "Fix login", "--lane", "ENG", "--json"];

    as_human(client, &[&arguments[..], flags].concat()).json()
}

/// Runs `trasker` as the human with a pipe as its standard input. The shell makes
/// the pipe: a server that a parallel test starts could get a copy of a pipe of
/// this process, and the input would then not end.
pub(crate) fn with_input(client: &ClientHome, input: &[u8], arguments: &[&str]) -> Finished {
    let path = client.home.path("input");

    fs::write(&path, input).unwrap();

    let pipe = [
        "-c",
        r#"/bin/cat "$0" | "$@""#,
        path.to_str().unwrap(),
        env!("CARGO_BIN_EXE_trasker"),
    ];

    finish(
        client
            .home
            .command_of(
                Path::new("/bin/sh"),
                [&pipe[..], arguments, &["--as", "human"]].concat(),
            )
            .env("TRASKER_WORKSPACE", "personal"),
    )
}

#[test]
fn an_agent_creates_a_task_in_the_lane_of_the_directory_and_reads_it() {
    let client = ClientHome::new();
    let _server = client.serve();
    let shop = repository(&client, "Sites/shop");
    let worktree = client.home.path("elsewhere/fix");

    git(
        &client,
        &shop,
        &["worktree", "add", "--quiet", worktree.to_str().unwrap()],
    );
    run_in(&client, &shop, &AS_HUMAN).success();

    let created = run_in(
        &client,
        &shop,
        &[
            "task",
            "create",
            "Fix login",
            "--description",
            "It fails.\n\n  Look.",
            "--priority",
            "high",
        ],
    )
    .success();

    assert!(created.starts_with("SHOP-1  Fix login\n"), "{created}");
    assert!(!created.contains("It fails"), "{created}");

    // The worktree is not below the main checkout.
    let in_worktree = run_in(&client, &worktree, &["task", "create", "Add a cart"]).success();

    assert!(
        in_worktree.starts_with("SHOP-2  Add a cart\n"),
        "{in_worktree}"
    );

    let shown = run_in(&client, &worktree, &["task", "show", "shop-1"]).success();
    let task = run_in(&client, &worktree, &["task", "show", "SHOP-1", "--json"]).json();
    let created_at = task["created_at"]
        .as_str()
        .unwrap()
        .split_once('.')
        .unwrap()
        .0;

    assert_eq!(
        shown,
        format!(
            "SHOP-1  Fix login\n  Lane: SHOP\n  Status: Todo (todo)\n  Priority: high\n  Origin: internal\n  \
             Created: {created_at}+00:00 by agent\n  Changed: {created_at}+00:00\n  \
             Version: {}\n\nIt fails.\n\n  Look.\n",
            task["version"]
        )
    );
    assert_eq!(task["description"], "It fails.\n\n  Look.");
}

#[test]
fn a_flag_replaces_the_variable_and_the_variable_replaces_the_directory() {
    let (client, _server) = with_lane();
    let shop = directory(&client, "shop");

    add_lane(&client, "OPS");
    run_in(&client, &shop, &AS_HUMAN).success();

    let lane_of = |flags: &[&str], variables: &[(&str, &str)]| {
        let arguments = ["task", "create", "A task", "--json", "--as", "human"];
        let created = finish(
            client
                .command(&[&arguments[..], flags].concat())
                .envs(variables.iter().copied())
                .current_dir(&shop),
        );

        created.json()["lane"]["key"].as_str().unwrap().to_owned()
    };

    assert_eq!(lane_of(&[], &[]), "SHOP");
    assert_eq!(lane_of(&[], &[("TRASKER_LANE", "ops")]), "OPS");
    assert_eq!(
        lane_of(&["--lane", "eng"], &[("TRASKER_LANE", "OPS")]),
        "ENG"
    );
}

#[test]
fn without_a_selected_lane_a_new_task_is_refused() {
    let (client, _server) = with_lane();
    let refused = as_human(&client, &["task", "create", "A task"]);

    refused.assert_error(2, "invalid_value");
    assert!(refused.stderr.contains("--lane"));
}

/// The same key in a different workspace is a different lane.
#[test]
fn a_different_server_ignores_the_lane_of_the_directory() {
    let client = ClientHome::new();
    let _server = client.serve();
    let shop = directory(&client, "shop");

    client.home.init("work");
    client.configure(&format!(
        "{}{}",
        client.usual_configuration(),
        client
            .usual_configuration()
            .replace("workspaces.personal", "workspaces.work")
            .replace("/personal/", "/work/")
    ));

    let _other = client.home.serve("work");

    run_in(&client, &shop, &AS_HUMAN).success();

    let create = |flags: &[&str], replaced: bool| {
        let mut command = client.command(&[&["task", "create", "A task"], flags].concat());

        if replaced {
            let address = format!("unix://{}", client.home.socket("personal").display());

            command
                .env("TRASKER_CONNECTION", address)
                .env("TRASKER_TOKEN", client.home.secret("personal", "human"));
        }

        finish(command.current_dir(&shop))
    };
    let in_other = ["--workspace", "work", "--as", "human"];

    for refused in [create(&in_other, false), create(&[], true)] {
        refused.assert_error(2, "invalid_value");
        assert!(refused.stderr.contains("Nothing selects a lane"));
    }

    // The caller can still name the lane. Only `personal` has it.
    create(&[&in_other[..], &["--lane", "SHOP"]].concat(), false).assert_error(1, "not_found");
    create(&["--lane", "SHOP"], true).success();
    create(&["--workspace", "personal"], false).success();
}

#[test]
fn a_date_is_the_end_of_that_day_in_the_time_zone_of_the_user() {
    let (client, _server) = with_lane();
    let run = |zone: &str, due_at: &str, output: &[&str]| {
        let arguments = [
            "task", "create", "A task", "--lane", "ENG", "--as", "human", "--due-at", due_at,
        ];

        finish(
            client
                .command(&[&arguments[..], output].concat())
                .env("TRASKER_WORKSPACE", "personal")
                .env("TZ", zone),
        )
    };

    for (zone, due_at, utc) in [
        ("Europe/Paris", "2026-12-31", "2026-12-31T22:59:59.999Z"),
        ("Europe/Paris", "2026-07-01", "2026-07-01T21:59:59.999Z"),
        ("America/New_York", "2026-12-31", "2027-01-01T04:59:59.999Z"),
        // The clock changes on this day, so it has 25 hours.
        ("Europe/Paris", "2026-10-25", "2026-10-25T22:59:59.999Z"),
        // An offset does not need the time zone.
        (
            "Europe/Paris",
            "2026-12-31T17:00:00-05:00",
            "2026-12-31T22:00:00.000Z",
        ),
    ] {
        assert_eq!(
            run(zone, due_at, &["--json"]).json()["due_at"],
            utc,
            "{zone} {due_at}"
        );
    }

    let text = run("Europe/Paris", "2026-12-31", &[]).success();

    assert!(
        text.contains("\n  Due: 2026-12-31T23:59:59+01:00\n"),
        "{text}"
    );

    // A different day would be a silent mistake.
    run("Wrong/Zone", "2026-12-31", &[]).assert_error(2, "invalid_value");
}

#[test]
fn a_time_without_an_offset_is_refused() {
    let (client, _server) = with_lane();

    for due_at in [
        "2026-12-31T17:00:00",
        "2026-12-31 17:00",
        "2026-13-01",
        "26-12-31",
        "",
    ] {
        let refused = as_human(
            &client,
            &[
                "task", "create", "A task", "--lane", "ENG", "--due-at", due_at,
            ],
        );

        refused.assert_error(2, "invalid_value");
        assert!(refused.stderr.contains("offset"), "{refused:?}");
    }
}

#[test]
fn a_hyphen_reads_a_text_from_standard_input_exactly() {
    let (client, _server) = with_lane();
    let create = |input: &[u8], arguments: &[&str]| {
        with_input(
            &client,
            input,
            &[&["task", "create", "--lane", "ENG", "--json"], arguments].concat(),
        )
    };
    let text = "\n  # Plan\r\n\tä \u{1b}[31m\n\n";

    assert_eq!(
        create(text.as_bytes(), &["A task", "--description", "-"]).json()["description"],
        text
    );
    assert_eq!(
        create(b"A plan\r\n", &["A task", "--description", "-"]).json()["description"],
        "A plan\r\n"
    );

    let long = "ä".repeat(32 * 1_024);

    assert_eq!(
        create(long.as_bytes(), &["A task", "--description", "-"]).json()["description"],
        long
    );

    for (input, arguments, problem) in [
        (
            &b"one"[..],
            &["-", "--description", "-"][..],
            "Only one argument",
        ),
        (b"a\xffb", &["A task", "--description", "-"], "not UTF-8"),
        (b"", &["A task", "--description", "-"], "must not be empty"),
        (b"a\0b", &["A task", "--description", "-"], "NUL"),
    ] {
        let refused = create(input, arguments);

        assert_eq!(refused.code, Some(2), "{refused:?}");
        assert!(refused.stderr.contains(problem), "{refused:?}");
    }
}

#[test]
fn a_text_of_one_line_loses_exactly_one_line_end_of_standard_input() {
    let (client, _server) = with_lane();
    let create = |input: &str, flags: &[&str]| {
        with_input(
            &client,
            input.as_bytes(),
            &[&["task", "create", "-", "--lane", "ENG"], flags].concat(),
        )
    };

    for input in ["Fix login", "Fix login\n", "Fix login\r\n"] {
        assert_eq!(
            create(input, &["--json"]).json()["title"],
            "Fix login",
            "{input:?}"
        );
    }

    for input in [
        "Fix login\n\n",
        "Fix login\r\n\r\n",
        "Fix login\r",
        "\nFix login\n",
        "Fix\nlogin\n",
        "Fix login \n",
        "\n",
    ] {
        create(input, &[]).assert_error(2, "invalid_value");
    }
}

#[test]
fn a_text_above_its_limit_gives_the_limit_and_the_actual_size() {
    let (client, _server) = with_lane();
    let refused = with_input(
        &client,
        "a".repeat(65_537).as_bytes(),
        &[
            "task",
            "create",
            "A task",
            "--lane",
            "ENG",
            "--description",
            "-",
        ],
    );

    refused.assert_error(2, "too_large");
    assert!(refused.stderr.contains("65537"));
    assert!(refused.stderr.contains("65536"));
}

#[test]
fn a_status_comes_from_its_name_or_its_type() {
    let (client, _server) = with_lane();
    let status = |flags: &[&str]| create(&client, flags)["status"]["name"].clone();

    assert_eq!(status(&[]), "Todo");
    assert_eq!(status(&["--status", "in review"]), "In Review");
    assert_eq!(status(&["--type", "backlog"]), "Backlog");

    let refuse = |flags: &[&str]| {
        as_human(
            &client,
            &[&["task", "create", "A task", "--lane", "ENG"], flags].concat(),
        )
    };

    refuse(&["--status", "Doing"]).assert_error(1, "not_found");
    refuse(&["--status", "Todo", "--type", "todo"]).assert_error(2, "invalid_value");

    let unknown = refuse(&["--type", "open"]);

    unknown.assert_error(2, "invalid_value");
    assert!(unknown.stderr.contains("triage, backlog, todo"));
}

#[test]
fn a_hidden_task_and_a_missing_one_give_the_same_error() {
    let (client, _server) = with_lane();
    let show = |task: &str| client.run(&["task", "show", task]);
    let missing = show("ENG-1");
    let id = create(&client, &[])["id"].as_str().unwrap().to_owned();
    let hidden = show("ENG-1");

    missing.assert_error(1, "not_found");
    hidden.assert_error(1, "not_found");
    assert_eq!(hidden.stderr, missing.stderr);
    show(&id).assert_error(1, "not_found");

    assert!(
        as_human(&client, &["task", "show", &id])
            .success()
            .starts_with("ENG-1  ")
    );

    for wrong in ["ENG", "ENG-1/create", "", ".."] {
        show(wrong).assert_error(2, "invalid_value");
    }
}

#[test]
fn a_caller_that_cannot_read_its_task_gets_only_the_key() {
    let client = ClientHome::new();
    let reply = json!({"key": "ENG-1"}).to_string();

    for (flags, expected) in [(&[][..], "ENG-1\n"), (&["--json"], "{\"key\":\"ENG-1\"}\n")] {
        let (address, request) = capture(&client, http_reply("200 OK", &reply));
        let created = finish(
            client
                .command(&[&["task", "create", "A task", "--lane", "ENG"], flags].concat())
                .env("TRASKER_CONNECTION", address)
                .env("TRASKER_TOKEN", "secret"),
        );

        request.join().unwrap();
        fs::remove_file(client.home.path("other-socket")).unwrap();
        assert_eq!(created.success(), expected);
    }
}

#[test]
fn a_task_that_the_client_cannot_read_is_an_error_and_not_a_key() {
    let (client, _server) = with_lane();
    let mut task = create(&client, &[]);

    task["priority"] = "a new one".into();

    let (address, request) = capture(&client, http_reply("200 OK", &task.to_string()));
    let created = finish(
        client
            .command(&["task", "create", "A task", "--lane", "ENG"])
            .env("TRASKER_CONNECTION", address)
            .env("TRASKER_TOKEN", "secret"),
    );

    request.join().unwrap();
    created.assert_error(1, "internal_error");
}

/// The titles in the JSON of a list.
pub(crate) fn titles(list: &Value) -> Vec<&str> {
    list["items"]
        .as_array()
        .unwrap()
        .iter()
        .map(|task| task["title"].as_str().unwrap())
        .collect()
}

#[test]
fn a_list_shows_the_lane_of_the_directory_unless_a_flag_selects_others() {
    let (client, _server) = with_lane();
    let shop = directory(&client, "shop");
    let other = directory(&client, "other");

    add_lane(&client, "OPS");
    run_in(&client, &shop, &AS_HUMAN).success();

    for (title, lane, status) in [
        ("in shop", "SHOP", "todo"),
        ("in shop, closed", "SHOP", "done"),
        ("in eng", "ENG", "todo"),
        ("in ops", "OPS", "todo"),
    ] {
        let arguments = ["task", "create", title, "--lane", lane, "--type", status];

        as_human(&client, &arguments).success();
    }

    let list_in = |place: &Path, flags: &[&str], variables: &[(&str, &str)]| {
        let arguments = ["task", "list", "--json", "--as", "human", "--workspace"];
        let listed = finish(
            client
                .command(&[&arguments[..], &["personal"], flags].concat())
                .envs(variables.iter().copied())
                .current_dir(place),
        )
        .json();

        titles(&listed).join(", ")
    };

    for (flags, expected) in [
        (&[][..], "in shop"),
        (&["--closed"], "in shop, in shop, closed"),
        (&["--lane", "eng"], "in eng"),
        (&["--lane", "eng", "--lane", "OPS"], "in eng, in ops"),
        (&["--all-lanes"], "in shop, in eng, in ops"),
    ] {
        assert_eq!(list_in(&shop, flags, &[]), expected, "{flags:?}");
    }

    let variable = [("TRASKER_LANE", "ops")];

    assert_eq!(list_in(&shop, &[], &variable), "in ops");
    assert_eq!(list_in(&shop, &["--lane", "ENG"], &variable), "in eng");
    assert_eq!(list_in(&other, &[], &[]), "in shop, in eng, in ops");

    as_human(&client, &["task", "list", "--lane", "ENG", "--all-lanes"])
        .assert_error(2, "invalid_value");
    as_human(&client, &["task", "list", "--lane", "NONE"]).assert_error(1, "not_found");
}

#[test]
fn a_list_says_if_there_are_more_rows_and_how_to_continue() {
    let (client, _server) = with_lane();
    let list = |flags: &[&str]| as_human(&client, &[&["task", "list"], flags].concat());

    assert_eq!(list(&[]).success(), "No tasks.\n");

    for flags in [
        &["--description", "Look"][..],
        &["--priority", "urgent", "--due-at", "2026-12-31T16:00:00Z"],
        &[],
    ] {
        create(&client, flags);
    }

    let first = list(&["--limit", "2"]);
    let cursor = first
        .stderr
        .trim_end()
        .split_once("--after ")
        .unwrap()
        .1
        .to_owned();

    assert!(first.stderr.starts_with("Notice: There are more rows."));
    assert_eq!(
        first.success(),
        "ENG-2       urgent  Fix login  (Todo, due 2026-12-31T16:00:00+00:00)\n\
         ENG-1       medium  Fix login  (Todo, has a description)\n"
    );

    let second = list(&["--limit", "2", "--after", &cursor]);

    assert_eq!(second.stderr, "");
    assert_eq!(second.success(), "ENG-3       medium  Fix login  (Todo)\n");

    let first = list(&["--limit", "2", "--json"]);
    let notice: Value = serde_json::from_str(&first.stderr).unwrap();

    assert_eq!(notice["notice"]["code"], "more_rows");
    assert_eq!(first.json()["next_cursor"], cursor);

    let all = list(&["--limit", "1", "--all", "--json"]);

    assert_eq!(all.stderr, "");

    let all = all.json();

    assert_eq!(all["next_cursor"], Value::Null);
    assert_eq!(all["items"].as_array().unwrap().len(), 3);
    assert_eq!(all["items"][0].get("description"), None);

    list(&["--closed", "--after", &cursor]).assert_error(2, "cursor_mismatch");

    for limit in ["0", "201"] {
        let refused = list(&["--limit", limit]);

        refused.assert_error(2, "invalid_value");
        assert!(refused.stderr.contains("from 1 to 200"), "{refused:?}");
    }
}
