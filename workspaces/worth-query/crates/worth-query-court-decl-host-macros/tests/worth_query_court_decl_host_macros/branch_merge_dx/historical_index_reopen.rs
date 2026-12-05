use std::num::NonZeroUsize;

use worth_execution::{CancellationSource, ExecutionRequest, SerialMemoryBudget, SerialRequest};
use worth_query_execution::facade::primary_graph::{
    WorthQueryEntityResolutionDenialKind, WorthQueryEntityResolutionRefusalKind,
    WorthQuerySessionReadingDenial,
};
use worth_query_host::facade::application_entry::WorthQueryApplicationHistorySelectionDenial;
use worth_query_host::facade::audit::{
    RecordedCommitIdentity, WorthQuerySessionHistoricalSnapshotDenial,
};
use worth_query_host::facade::branches::{CommitId, DisclosureScope};
use worth_query_host::facade::{
    WorthQueryApplicationHomeCloseOutcome, WorthQueryApplicationHomeCloseReport,
    WorthQueryReadDenial, WorthQuerySessionSnapshot,
};

use super::occurrence_reading_court::ItemTitle;
use super::*;

#[test]
fn checkpoint_reopen_preserves_keyed_reads_at_non_head_merge_bases() {
    let room = Stockroom::open(Some(home_path("historical-checkpoint")), 0);
    let bases = diverge(&room);
    super::retained_merge_court::reclaim(&room);
    let room = checkpoint_reopen(room);
    room.edit(room.main(), "nut", Edit::Receive(1));
    super::retained_merge_court::reclaim(&room);
    assert_historical_reads(&checkpoint_reopen(room), bases);
}

#[test]
fn wal_reopen_preserves_keyed_reads_at_non_head_merge_bases() {
    let path = home_path("historical-wal");
    let room = Stockroom::open(Some(path.clone()), 0);
    let bases = diverge(&room);
    assert_historical_reads(&room, bases);
    let request = SerialRequest::from_memory(
        SerialMemoryBudget::new(Some(64 << 20)),
        CancellationSource::new().token(),
        None,
    );
    let inspection = room
        .home
        .inspect_checkpoint(&ExecutionRequest::serial(&request))
        .unwrap();
    let native = inspection
        .journals
        .iter()
        .find(|journal| journal.name == "relational.canonical-commits")
        .expect("the Home tracks canonical WAL coverage");
    assert_eq!(native.covered, 0);
    assert!(native.head > 0);
    drop(room);
    assert_historical_reads(&Stockroom::open(Some(path), 0), bases);
}

#[test]
fn retained_merge_history_obeys_disclosure_and_deleted_branch_reclamation() {
    let room = Stockroom::open(Some(home_path("historical-reclamation")), 0);
    let [first, second] = diverge(&room);
    let feature = room.branch("feat");
    let fork_session = room.session().on_branch(feature);
    let retired = *fork_session.pin_snapshot().unwrap().selected_commit();
    drop(fork_session);
    let room = checkpoint_reopen(room);

    let owner = room.session();
    let historical = owner
        .snapshot_at_recorded_commit(first, NonZeroUsize::new(64).unwrap())
        .unwrap();
    let past = RefSpec::Commit(*historical.selected_commit());
    drop(historical);
    drop(owner);
    let counsel = room.session_of("counsel");
    let branches = counsel.branches();
    let main = RefSpec::Head(room.main());
    assert!(matches!(
        branches.diff_within(&program::reviewable(), &main, &past),
        Err(BranchDenial::HistoryNotDisclosed)
    ));
    assert!(matches!(
        branches.diff_within(
            &DisclosureScope::new().column(ItemRow::COL.shelf),
            &main,
            &past
        ),
        Err(BranchDenial::DisclosureInsufficient)
    ));
    drop(counsel);

    room.session()
        .branches()
        .delete_branch(&named("feat"))
        .unwrap();
    super::retained_merge_court::reclaim(&room);
    let room = checkpoint_reopen(room);
    let session = room.session();
    assert!(session.branches().branch(&named("feat")).unwrap().is_none());
    assert!(matches!(
        session.snapshot_at_recorded_commit(retired, NonZeroUsize::new(64).unwrap()),
        Err(WorthQuerySessionHistoricalSnapshotDenial::History(
            WorthQueryApplicationHistorySelectionDenial::CommitUnavailable
        ))
    ));
    let retained = session
        .snapshot_at_recorded_commit(second, NonZeroUsize::new(64).unwrap())
        .unwrap();
    let rows = retained
        .query(ReadItem {
            sku: "washer".into(),
        })
        .unwrap();
    assert_eq!(rows.iter().map(|row| row.on_hand).collect::<Vec<_>>(), [3]);
}

