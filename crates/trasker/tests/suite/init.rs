//! `trasker init`, and the directories of the client configuration.

use std::{
    fs::{self, Permissions},
    os::unix::fs::{PermissionsExt, symlink},
    path::{Path, PathBuf},
    process::{Command, Stdio},
};

use serde_json::json;

use crate::{
    client_home::{ClientHome, Finished, finish},
    home::run_in_terminal,
    task::as_human,
};

const CONFIGURATION: &str = "config/trasker/cli/config.toml";
pub(crate) const AS_HUMAN: [&str; 6] =
    ["init", "--workspace", "personal", "--yes", "--as", "human"];

/// Runs `trasker` in a directory, without any `TRASKER_` variable.
pub(crate) fn run_in(client: &ClientHome, directory: &Path, arguments: &[&str]) -> Finished {
    finish(client.command(arguments).current_dir(directory))
}

fn type_in(client: &ClientHome, directory: &Path, arguments: &[&str], lines: &str) -> Finished {
    Finished::new(&run_in_terminal(
        client.command(arguments).current_dir(directory),
        lines,
    ))
}

pub(crate) fn directory(client: &ClientHome, name: &str) -> PathBuf {
    let path = client.home.path(name);

    fs::create_dir_all(&path).unwrap();
    // `/tmp` is a symbolic link on macOS.
    path.canonicalize().unwrap()
}

pub(crate) fn git(client: &ClientHome, directory: &Path, arguments: &[&str]) -> String {
    finish(
        client
            .home
            .command_of(Path::new("git"), arguments)
            .env("PATH", std::env::var_os("PATH").unwrap())
            .current_dir(directory),
    )
    .success()
}

/// A real repository with one commit.
pub(crate) fn repository(client: &ClientHome, name: &str) -> PathBuf {
    let path = directory(client, name);

    git(client, &path, &["init", "--quiet"]);
    git(
        client,
        &path,
        &[
            "-c",
            "user.name=Greg",
            "-c",
            "user.email=greg@example.com",
            "commit",
            "--quiet",
            "--allow-empty",
            "--message=Start",
        ],
    );

    path
}

fn configuration(client: &ClientHome) -> String {
    fs::read_to_string(client.home.path(CONFIGURATION)).unwrap()
}

fn lanes(client: &ClientHome) -> String {
    client.run(&["lane", "list", "--as", "human"]).success()
}

fn names_of(directory: &Path) -> Vec<String> {
    let mut names: Vec<_> = fs::read_dir(directory)
        .unwrap()
        .map(|entry| entry.unwrap().file_name().into_string().unwrap())
        .collect();

    names.sort();
    names
}

#[test]
fn after_init_the_repository_and_its_worktrees_need_no_flags() {
    let client = ClientHome::new();
    let _server = client.serve();
    let shop = repository(&client, "Sites/shop");
    let worktree = client.home.path("elsewhere/fix");

    git(
        &client,
        &shop,
        &["worktree", "add", "--quiet", worktree.to_str().unwrap()],
    );

    // Also in a linked worktree, it connects the main checkout.
    let connected = run_in(&client, &worktree, &AS_HUMAN);

    for value in [
        &format!("Directory: {}", shop.display()),
        "Workspace: personal",
        "Lane: SHOP (shop), a new lane",
        CONFIGURATION,
    ] {
        assert!(connected.stderr.contains(value), "{connected:?}");
    }

    connected.success();

    let below = directory(&client, "elsewhere/fix/src");

    for place in [&shop, &worktree, &below] {
        // The agent sees the lane, so it has a grant on it.
        let listed = run_in(&client, place, &["lane", "list"]);

        assert_eq!(listed.stderr, "", "{}", place.display());
        assert_eq!(listed.success(), "SHOP        shop\n");
    }

    assert_eq!(names_of(&shop), [".git"]);
    assert_eq!(git(&client, &shop, &["status", "--porcelain"]), "");
    run_in(&client, &client.home.path("Sites"), &["lane", "list"])
        .assert_error(2, "workspace_not_selected");
}

