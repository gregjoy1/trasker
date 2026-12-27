use std::fs;

use crate::{client_home::finish, home::Home};

#[test]
fn the_guide_needs_no_server_and_no_configuration() {
    let home = Home::new();
    let trasker = env!("CARGO_BIN_EXE_trasker").as_ref();
    let guide = finish(&mut home.command_of(trasker, ["guide"]));

    assert_eq!(guide.stderr, "");
    assert!(guide.success().starts_with("# Work with trasker\n"));
}

#[test]
fn the_guide_operates_when_the_setup_is_broken() {
    let home = Home::new();
    let trasker = env!("CARGO_BIN_EXE_trasker").as_ref();
    let configuration = home.path("broken.toml");

    fs::write(&configuration, "not TOML").unwrap();

    let guide = finish(
        home.command_of(trasker, ["guide"])
            .env("TRASKER_CONFIG", &configuration)
            .env("TRASKER_WORKSPACE", "missing")
            .env("TRASKER_CONNECTION", "wrong")
            .env("TRASKER_TIMEOUT", "wrong"),
    );

    assert_eq!(guide.stderr, "");
    assert!(guide.success().starts_with("# Work with trasker\n"));
}
