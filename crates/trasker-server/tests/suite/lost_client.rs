//! Clients that go away while their commands wait.

use std::{io::Read, net::Shutdown};

use rusqlite::Connection;

use crate::home::{Home, send};

/// The test has the write lock of the database, so the first command waits for
/// it and all others wait in the queue. A client that closes only its own side
/// can still see that the server ends the connection. Thus the test knows that
/// the server saw the loss.
#[test]
fn the_server_skips_each_command_that_did_not_start_before_its_client_went() {
    let home = Home::new();

    home.init("personal");

    let server = home.serve("personal");
    let human = home.secret("personal", "human");
    let authorization = format!("Bearer {human}");
    let store = Connection::open(home.path("data/trasker/personal/data/store.sqlite3")).unwrap();

    store.execute_batch("BEGIN IMMEDIATE").unwrap();

    let clients: Vec<_> = (1..=5)
        .map(|number| {
            send(
                &home.socket("personal"),
                "POST",
                "/v1/lanes/create",
                &[("Authorization", &authorization)],
                &format!(r#"{{"key": "GONE{number}", "name": "A lane"}}"#),
            )
            .unwrap()
        })
        .collect();

    for mut client in clients {
        let mut reply = String::new();

        client.shutdown(Shutdown::Write).unwrap();
        client.read_to_string(&mut reply).unwrap();

        assert_eq!(reply, "", "the server did not see that the client went");
    }

    store.execute_batch("ROLLBACK").unwrap();

    // The queue keeps the order, so this reply comes after all other commands.
    let last = server.post(
        "/v1/lanes/create",
        &human,
        r#"{"key": "LAST", "name": "A lane"}"#,
    );
    let saved: i64 = store
        .query_row(
            "SELECT count(*) FROM lanes WHERE key <> 'LAST'",
            [],
            |row| row.get(0),
        )
        .unwrap();

    assert_eq!(last.status, 200);
    assert!(saved <= 1, "only one command can start, but {saved} did");
}