#[test]
fn without_a_terminal_init_needs_the_workspace_and_yes() {
    let client = ClientHome::new();
    let _server = client.serve();
    let shop = directory(&client, "shop");
    let before = configuration(&client);

    for arguments in [
        &["init", "--as", "human"][..],
        &["init", "--yes", "--as", "human"],
        &["init", "--workspace", "personal", "--as", "human"],
    ] {
        let refused = finish(
            client
                .command(arguments)
                // The variable goes away, and the entry stays.
                .env("TRASKER_WORKSPACE", "personal")
                .current_dir(&shop),
        );

        refused.assert_error(1, "confirmation_required");
        assert!(refused.stderr.contains("--yes"));

        let names_the_variable = refused.stderr.contains("TRASKER_WORKSPACE");

        assert_eq!(names_the_variable, !arguments.contains(&"--workspace"));
    }

    assert_eq!(configuration(&client), before);
    assert_eq!(lanes(&client), "No lanes.\n");
}

#[test]
fn a_directory_with_an_entry_stays_as_it_is() {
    let client = ClientHome::new();
    let _server = client.serve();
    let shop = directory(&client, "shop");

    run_in(&client, &shop, &AS_HUMAN).success();

    let before = configuration(&client);

    for arguments in [&["init"][..], &[&AS_HUMAN[..], &["--lane", "Web"]].concat()] {
        let shown = run_in(&client, &shop, arguments).success();

        assert!(shown.contains("nothing changed"), "{shown}");
        assert!(shown.contains("Workspace: personal"), "{shown}");
        assert!(shown.contains("Lane: SHOP"), "{shown}");
    }

    assert_eq!(configuration(&client), before);
    assert_eq!(lanes(&client), "SHOP        shop\n");
}

#[test]
fn init_adds_a_workspace_that_is_not_in_the_configuration() {
    let client = ClientHome::new();
    let _server = client.serve();
    let shop = directory(&client, "shop");

    fs::remove_dir_all(client.home.path("config/trasker/cli")).unwrap();

    let connected = run_in(&client, &shop, &AS_HUMAN);

    assert!(connected.stderr.contains("default token agent"));
    assert!(connected.success().contains("--as human"));
    assert!(configuration(&client).contains("default_as = \"agent\""));

    // The default token is the agent, and it cannot make a lane.
    run_in(&client, &shop, &["lane", "create", "Web", "--key", "WEB"])
        .assert_error(1, "access_denied");

    let missing = run_in(
        &client,
        &directory(&client, "web"),
        &["init", "--workspace", "work", "--yes"],
    );

    missing.assert_error(2, "config_invalid");
    assert!(missing.stderr.contains("trasker-server init work"));
}

#[test]
fn init_keeps_the_text_and_the_link_of_the_configuration() {
    let client = ClientHome::new();
    let _server = client.serve();
    let shop = directory(&client, "shop");
    let elsewhere = client.home.path("dotfiles.toml");
    let text = format!("# My comment\n{}# The end", client.usual_configuration());

    fs::write(&elsewhere, &text).unwrap();
    fs::set_permissions(&elsewhere, Permissions::from_mode(0o600)).unwrap();
    fs::remove_file(client.home.path(CONFIGURATION)).unwrap();
    symlink(&elsewhere, client.home.path(CONFIGURATION)).unwrap();

    run_in(&client, &shop, &AS_HUMAN).success();

    assert!(client.home.path(CONFIGURATION).is_symlink());
    assert_eq!(
        fs::read_to_string(&elsewhere).unwrap(),
        format!(
            "{text}\n\n[[directories]]\npath = \"{}\"\nworkspace = \"personal\"\nlane = \"SHOP\"\n",
            shop.display()
        )
    );
    assert_eq!(
        fs::metadata(&elsewhere).unwrap().permissions().mode() & 0o777,
        0o600
    );
    assert_eq!(
        names_of(&client.home.path("config/trasker/cli")),
        ["config.toml"]
    );
}

