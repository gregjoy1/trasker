//! The commands for the workspace.

use std::fs;

use serde_json::Value;

use crate::{
    client_home::{ClientHome, finish},
    home::StopAtEnd,
    task::{as_human, with_input, with_lane},
};

#[test]
fn a_human_renames_the_workspace_and_an_agent_without_grants_reads_the_name() {
    let (client, _server) = with_lane();
    let before = client.run(&["workspace", "show", "--json"]).json();

    assert_eq!(client.run(&["workspace", "show"]).success(), "personal\n");

    client
        .run(&["workspace", "update", "--name", "work"])
        .assert_error(1, "access_denied");
    as_human(&client, &["workspace", "update", "--name", "My work"])
        .assert_error(2, "invalid_value");

    let renamed = as_human(&client, &["workspace", "update", "--name", "work"]);

    assert_eq!(renamed.stdout, "work\n", "{renamed:?}");
    assert!(
        renamed.stderr.contains("client configuration")
            && renamed.stderr.contains("server configuration")
            && renamed.stderr.contains("directories"),
        "{renamed:?}"
    );

    let after = client.run(&["workspace", "show", "--json"]).json();

    assert_eq!(after["id"], before["id"]);
    assert_eq!(after["name"], "work");

    let arguments = ["workspace", "update", "--name", "-", "--json"];
    let renamed = with_input(&client, b"play\n", &arguments);
    let notice: Value = serde_json::from_str(&renamed.stderr).unwrap();

    assert_eq!(notice["notice"]["code"], "local_names_stay");
    assert_eq!(renamed.json()["name"], "play");
}

#[test]
fn each_local_file_operates_under_the_old_name_after_a_rename() {
    let client = ClientHome::new();
    let project = client.home.path("project");

    fs::create_dir(&project).unwrap();

    let project = project.canonicalize().unwrap();

    client.configure(&format!(
        "{}[[directories]]\npath = \"{}\"\nworkspace = \"personal\"\n",
        client.usual_configuration(),
        project.display()
    ));

    let files = [
        "config/trasker/cli/config.toml",
        "config/trasker/server/personal.toml",
    ]
    .map(|path| client.home.path(path));
    let contents = || files.each_ref().map(|path| fs::read(path).unwrap());
    let before = contents();
    let _stop = StopAtEnd(&client.home, "personal");
    let server = |command| {
        let output = client.home.run(&[command, "personal"]);

        assert!(output.status.success(), "{output:?}");
    };

    server("start");
    as_human(&client, &["workspace", "update", "--name", "work"]).success();
    server("stop");
    server("start");

    // `run` selects the workspace `personal` of the client configuration.
    assert_eq!(client.run(&["workspace", "show"]).success(), "work\n");

    let from_directory = finish(client.command(&["workspace", "show"]).current_dir(&project));

    assert_eq!(from_directory.success(), "work\n");
    assert_eq!(contents(), before);

    // The new name selects nothing on this computer.
    let unknown = finish(&mut client.command(&["workspace", "show", "--workspace", "work"]));

    unknown.assert_error(2, "config_invalid");
}
