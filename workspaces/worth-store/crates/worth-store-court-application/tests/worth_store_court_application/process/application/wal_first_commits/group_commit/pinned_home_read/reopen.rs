//! An acknowledged mutation pin survives recovery even after the serving root advances.
use super::{
    local_principal, open_home, AccountRead, SetAccountBalance, WorthQueryAdmissionClock, ACCOUNT,
};
use std::{num::NonZeroUsize, path::Path, process::Command};
use worth_execution::ExecutionRequest;
use worth_query_host::facade::WorthQueryHomeCloseOptions;

const CHILD_DIRECTORY: &str = "WORTH_MUTATION_PIN_REOPEN_DIRECTORY";

#[test]
fn a_mutation_pin_keeps_its_exact_root_after_an_unclosed_directory_drop() {
    if let Some(directory) = std::env::var_os(CHILD_DIRECTORY) {
        publish_and_drop(Path::new(&directory));
        return;
    }

    let directory = tempfile::tempdir().unwrap();
    let child = Command::new(std::env::current_exe().unwrap())
        .args([
            "--exact",
            concat!(
                "process::application::wal_first_commits::group_commit::pinned_home_read::reopen::",
                "a_mutation_pin_keeps_its_exact_root_after_an_unclosed_directory_drop"
            ),
        ])
        .env(CHILD_DIRECTORY, directory.path())
        .output()
        .unwrap();
    assert!(
        child.status.success(),
        "the writer must acknowledge its pin and drop the Home: {}\n{}",
        String::from_utf8_lossy(&child.stdout),
        String::from_utf8_lossy(&child.stderr)
    );

    let expected = std::fs::read(directory.path().join("frontier")).unwrap();
    let clock = WorthQueryAdmissionClock::system();
    let home = open_home(&directory.path().join("home"), &clock, None);
    {
        let session = home.local_session(local_principal(), &clock).unwrap();
        assert_eq!(session.query(AccountRead(ACCOUNT.into())).unwrap(), [53]);

        let request = crate::workload::serial_request();
        let execution = ExecutionRequest::serial(&request);
        let pins = home.storage().frontier_pins().unwrap();
        let page = pins
            .list(&execution, None, NonZeroUsize::new(2).unwrap())
            .unwrap();
        assert!(
            page.next_after().is_none(),
            "the recovered inventory fits one page"
        );
        let [pin] = page.pins() else {
            panic!("the acknowledged mutation pin must survive reopen");
        };
        let (ordinal, manifest) = expected.split_at(size_of::<u64>());
        assert_eq!(pin.ordinal().to_be_bytes(), ordinal);
        assert_eq!(pins.read(&execution, *pin).unwrap().encode(), manifest);
        pins.expire(&execution, *pin).unwrap();
    }
    home.close_with(WorthQueryHomeCloseOptions::DEFAULT)
        .unwrap()
        .reclaim();
}

fn publish_and_drop(directory: &Path) {
    let clock = WorthQueryAdmissionClock::system();
    let home = open_home(&directory.join("home"), &clock, None);
    {
        let session = home.local_session(local_principal(), &clock).unwrap();
        let media = home.storage().media_counter_observer().unwrap();
        let published = media.snapshot().replacements();
        for (key, balance) in [(1, 17), (2, 27)] {
            session.run_with_key(change(balance), &key).unwrap();
        }
        assert_eq!(
            media.snapshot().replacements(),
            published,
            "the predecessor commits are WAL-only"
        );

        let (_, snapshot) = session.run_and_pin(change(41)).unwrap();
        let pin = snapshot.frontier_pin_id().unwrap();
        let request = crate::workload::serial_request();
        let execution = ExecutionRequest::serial(&request);
        let manifest = home
            .storage()
            .frontier_pins()
            .unwrap()
            .read(&execution, pin)
            .unwrap();
        let published = media.snapshot().replacements();
        session.run_with_key(change(53), &3).unwrap();
        assert_eq!(
            media.snapshot().replacements(),
            published,
            "the successor commit leaves the pinned manifest behind the WAL tip"
        );
        assert_eq!(snapshot.query(AccountRead(ACCOUNT.into())).unwrap(), [41]);
        assert_eq!(session.query(AccountRead(ACCOUNT.into())).unwrap(), [53]);

        let mut expected = pin.ordinal().to_be_bytes().to_vec();
        expected.extend(manifest.encode());
        std::fs::write(directory.join("frontier"), expected).unwrap();
        // The child process contains the loan until exit, as an interrupted
        // caller would. Dropping the snapshot here would expire the pin.
        std::mem::forget(snapshot);
    }
    drop(home);
}

fn change(balance: u64) -> SetAccountBalance {
    SetAccountBalance {
        account: ACCOUNT.into(),
        balance,
    }
}