#[test]
fn init_runs_at_the_same_time_all_keep_their_entries() {
    let client = ClientHome::new();
    let _server = client.serve();

    // Each run finds no configuration, so each one wants to add the workspace.
    fs::remove_dir_all(client.home.path("config/trasker/cli")).unwrap();

    let runs: Vec<_> = (0..20)
        .map(|number| {
            let shop = directory(&client, &format!("shop{number}"));
            let key = format!("SHOP{number}");
            let process = client
                .command(&[&AS_HUMAN[..], &["--key", &key]].concat())
                .current_dir(&shop)
                .stdout(Stdio::piped())
                .stderr(Stdio::piped())
                .spawn()
                .unwrap();

            (shop, process)
        })
        .collect();

    let shops: Vec<_> = runs
        .into_iter()
        .map(|(shop, process)| {
            Finished::new(&process.wait_with_output().unwrap()).success();
            shop
        })
        .collect();
    let configuration = configuration(&client);

    for shop in shops {
        let entry = format!("path = \"{}\"\n", shop.display());

        assert_eq!(configuration.matches(&entry).count(), 1, "{configuration}");
    }

    assert_eq!(configuration.matches("[workspaces.personal]").count(), 1);
}

#[test]
fn init_refuses_a_link_to_a_missing_file_before_it_makes_a_lane() {
    let client = ClientHome::new();
    let _server = client.serve();
    let shop = directory(&client, "shop");
    let link = client.home.path(CONFIGURATION);

    fs::remove_file(&link).unwrap();
    symlink(client.home.path("missing.toml"), &link).unwrap();

    let refused = run_in(&client, &shop, &AS_HUMAN);

    refused.assert_error(2, "config_invalid");
    assert!(refused.stderr.contains("symbolic link"), "{refused:?}");
    assert!(link.is_symlink());
    assert!(!client.home.path("missing.toml").exists());

    fs::remove_file(&link).unwrap();
    client.configure(&client.usual_configuration());
    assert_eq!(lanes(&client), "No lanes.\n");
}

#[test]
fn init_refuses_a_read_only_file_before_it_makes_a_lane() {
    let client = ClientHome::new();
    let _server = client.serve();
    let shop = directory(&client, "shop");
    let before = configuration(&client);

    fs::set_permissions(
        client.home.path(CONFIGURATION),
        Permissions::from_mode(0o444),
    )
    .unwrap();

    run_in(&client, &shop, &AS_HUMAN).assert_error(2, "config_invalid");

    assert_eq!(configuration(&client), before);
    assert_eq!(lanes(&client), "No lanes.\n");
}

#[test]
fn init_refuses_a_file_that_it_cannot_extend_before_it_makes_a_lane() {
    let client = ClientHome::new();
    let _server = client.serve();
    let shop = directory(&client, "shop");

    client.configure(&format!(
        "directories = []\n{}",
        client.usual_configuration()
    ));

    let refused = run_in(&client, &shop, &AS_HUMAN);

    refused.assert_error(2, "config_invalid");
    assert!(refused.stderr.contains("nothing changed"));
    assert!(refused.stderr.contains("[[directories]]\npath = "));
    assert_eq!(lanes(&client), "No lanes.\n");
}

#[test]
fn init_refuses_a_directory_that_it_cannot_write_before_it_makes_a_lane() {
    let client = ClientHome::new();
    let _server = client.serve();
    let shop = directory(&client, "shop");
    let place = client.home.path("config/trasker/cli");
    let before = configuration(&client);

    fs::set_permissions(&place, Permissions::from_mode(0o500)).unwrap();

    let stopped = run_in(&client, &shop, &AS_HUMAN);

    fs::set_permissions(&place, Permissions::from_mode(0o700)).unwrap();
    stopped.assert_error(2, "config_invalid");
    assert!(stopped.stderr.contains("run trasker init again"));
    assert_eq!(configuration(&client), before);
    assert_eq!(lanes(&client), "No lanes.\n");
}

