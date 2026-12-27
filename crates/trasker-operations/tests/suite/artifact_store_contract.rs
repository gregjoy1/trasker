//! The contract of the artifact store. Each driver must pass every test here.

use std::io::Read;

use trasker_domain::{ActorId, UploadId, collaboration::FileHash};
use trasker_operations::{
    artifact_store::{ArtifactStore, Upload},
    store::StoreError,
};
use uuid::Uuid;

use crate::common::empty;

const OWNER: ActorId = ActorId::new(Uuid::from_u128(1));

/// The SHA-256 of `report`, from `printf report | shasum -a 256`.
const HASH_OF_REPORT: &str = "845e91831319e89c4d656bdb80c278ac09a7230d61e5dfd2e1b1fbb436ac8917";

/// Runs a test with an empty store of each driver.
fn for_each_driver(test: impl Fn(&dyn ArtifactStore)) {
    let local = empty();

    test(&local.artifacts);
}

fn upload(store: &dyn ArtifactStore, id: u128, parts: &[&str]) -> Upload {
    let id = UploadId::new(Uuid::from_u128(id));
    let mut writer = store.start_upload(id, OWNER).unwrap();

    for part in parts {
        writer.write(part.as_bytes()).unwrap();
    }

    Upload {
        id,
        owner: OWNER,
        hash: writer.finish().unwrap(),
    }
}

fn contents(store: &dyn ArtifactStore, file: FileHash) -> String {
    let mut contents = String::new();

    store
        .read(file)
        .unwrap()
        .read_to_string(&mut contents)
        .unwrap();

    contents
}

#[test]
fn a_kept_upload_is_a_file_with_the_name_of_its_hash() {
    for_each_driver(|store| {
        let report = upload(store, 2, &["rep", "", "ort"]);

        assert_eq!(report.hash.to_string(), HASH_OF_REPORT);
        assert_eq!(store.upload_size(&report).unwrap(), Some(6));
        // Not before `keep`.
        assert!(matches!(
            store.read(report.hash),
            Err(StoreError::Damaged(_))
        ));

        store.keep(&report).unwrap();

        assert_eq!(contents(store, report.hash), "report");
        assert_eq!(store.upload_size(&report).unwrap(), None);
        assert!(store.keep(&report).is_err());
    });
}

#[test]
fn an_upload_has_exactly_one_owner_identifier_and_hash() {
    for_each_driver(|store| {
        let report = upload(store, 2, &["report"]);
        let other = upload(store, 3, &["other"]);
        let stranger = ActorId::new(Uuid::from_u128(9));

        for wrong in [
            Upload {
                owner: stranger,
                ..report
            },
            Upload {
                id: other.id,
                ..report
            },
            Upload {
                hash: other.hash,
                ..report
            },
        ] {
            assert_eq!(store.upload_size(&wrong).unwrap(), None);
            assert!(store.keep(&wrong).is_err());
        }

        assert_eq!(store.upload_size(&report).unwrap(), Some(6));
    });
}

#[test]
fn the_same_contents_are_one_file() {
    for_each_driver(|store| {
        let first = upload(store, 2, &["report"]);
        let second = upload(store, 3, &["report"]);

        store.keep(&first).unwrap();

        let mut open = store.read(first.hash).unwrap();

        store.keep(&second).unwrap();
        assert_eq!(first.hash, second.hash);
        assert_eq!(contents(store, first.hash), "report");

        // A download that started continues.
        let mut started = String::new();

        open.read_to_string(&mut started).unwrap();
        assert_eq!(started, "report");
    });
}

#[test]
fn an_upload_that_is_not_complete_leaves_nothing() {
    for_each_driver(|store| {
        let id = UploadId::new(Uuid::from_u128(2));
        let mut writer = store.start_upload(id, OWNER).unwrap();

        writer.write(b"report").unwrap();
        drop(writer);

        let hash = FileHash::parse(HASH_OF_REPORT).unwrap();
        let abandoned = Upload {
            id,
            owner: OWNER,
            hash,
        };

        assert_eq!(store.upload_size(&abandoned).unwrap(), None);

        // The place is free again.
        assert_eq!(upload(store, 2, &["report"]), abandoned);
    });
}

#[test]
fn a_file_can_be_empty() {
    for_each_driver(|store| {
        let empty = upload(store, 2, &[]);

        assert_eq!(store.upload_size(&empty).unwrap(), Some(0));
        store.keep(&empty).unwrap();
        assert_eq!(contents(store, empty.hash), "");
    });
}
