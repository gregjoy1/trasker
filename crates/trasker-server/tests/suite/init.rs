use std::{
    fs::{self, File, Permissions},
    io::Write,
    os::unix::{ffi::OsStrExt, fs::PermissionsExt},
    path::Path,
    process::Output,
};

use rustix::{
    fs::{Mode, OFlags},
    pty::{OpenptFlags, grantpt, openpt, ptsname, unlockpt},
};
use trasker_domain::access::Handle;
use trasker_operations::{
    access::SecretHash,
    store::{
        Store, StoreError,
        sqlite::{SqliteStore, StoreLock},
    },
};

use crate::home::{Home, stderr};

const STORE: &str = "data/trasker/personal/data/store.sqlite3";

/// Runs the program with a terminal as its input, and types the lines.
fn run_in_terminal(home: &Home, arguments: &[&str], lines: &str) -> Output {
    let controller = openpt(OpenptFlags::RDWR | OpenptFlags::NOCTTY).unwrap();

    grantpt(&controller).unwrap();
    unlockpt(&controller).unwrap();

    let name = ptsname(&controller, Vec::new()).unwrap();
    let terminal = rustix::fs::open(name, OFlags::RDWR | OFlags::NOCTTY, Mode::empty()).unwrap();

    File::from(controller.try_clone().unwrap())
        .write_all(lines.as_bytes())
        .unwrap();

    home.command(arguments).stdin(terminal).output().unwrap()
}

fn open_store(home: &Home) -> SqliteStore {
    let lock = StoreLock::acquire(&home.path(STORE)).unwrap();

    SqliteStore::open(lock).unwrap()
}

fn has_actor(home: &Home, handle: &str) -> bool {
    let store = open_store(home);
    let reader = store.reader().unwrap();

    reader
        .actor_by_handle(&Handle::new(handle).unwrap())
        .unwrap()
        .is_some()
}

fn assert_nothing_exists(home: &Home) {
    assert!(!home.path("data").exists());
    assert!(!home.path("config").exists());
    assert!(!home.path("home").exists());
}

/// The path and the contents of each file below a directory.
fn contents(directory: &Path) -> Vec<(std::path::PathBuf, Vec<u8>)> {
    let mut files = Vec::new();

    for entry in fs::read_dir(directory).unwrap() {
        let path = entry.unwrap().path();

        if path.is_dir() {
            files.extend(contents(&path));
        } else {
            files.push((path.clone(), fs::read(path).unwrap()));
        }
    }

    files.sort();
    files
}

#[test]
fn init_makes_a_complete_workspace() {
    let home = Home::new();
    let output = home.run(&["init", "personal", "--yes"]);

    assert!(output.status.success(), "{}", stderr(&output));
    assert!(stderr(&output).contains("A handle is permanent"));
    assert!(has_actor(&home, "greg-joy"));

    let store = open_store(&home);
    let reader = store.reader().unwrap();

    for token in ["human", "agent"] {
        let secret =
            fs::read_to_string(home.path(&format!("data/trasker/personal/tokens/{token}")))
                .unwrap();
        let saved = reader.token_by_hash(&SecretHash::of(&secret)).unwrap();

        assert_eq!(saved.unwrap().name().as_str(), token);
        assert!(!String::from_utf8_lossy(&output.stdout).contains(&secret));
        assert!(!stderr(&output).contains(&secret));
    }
}

#[test]
fn init_writes_the_server_configuration() {
    let home = Home::new();

    assert!(home.run(&["init", "personal", "--yes"]).status.success());

    let configuration = fs::read_to_string(home.path("config/trasker/server/personal.toml"));
    let workspace = home.path("data/trasker/personal");
    let workspace = workspace.display();

    assert_eq!(
        configuration.unwrap(),
        format!(
            "data_dir = \"{workspace}/data\"\n\
             socket = \"{workspace}/run/socket\"\n\
             \n\
             [snapshots]\n\
             directory = \"{workspace}/snapshots\"\n"
        )
    );
    assert!(home.path("data/trasker/personal/snapshots").is_dir());
    // It never changes the client configuration.
    assert!(!home.path("config/trasker/cli").exists());
}