#[test]
fn after_a_failure_that_left_only_the_lane_init_finds_the_lane() {
    let client = ClientHome::new();
    let server = client.serve();
    let shop = directory(&client, "shop");
    let request = json!({"key": "SHOP", "name": "shop", "local_agent_works": true});
    let created = server.post(
        "/v1/lanes/create",
        &client.home.secret("personal", "human"),
        &request.to_string(),
    );

    assert_eq!(created.error_code(), None);

    // The agent got its access together with the lane.
    let next = run_in(
        &client,
        &shop,
        &["init", "--workspace", "personal", "--yes"],
    );

    assert!(next.stderr.contains("a lane that exists"), "{next:?}");
    next.success();
    assert_eq!(lanes(&client), "SHOP        shop\n");
    run_in(&client, &shop, &["lane", "list"]).success();
}

/// One page has a maximum of 200 lanes.
#[test]
fn init_finds_a_lane_that_is_not_on_the_first_page() {
    let client = ClientHome::new();
    let server = client.serve();
    let human = client.home.secret("personal", "human");
    let shop = directory(&client, "shop");
    let keys = (0..200).map(|number| format!("A{number}"));

    for key in keys.chain(["SHOP".to_owned()]) {
        let name = if key == "SHOP" { "shop" } else { "Other" };
        let request = json!({"key": key, "name": name}).to_string();
        let created = server.post("/v1/lanes/create", &human, &request);

        assert_eq!(created.error_code(), None);
    }

    let found = run_in(&client, &shop, &AS_HUMAN);

    assert!(found.stderr.contains("a lane that exists"), "{found:?}");
    found.success();
}

#[test]
fn the_agent_cannot_make_a_lane() {
    let client = ClientHome::new();
    let _server = client.serve();
    let shop = directory(&client, "shop");
    let before = configuration(&client);
    let refused = run_in(
        &client,
        &shop,
        &["init", "--workspace", "personal", "--yes"],
    );

    refused.assert_error(1, "access_denied");
    assert!(refused.stderr.contains("admin"));
    assert!(!refused.stderr.contains("--as"));
    assert_eq!(configuration(&client), before);
    assert_eq!(lanes(&client), "No lanes.\n");
}

/// The local agent has `work` on the first lane, and that gives it no right to
/// add a second one.
#[test]
fn only_the_human_adds_a_later_lane_and_the_local_agent_gets_work_on_it() {
    let client = ClientHome::new();
    let _server = client.serve();
    let web = directory(&client, "web");

    run_in(&client, &directory(&client, "shop"), &AS_HUMAN).success();

    let before = configuration(&client);
    let init = ["init", "--workspace", "personal", "--yes", "--as", "agent"];

    run_in(&client, &web, &init).assert_error(1, "access_denied");
    assert_eq!(configuration(&client), before);
    assert_eq!(lanes(&client), "SHOP        shop\n");

    run_in(&client, &web, &AS_HUMAN).success();
    assert_eq!(lanes(&client), "SHOP        shop\nWEB         web\n");

    // `task take` needs `work`. The default token is the agent.
    run_in(&client, &web, &["task", "create", "One"]).success();
    run_in(&client, &web, &["task", "take", "WEB-1"]).success();
    run_in(&client, &web, &["lane", "update", "WEB", "--name", "Site"])
        .assert_error(1, "access_denied");
}

#[test]
fn only_init_creates_a_configuration_that_the_caller_names() {
    let client = ClientHome::new();
    let _server = client.serve();
    let shop = directory(&client, "shop");
    let other = client.home.path("other/client.toml");
    let named =
        |command: &mut Command| finish(command.env("TRASKER_CONFIG", &other).current_dir(&shop));

    named(&mut client.command(&["lane", "list"])).assert_error(2, "config_invalid");
    assert!(!other.exists());

    named(&mut client.command(&AS_HUMAN)).success();
    named(&mut client.command(&["lane", "list"])).success();
    assert!(!configuration(&client).contains("directories"));
}