fn diverge(room: &Stockroom) -> [RecordedCommitIdentity; 2] {
    let main = room.main();
    let session = room.session();
    room.edit(main, "bolt", Edit::Retitle("original bolt".into()));
    let first = *session.pin_snapshot().unwrap().selected_commit();
    let feat = room.cut(main, "feat");

    room.edit(main, "bolt", Edit::Retitle("second bolt".into()));
    room.edit(
        main,
        "washer",
        Edit::Stock {
            title: "washer".into(),
            on_hand: 3,
        },
    );
    let second = *session.pin_snapshot().unwrap().selected_commit();
    let later = room.cut(main, "later");
    room.edit(main, "bolt", Edit::Retitle("main bolt".into()));
    room.edit(feat, "bolt", Edit::Retitle("feature bolt".into()));
    room.edit(
        feat,
        "feature-only",
        Edit::Stock {
            title: "feature insert".into(),
            on_hand: 7,
        },
    );
    room.edit(later, "bolt", Edit::Retitle("later bolt".into()));
    [first.into(), second.into()]
}

fn checkpoint_reopen(room: Stockroom) -> Stockroom {
    let path = room.path.unwrap();
    let closed = room
        .home
        .close_with(WorthQueryHomeCloseOptions::DEFAULT)
        .unwrap();
    let WorthQueryApplicationHomeCloseReport::Directory(
        WorthQueryApplicationHomeCloseOutcome::Closed { checkpoint, .. },
    ) = closed.outcome()
    else {
        panic!("the Directory Home must close");
    };
    checkpoint.as_ref().expect("close publishes a checkpoint");
    closed.reclaim();
    Stockroom::open(Some(path), 0)
}

fn assert_historical_reads(room: &Stockroom, bases: [RecordedCommitIdentity; 2]) {
    let session = room.session();
    let branches = session.branches();
    for ((name, title, washers), commit) in [
        ("feat", "original bolt", None),
        ("later", "second bolt", Some(3)),
    ]
    .into_iter()
    .zip(bases)
    {
        let selected = assert_historical_inventory(&session, commit, title, washers);
        let feature = room.branch(name);
        let on_feature = room.session().on_branch(feature);
        assert_eq!(
            branches
                .merge_bases(&RefSpec::Head(room.main()), &RefSpec::Head(feature))
                .unwrap(),
            [selected]
        );
        assert_ne!(*session.pin_snapshot().unwrap().selected_commit(), selected);
        assert_ne!(
            *on_feature.pin_snapshot().unwrap().selected_commit(),
            selected
        );
    }
}

fn assert_historical_inventory(
    session: &Session<'_>,
    commit: RecordedCommitIdentity,
    title: &str,
    washers: Option<i64>,
) -> CommitId {
    let snapshot = session
        .snapshot_at_recorded_commit(commit, NonZeroUsize::new(64).unwrap())
        .expect("the merge base is retained");
    let selected = *snapshot.selected_commit();
    assert_eq!(RecordedCommitIdentity::from(selected), commit);
    assert_eq!(
        snapshot
            .read::<ItemTitle>(&"bolt".to_owned(), &())
            .unwrap()
            .as_str(),
        title,
    );
    let rows = snapshot.query(ReadItem { sku: "bolt".into() }).unwrap();
    let [row] = rows.as_slice() else {
        panic!("the historical key selects one record: {rows:?}");
    };
    assert_eq!(row.title, title);
    assert_eq!(row.on_hand, 100);

    if let Some(count) = washers {
        let rows = snapshot
            .query(ReadItem {
                sku: "washer".into(),
            })
            .unwrap();
        assert_eq!(
            rows.iter().map(|row| row.on_hand).collect::<Vec<_>>(),
            [count]
        );
    } else {
        assert_key_absent(&snapshot, "washer");
    }
    assert_key_absent(&snapshot, "feature-only");
    selected
}

fn assert_key_absent(
    snapshot: &WorthQuerySessionSnapshot<'_, '_, StockSchema, StockProgram>,
    key: &str,
) {
    let denial = snapshot
        .read::<ItemTitle>(&key.to_owned(), &())
        .unwrap_err();
    assert!(
        matches!(
            denial,
            WorthQueryReadDenial::Reading(WorthQuerySessionReadingDenial::Root(ref root))
                if root.kind() == WorthQueryEntityResolutionDenialKind::Refused(
                    WorthQueryEntityResolutionRefusalKind::UnknownEntity,
                )
        ),
        "the historical index must report the later key absent: {denial:?}",
    );
}