#[test]
fn without_xdg_variables_init_uses_the_home_directory() {
    let home = Home::new();
    let status = home
        .command(["init", "personal", "--yes"])
        .env_remove("XDG_CONFIG_HOME")
        // The XDG rules ignore a path that is not absolute.
        .env("XDG_DATA_HOME", "data")
        .status()
        .unwrap();

    assert!(status.success());
    assert!(home.path("home/.local/share/trasker/personal").is_dir());
    assert!(
        home.path("home/.config/trasker/server/personal.toml")
            .is_file()
    );
}

#[test]
fn only_the_user_can_read_the_workspace() {
    let home = Home::new();

    assert!(home.run(&["init", "personal", "--yes"]).status.success());

    for (path, expected) in [
        ("data/trasker/personal", 0o700),
        ("data/trasker/personal/tokens", 0o700),
        ("data/trasker/personal/tokens/human", 0o600),
        ("data/trasker/personal/tokens/agent", 0o600),
        (STORE, 0o600),
    ] {
        let mode = fs::metadata(home.path(path)).unwrap().permissions().mode();

        assert_eq!(mode & 0o777, expected, "{path}");
    }
}

#[test]
fn the_files_of_the_store_contain_no_secret() {
    let home = Home::new();

    assert!(home.run(&["init", "personal", "--yes"]).status.success());

    for token in ["human", "agent"] {
        let secret = fs::read(home.path(&format!("data/trasker/personal/tokens/{token}"))).unwrap();

        for (path, contents) in contents(&home.path("data/trasker/personal/data")) {
            let found = contents.windows(secret.len()).any(|part| part == secret);

            assert!(!found, "{}", path.display());
        }
    }
}

#[test]
fn without_a_terminal_init_needs_yes() {
    let home = Home::new();
    let output = home.run(&["init", "personal", "--handle", "greg"]);

    assert_eq!(output.status.code(), Some(1));
    assert!(stderr(&output).contains("--yes"));
    assert_nothing_exists(&home);
}

#[test]
fn in_a_terminal_init_asks_for_the_handle() {
    for (lines, handle) in [
        ("\n", "greg-joy"),
        ("anna\n", "anna"),
        // It asks again after a wrong handle.
        ("Anna!\nagent\nanna\n", "anna"),
    ] {
        let home = Home::new();
        let output = run_in_terminal(&home, &["init", "personal"], lines);
        let text = stderr(&output);

        assert!(output.status.success(), "{text}");
        assert!(text.contains("A handle is permanent"), "{text}");
        assert!(text.contains("[greg-joy]"), "{text}");
        assert!(has_actor(&home, handle), "{handle}");
    }
}

#[test]
fn in_a_terminal_init_confirms_a_handle_from_the_flag() {
    for (line, accepted) in [("y\n", true), ("n\n", false), ("\n", false)] {
        let home = Home::new();
        let output = run_in_terminal(&home, &["init", "personal", "--handle", "anna"], line);

        assert_eq!(output.status.success(), accepted, "{}", stderr(&output));

        if accepted {
            assert!(has_actor(&home, "anna"));
        } else {
            assert_nothing_exists(&home);
        }
    }
}

#[test]
fn init_refuses_wrong_values() {
    for (arguments, code, message) in [
        (&["init", "My Work", "--yes"][..], 2, "workspace name"),
        (&["init", "../work", "--yes"], 2, "workspace name"),
        (
            &["init", "personal", "--yes", "--handle", "Greg"],
            2,
            "handle",
        ),
        (
            &["init", "personal", "--yes", "--handle", "agent"],
            1,
            "different actor",
        ),
    ] {
        let home = Home::new();
        let output = home.run(arguments);

        assert_eq!(output.status.code(), Some(code), "{arguments:?}");
        assert!(stderr(&output).contains(message), "{}", stderr(&output));
        assert_nothing_exists(&home);
    }
}