#[test]
fn two_directories_can_use_one_lane() {
    let client = ClientHome::new();
    let _server = client.serve();
    let with = |name: &str, flags: &[&str]| {
        run_in(
            &client,
            &directory(&client, name),
            &[&AS_HUMAN[..], flags].concat(),
        )
    };

    with("api", &["--lane", "Web shop", "--key", "shop"]).success();

    // By its name, by its key, and by its key in the place of a name.
    for (name, flags) in [
        ("one", ["--lane", "Web shop"]),
        ("two", ["--key", "SHOP"]),
        ("three", ["--lane", "shop"]),
    ] {
        with(name, &flags).success();
    }

    assert_eq!(lanes(&client), "SHOP        Web shop\n");
    assert_eq!(configuration(&client).matches("lane = \"SHOP\"").count(), 4);

    // Its suggested key belongs to the lane of a different name.
    with("four", &["--lane", "s hop"]).assert_error(2, "invalid_value");
    with("four", &["--lane", "Mail", "--key", "SHOP"]).assert_error(2, "invalid_value");
    // No key comes from this name.
    with("four", &["--lane", "山田"]).assert_error(2, "invalid_value");

    with("four", &["--lane", "Web shop", "--key", "WEB"]).success();

    let unclear = with("five", &["--lane", "Web shop"]);

    unclear.assert_error(2, "invalid_value");
    assert!(unclear.stderr.contains("--key"));
}

/// The answer is the same for a token that sees only a part of the lane.
#[test]
fn init_refuses_an_archived_lane() {
    let client = ClientHome::new();
    let _server = client.serve();
    let human = |arguments: &[&str]| client.run(&[arguments, &["--as", "human"]].concat());
    let shop = directory(&client, "shop");
    let before = configuration(&client);

    human(&["lane", "create", "Shop", "--key", "SHOP"]).success();
    human(&["grant", "give", "agent", "submit", "--lane", "SHOP"]).success();
    human(&["lane", "archive", "SHOP"]).success();

    for flags in [["--lane", "Shop"], ["--lane", "shop"], ["--key", "shop"]] {
        for token in ["human", "agent"] {
            let identity = ["init", "--workspace", "personal", "--yes", "--as", token];
            let refused = run_in(&client, &shop, &[&identity[..], &flags].concat());

            refused.assert_error(1, "archived");
            assert!(refused.stderr.contains("admin"), "{refused:?}");
            assert!(refused.stderr.contains("trasker lane restore SHOP"));
        }
    }

    assert_eq!(configuration(&client), before);

    human(&["lane", "restore", "SHOP"]).success();
    run_in(
        &client,
        &shop,
        &[&AS_HUMAN[..], &["--lane", "Shop"]].concat(),
    )
    .success();
}

#[test]
fn in_a_terminal_init_asks_for_the_values_and_then_confirms() {
    let client = ClientHome::new();
    let _server = client.serve();
    let web_shop = directory(&client, "web-shop");
    let init = |lines: &str| type_in(&client, &web_shop, &["init", "--as", "human"], lines);
    let before = configuration(&client);

    for lines in ["personal\n\n\n\n", "personal\n\n\nn\n"] {
        let declined = init(lines);

        assert_eq!(declined.code, Some(1));
        assert!(declined.stderr.contains("changed nothing"));
    }

    assert_eq!(configuration(&client), before);
    assert_eq!(lanes(&client), "No lanes.\n");

    let connected = init("\npersonal\nThe shop\nweb\ny\n");

    for text in [
        "Workspace (personal): ",
        "Lane name [web-shop]: ",
        "Lane key [THESHOP]: ",
        "Lane: WEB (The shop), a new lane",
    ] {
        assert!(connected.stderr.contains(text), "{connected:?}");
    }

    connected.success();
    assert_eq!(lanes(&client), "WEB         The shop\n");

    // For a lane that exists, there is no question for the key.
    let other = directory(&client, "other");
    let connected = type_in(
        &client,
        &other,
        &["init", "--as", "human"],
        "personal\nWEB\ny\n",
    );

    assert!(!connected.stderr.contains("Lane key"));
    connected.success();
}

