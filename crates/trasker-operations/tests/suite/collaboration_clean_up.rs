//! The clean-up of unused uploads and files.

use std::{
    mem,
    sync::atomic::{AtomicBool, AtomicUsize, Ordering},
    thread,
};

use serde_json::json;
use trasker_domain::{ActorId, Timestamp, UploadId};
use trasker_operations::{
    Clock, SystemClock,
    artifact_store::{ArtifactStore, StoredFile, Upload, find_unused, remove_unused},
    collaboration::{add_artifact, archive_artifact},
    store::Store,
};
use uuid::Uuid;

use crate::{
    collaboration_file::{HTML, add, count, download, new, upload, with_tasks},
    common::{TestWorkspace, artifacts, change_store, human, refused, run},
};

pub(crate) const DAY: i64 = 86_400_000;

/// The time of the computer gives an upload its age, so the tests count from it.
pub(crate) fn after(millis: i64) -> Timestamp {
    Timestamp::from_unix_millis(SystemClock.now().unix_millis() + millis)
}

fn find(workspace: &TestWorkspace, now: Timestamp) -> Vec<StoredFile> {
    find_unused(&workspace.test.store, &workspace.test.artifacts, now).unwrap()
}

fn remove(workspace: &TestWorkspace, files: &[StoredFile]) {
    for file in files {
        remove_unused(&workspace.test.store, &workspace.test.artifacts, file).unwrap();
    }
}

pub(crate) fn clean_up(workspace: &TestWorkspace, now: Timestamp) {
    remove(workspace, &find(workspace, now));
}

/// Leaves a file without an artifact, like a failure between the move and the save.
fn leave_file(workspace: &TestWorkspace, id: u128, contents: &str) {
    let id = UploadId::new(Uuid::from_u128(id));
    let owner = ActorId::new(Uuid::from_u128(1));
    let mut writer = workspace.test.artifacts.start_upload(id, owner).unwrap();

    writer.write(contents.as_bytes()).unwrap();

    // A command also has the writer during its move. When it goes, nothing is saved.
    let _writer = workspace.test.store.writer().unwrap();
    let hash = writer.finish().unwrap();

    workspace
        .test
        .artifacts
        .keep(&Upload { id, owner, hash })
        .unwrap();
}

#[test]
fn an_upload_that_no_command_used_goes_after_one_day() {
    let workspace = with_tasks();
    let sent = upload(&workspace, HTML);

    clean_up(&workspace, after(DAY - 60_000));
    assert_eq!(count(&workspace, "uploads"), 1);

    clean_up(&workspace, after(DAY));
    assert_eq!(count(&workspace, "uploads"), 0);
    refused(
        run(&workspace, &workspace.agent(), add_artifact, &new(&sent)),
        "not_found",
    );
}

#[test]
fn an_upload_that_a_dead_server_received_goes_at_once() {
    let mut workspace = with_tasks();
    let start = |workspace: &TestWorkspace, id| {
        let id = UploadId::new(Uuid::from_u128(id));
        let owner = ActorId::new(Uuid::from_u128(1));
        let mut writer = workspace.test.artifacts.start_upload(id, owner).unwrap();

        writer.write(b"rep").unwrap();
        writer
    };

    // A kill runs no code of the writer.
    mem::forget(start(&workspace, 2));
    workspace.test.artifacts = artifacts(&workspace.test.directory);

    let in_progress = start(&workspace, 3);

    assert_eq!(count(&workspace, "uploads"), 2);
    // Not even a very slow upload is removed while it continues.
    clean_up(&workspace, after(10 * DAY));
    assert_eq!(count(&workspace, "uploads"), 1);
    in_progress.finish().unwrap();
}

#[test]
fn a_file_without_an_artifact_goes_and_all_others_stay() {
    let workspace = with_tasks();
    let visible = add(&workspace, "visible");
    let archived = add(&workspace, "archived");

    human(
        &workspace,
        archive_artifact,
        &json!({"artifact": archived.id}),
    );
    change_store(
        &workspace,
        "CREATE TRIGGER no_artifact BEFORE INSERT ON artifacts
         BEGIN SELECT RAISE(ABORT, 'a part of the test'); END",
    );

    let request = new(&upload(&workspace, HTML));

    refused(
        run(&workspace, &workspace.agent(), add_artifact, &request),
        "storage_failed",
    );
    assert_eq!(count(&workspace, "files"), 3);

    clean_up(&workspace, after(10 * DAY));
    assert_eq!(count(&workspace, "files"), 2);

    for (artifact, contents) in [(visible, "visible"), (archived, "archived")] {
        assert_eq!(
            download(&workspace, &workspace.agent(), artifact.id).unwrap(),
            contents
        );
    }
}

