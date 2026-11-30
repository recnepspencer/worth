//! Which indexes a call updates, counted by its ledger.
use worth_query_host::facade::{
    admission::authenticated_principal::WorthQueryAdmissionClock, OperationWorkLedger,
    WorthQueryHomeCloseOptions,
};

use super::program::{open, owner};
use super::schema::*;
use super::{add, edit, ensure_ready, ids, window};

/// Updates of the focus index, then of the title index.
fn updates(ledger: &OperationWorkLedger<SparseSchema>) -> [u64; 2] {
    [
        ledger.managed_index_updates::<FocusIndex>(),
        ledger.managed_index_updates::<TitleIndex>(),
    ]
}

#[test]
fn a_commit_updates_each_ready_index_once_and_a_probe_updates_none() {
    let mut path = std::path::PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join("index-updates");
    path.set_extension(std::process::id().to_string());
    let _ = std::fs::remove_dir_all(&path);
    let clock = WorthQueryAdmissionClock::system();
    let home = open(&path, &clock);
    let session = home.session(owner(&home, &clock));
    let counted = session.with_work_ledger();

    ensure_ready(&home, &clock);
    for task in [1, 2, 3, 4] {
        let (_, ledger) = counted.run(add(task, None, (Some(30), Some(40)))).unwrap();
        assert_eq!(updates(&ledger), [1, 1]);
    }
    let (_, ledger) = counted.run(edit(1, None, (Some(11), Some(21)))).unwrap();
    assert_eq!(updates(&ledger), [1, 1]);

    let focus = ReadFocus {
        inbox: INBOX.to_owned(),
        window: window(0, 100),
    };
    let (rows, ledger) = counted.record(|session| session.query(focus));
    assert_eq!(ids(&rows.unwrap()), [1, 2, 3, 4]);
    assert_eq!(updates(&ledger), [0, 0], "every commit left it current");

    drop((counted, session));
    home.close_with(WorthQueryHomeCloseOptions::DEFAULT)
        .unwrap()
        .reclaim();
    std::fs::remove_dir_all(path).unwrap();
}