#[test]
fn init_refuses_a_replaced_connection() {
    let client = ClientHome::new();
    let shop = directory(&client, "shop");
    let refused = finish(
        client
            .command(&AS_HUMAN)
            .env("TRASKER_CONNECTION", "unix:///other")
            .current_dir(shop),
    );

    refused.assert_error(2, "invalid_value");
}

#[test]
fn init_gives_json_on_request() {
    let client = ClientHome::new();
    let _server = client.serve();
    let shop = directory(&client, "shop");
    let init = || run_in(&client, &shop, &[&AS_HUMAN[..], &["--json"]].concat());
    let first = init();
    let notice: serde_json::Value = serde_json::from_str(&first.stderr).unwrap();
    let first = first.json();
    let second = init().json();

    assert_eq!(notice["notice"]["code"], "init_values");
    assert_eq!(first["directory"], shop.to_str().unwrap());
    assert_eq!(first["lane"], "SHOP");
    assert_eq!(
        (&first["changed"], &first["lane_created"]),
        (&true.into(), &true.into())
    );
    assert_eq!(second["lane"], "SHOP");
    assert_eq!(second["changed"], false);
}

#[test]
fn the_longest_path_selects_the_entry_after_symbolic_links() {
    let client = ClientHome::new();
    let _server = client.serve();
    let shop = directory(&client, "home/Sites/shop/src");
    let similar = directory(&client, "home/Sites/shop-web");
    let link = client.home.path("link");

    symlink(client.home.path("home/Sites/shop"), &link).unwrap();

    // Only `personal` exists, so `other` shows that its entry was selected.
    client.configure(&format!(
        "{}[[directories]]\npath = \"{}\"\nworkspace = \"personal\"\n\
         [[directories]]\npath = \"~/Sites\"\nworkspace = \"other\"\n",
        client.usual_configuration(),
        link.display(),
    ));

    run_in(&client, &shop, &["lane", "list"]).success();
    run_in(&client, &link.join("src"), &["lane", "list"]).success();

    // A name that only starts in the same way is a different directory.
    let refused = run_in(&client, &similar, &["lane", "list"]);

    refused.assert_error(2, "config_invalid");
    assert!(refused.stderr.contains("no workspace other"));

    // The flag replaces the entry, and so does a full connection.
    run_in(
        &client,
        &similar,
        &["lane", "list", "--workspace", "personal"],
    )
    .success();
    finish(
        client
            .command(&["lane", "list"])
            .env(
                "TRASKER_CONNECTION",
                format!("unix://{}", client.home.socket("personal").display()),
            )
            .env("TRASKER_TOKEN", client.home.secret("personal", "agent"))
            .current_dir(&similar),
    )
    .success();
}

#[test]
fn the_path_of_an_entry_must_be_absolute() {
    let client = ClientHome::new();

    client.configure(&format!(
        "{}[[directories]]\npath = \"Sites\"\nworkspace = \"personal\"\n",
        client.usual_configuration(),
    ));

    let refused = client.run(&["lane", "list"]);

    refused.assert_error(2, "config_invalid");
    assert!(refused.stderr.contains("absolute"));
}

#[test]
fn a_deactivated_local_agent_gets_work_that_operates_after_a_reactivate() {
    let client = ClientHome::new();
    let _server = client.serve();
    let shop = directory(&client, "shop");
    let create = ["task", "create", "Fix login"];

    as_human(&client, &["actor", "deactivate", "agent"]).success();
    run_in(&client, &shop, &AS_HUMAN).success();

    let grants = as_human(&client, &["grant", "list"]).success();

    assert!(
        grants
            .lines()
            .any(|line| line.contains("agent") && line.contains("work") && line.contains("SHOP")),
        "{grants}"
    );
    run_in(&client, &shop, &create).assert_error(1, "token_invalid");
    as_human(&client, &["actor", "reactivate", "agent"]).success();
    run_in(&client, &shop, &create).success();
}