#[test]
fn an_upload_with_the_contents_of_an_unused_file_keeps_its_file() {
    // The command can come before the deletion, or after it.
    for is_command_first in [true, false] {
        let workspace = with_tasks();

        leave_file(&workspace, 2, HTML);

        let sent = upload(&workspace, HTML);
        let unused = find(&workspace, after(0));

        assert_eq!(unused.len(), 1);

        if !is_command_first {
            remove(&workspace, &unused);
            assert_eq!(count(&workspace, "files"), 0);
        }

        let added = run(&workspace, &workspace.agent(), add_artifact, &new(&sent)).unwrap();

        remove(&workspace, &unused);
        assert_eq!(
            download(&workspace, &workspace.agent(), added.id).unwrap(),
            HTML
        );
    }
}

#[test]
fn an_expired_upload_that_a_command_used_keeps_its_file() {
    let workspace = with_tasks();
    let sent = upload(&workspace, HTML);
    let unused = find(&workspace, after(DAY));

    assert_eq!(unused.len(), 1);

    let added = run(&workspace, &workspace.agent(), add_artifact, &new(&sent)).unwrap();

    remove(&workspace, &unused);
    assert_eq!(
        download(&workspace, &workspace.agent(), added.id).unwrap(),
        HTML
    );
}

/// Here nothing puts the commands and the deletions in one queue, so the test also
/// needs the transaction. Each content is left as an unused file, and then sent only
/// one time, so no later command repairs a file that was wrongly deleted.
#[test]
fn uploads_and_clean_up_at_the_same_time_lose_no_file() {
    const SENDERS: usize = 4;
    const CONTENTS: usize = 20;

    let workspace = with_tasks();
    let is_done = AtomicBool::new(false);
    let removed = AtomicUsize::new(0);
    let added = thread::scope(|scope| {
        let senders: Vec<_> = (0..SENDERS)
            .map(|sender| {
                let workspace = &workspace;

                scope.spawn(move || {
                    (0..CONTENTS)
                        .filter_map(|number| {
                            let contents = format!("report {number} of {sender}");
                            let id = 1 + sender * CONTENTS + number;

                            leave_file(workspace, id as u128, &contents);

                            let request = new(&upload(workspace, &contents));
                            let result = run(workspace, &workspace.agent(), add_artifact, &request);

                            match result {
                                Ok(artifact) => Some((artifact, contents)),
                                // The clean-up removed the upload first.
                                Err(error) => {
                                    assert_eq!(error.code, "not_found", "{error:?}");
                                    None
                                }
                            }
                        })
                        .collect::<Vec<_>>()
                })
            })
            .collect();

        scope.spawn(|| {
            // Each second time, all uploads are too old.
            for age in [0, 2 * DAY].into_iter().cycle() {
                if is_done.load(Ordering::Relaxed) {
                    break;
                }

                let unused = find(&workspace, after(age));

                removed.fetch_add(unused.len(), Ordering::Relaxed);
                remove(&workspace, &unused);
            }
        });

        let added: Vec<_> = senders
            .into_iter()
            .map(thread::ScopedJoinHandle::join)
            .collect();

        is_done.store(true, Ordering::Relaxed);
        added
            .into_iter()
            .flat_map(Result::unwrap)
            .collect::<Vec<_>>()
    });

    assert!(added.len() > 1, "{} artifacts", added.len());
    assert!(removed.into_inner() > 0);

    for (artifact, contents) in &added {
        assert_eq!(
            &download(&workspace, &workspace.agent(), artifact.id).unwrap(),
            contents
        );
    }

    clean_up(&workspace, after(DAY));
    assert_eq!(find(&workspace, after(DAY)), []);

    for (artifact, contents) in &added {
        assert_eq!(
            &download(&workspace, &workspace.agent(), artifact.id).unwrap(),
            contents
        );
    }
}
