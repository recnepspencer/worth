use std::io::Read;

use super::{
    config, session, AccountRow, AttachmentPreferences, ObservedProvider, ReadToken, SetAttachment,
    Vault,
};
use crate::test_directory::TestDirectory;
use worth_query_host::{facade::WorthQueryHomeCloseOptions, Home};

fn intent(byte: u8) -> SetAttachment {
    SetAttachment {
        id: 1,
        byte,
        replace: None,
        refuse: false,
        write_preferences: false,
        exit_after_staging: false,
    }
}

fn read(home: &Home<Vault>, id: u64) -> Vec<u8> {
    let owner = session(home, "owner");
    let mut reader = owner
        .blobs()
        .open_field_read((AccountRow::COL.id, id), AccountRow::COL.attachment)
        .unwrap();
    let mut bytes = Vec::new();
    reader.read_to_end(&mut bytes).unwrap();
    bytes
}

#[test]
fn actions_publish_final_blob_and_binary_value_across_directory_reopen() {
    let directory = TestDirectory::new("attachment");
    let provider = ObservedProvider::with_key();
    let open = || {
        Home::open_directory(
            directory.path(),
            config().with_kms_provider(provider.clone()),
        )
        .unwrap()
    };
    let home = open();
    let owner = session(&home, "owner");
    let initial = owner
        .run(SetAttachment {
            replace: Some(19),
            write_preferences: true,
            ..intent(11)
        })
        .unwrap();
    assert_eq!(read(&home, 1), vec![19; 2 * 1024 * 1024]);
    assert_eq!(
        home.storage().blob_attempt_lease_activity(),
        Some((0, 2, 0))
    );
    let changed_entities = initial
        .receipt()
        .committed_changes()
        .entity_changes()
        .map(|(entity, _)| entity)
        .collect::<Vec<_>>();
    drop(initial);
    let repeated = owner.run(intent(19)).unwrap();
    assert!(repeated
        .receipt()
        .committed_changes()
        .entity_changes()
        .all(|(entity, _)| !changed_entities.contains(&entity)));
    drop(repeated);
    assert_eq!(
        home.storage().blob_attempt_lease_activity(),
        Some((0, 2, 0))
    );

    let refused = owner
        .run(SetAttachment {
            replace: Some(19),
            refuse: true,
            ..intent(23)
        })
        .unwrap_err();
    assert!(format!("{refused:?}").contains("attachment_refused"));
    assert_eq!(
        home.storage().blob_attempt_lease_activity(),
        Some((0, 4, 0))
    );
    assert_eq!(read(&home, 1), vec![19; 2 * 1024 * 1024]);
    assert!(owner
        .blobs()
        .open_field_read((AccountRow::COL.id, 2), AccountRow::COL.attachment)
        .is_err());

    home.close_with(WorthQueryHomeCloseOptions::DEFAULT)
        .unwrap();
    let reopened = open();
    assert_eq!(read(&reopened, 1), vec![19; 2 * 1024 * 1024]);
    let rows = session(&reopened, "owner")
        .query(ReadToken { id: 1 })
        .unwrap();
    assert_eq!(
        rows[0].preferences,
        Some(AttachmentPreferences::Retain {
            labels: vec!["report".into()],
            urgent: true
        })
    );
}

#[test]
fn actions_need_the_stage_blob_ability_even_when_their_write_is_admitted() {
    let provider = ObservedProvider::with_key();
    let home = Home::open_memory(config().with_kms_provider(provider)).unwrap();
    let reader = session(&home, "reader");
    let refusal = reader
        .run(SetAttachment {
            id: 2,
            ..intent(32)
        })
        .unwrap_err();
    assert!(format!("{refusal:?}").contains("StageBlob"), "{refusal:?}");
}

#[test]
fn cold_open_retires_leases_left_by_process_exit() {
    const PATH: &str = "WORTH_ATTACHMENT_EXIT_DIRECTORY";
    let provider = ObservedProvider::with_key();
    let open = |path: &std::path::Path| {
        Home::open_directory(path, config().with_kms_provider(provider.clone())).unwrap()
    };
    if let Some(path) = std::env::var_os(PATH) {
        let home = open(std::path::Path::new(&path));
        let owner = session(&home, "owner");
        let outcome = owner.run(SetAttachment {
            exit_after_staging: true,
            ..intent(61)
        });
        panic!("candidate did not reach the exit after staging: {outcome:?}");
    }

    let directory = TestDirectory::new("attachment-exit");
    let status = std::process::Command::new(std::env::current_exe().unwrap())
        .args([
            "--exact",
            "secret_custody::attachment::cold_open_retires_leases_left_by_process_exit",
        ])
        .env(PATH, directory.path())
        .status()
        .unwrap();
    assert_eq!(status.code(), Some(77));
    let reopened = open(directory.path());
    assert_eq!(
        reopened.storage().blob_attempt_lease_activity(),
        Some((0, 0, 1))
    );
    session(&reopened, "owner").run(intent(62)).unwrap();
    assert_eq!(read(&reopened, 1), vec![62; 2 * 1024 * 1024]);
}