#[test]
fn init_refuses_a_socket_path_that_is_too_long() {
    let home = Home::new();
    let data = home.path(&"d".repeat(100));
    let output = home
        .command(["init", "personal", "--yes"])
        .env("XDG_DATA_HOME", &data)
        .output()
        .unwrap();
    let socket = data.join("trasker/personal/run/socket");
    let actual = socket.as_os_str().as_bytes().len();

    assert_eq!(output.status.code(), Some(1));
    assert!(
        stderr(&output).contains(&format!("{actual} bytes")),
        "{}",
        stderr(&output)
    );
    assert!(!data.exists());
    assert_nothing_exists(&home);
}

#[test]
fn init_refuses_a_workspace_that_exists() {
    for existing in [
        "data/trasker/personal",
        "config/trasker/server/personal.toml",
    ] {
        let home = Home::new();

        fs::create_dir_all(home.path(existing)).unwrap();

        let output = home.run(&["init", "personal", "--yes"]);
        let path = home.path(existing);

        assert_eq!(output.status.code(), Some(1));
        assert!(
            stderr(&output).contains(&path.display().to_string()),
            "{}",
            stderr(&output)
        );
        assert_eq!(contents(&home.path("")), []);
    }
}

#[test]
fn after_an_init_that_stopped_the_next_one_deletes_nothing() {
    let home = Home::new();
    let configurations = home.path("config/trasker/server");

    // The configuration is the last file, so this stops `init` just before it.
    fs::create_dir_all(&configurations).unwrap();
    fs::set_permissions(&configurations, Permissions::from_mode(0o500)).unwrap();

    let stopped = home.run(&["init", "personal", "--yes"]);
    let workspace = home.path("data/trasker/personal");
    let before = contents(&workspace);

    assert_eq!(stopped.status.code(), Some(1));
    assert!(stderr(&stopped).contains("is not complete"));
    assert!(before.len() >= 3, "a store and two tokens: {before:?}");

    fs::set_permissions(&configurations, Permissions::from_mode(0o700)).unwrap();

    let next = home.run(&["init", "personal", "--yes"]);

    assert_eq!(next.status.code(), Some(1));
    assert!(stderr(&next).contains(&workspace.display().to_string()));
    assert_eq!(contents(&workspace), before);
    assert_eq!(contents(&configurations), []);
}

#[test]
fn only_one_of_two_parallel_inits_makes_the_workspace() {
    let home = Home::new();
    let mut commands: Vec<_> = (0..4)
        .map(|_| home.command(["init", "personal", "--yes"]).spawn().unwrap())
        .collect();
    let succeeded = commands
        .iter_mut()
        .filter_map(|command| command.wait().unwrap().success().then_some(()))
        .count();

    assert_eq!(succeeded, 1);
    assert!(has_actor(&home, "greg-joy"));
}

#[test]
fn init_refuses_a_store_that_a_server_uses() {
    let home = Home::new();

    home.init("personal");

    let server = home.serve("personal");
    let output = home.run(&["init", "personal", "--yes"]);

    assert_eq!(output.status.code(), Some(1));
    assert!(stderr(&output).contains("exists already"));
    assert!(server.is_ready());

    // Also without its first check, `init` cannot get the store.
    assert!(matches!(
        StoreLock::acquire(&home.path(STORE)),
        Err(StoreError::InUse)
    ));
}

#[test]
fn init_writes_the_configuration_where_the_flag_says() {
    let home = Home::new();
    let configuration = home.path("other/personal.toml");
    let configuration = configuration.to_str().unwrap();
    let output = home.run(&["init", "personal", "--yes", "--config", configuration]);

    assert!(output.status.success(), "{}", stderr(&output));
    assert!(
        String::from_utf8_lossy(&output.stdout)
            .contains(&format!("start personal --config {configuration}"))
    );
    assert!(Path::new(configuration).is_file());
    assert!(!home.path("config").exists());
}
