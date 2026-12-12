//! A projection settled to nothing (a key with an absent part) is kept
//! across a checkpoint like any settled output: the reopened home settles
//! the key once its last part is written, and claims it.

use worth_query_decl::{
    worth_program, BranchAuthorization, RebacPolicy, WorthManagedIndex, WorthMultikeyIndex,
};
use worth_query_host::{CursorKey, Error, Home, HomeConfig, RamDisk, RamMedia};

use super::{
    clock, edit, found, insert, is_unique_refusal, slate_on, slot, stabbed, Badge, EditSlate,
    Slate, Slot, Spans, Texts, HOME,
};

#[test]
fn a_key_left_incomplete_across_a_checkpoint_is_claimed_once_completed() {
    let disk = RamDisk::new();
    let (home, session) = slate_on(&disk, "before");
    let row = insert(
        &session,
        Slot {
            a: Some(1),
            ..slot(0, 1, "row", "kept")
        },
    );
    drop(session);
    home.checkpoint().unwrap();
    home.close().unwrap();
    drop(home);
    let (_home, session) = slate_on(&disk, "after");
    edit(&session, |w| w.set(row, Slot::B, Some(2))).unwrap();
    let refused = edit(&session, |w| {
        w.insert(Slot {
            a: Some(1),
            b: Some(2),
            ..slot(2, 3, "twin", "row")
        })
    })
    .unwrap_err();
    assert!(is_unique_refusal(&refused), "{refused}");
}

// Same names, tables, positions, synthetic outputs and field offsets.
// Only the order of the fields feeding one projection changes.
#[derive(WorthManagedIndex)]
#[worth(index = "slate.spans", on = Slot, interval(end, start))]
pub struct ReversedSpans;

#[derive(WorthMultikeyIndex)]
#[worth(index = "slate.texts", on = Slot, bm25(body, title))]
pub struct ReversedTexts;

worth_program! {
    pub struct ChangedSpan;
    name: "slate.core",
    entities: [Slot, Badge],
    indexes: [ReversedSpans, Texts],
    actions: [EditSlate],
    authorization: BranchAuthorization::all_from(RebacPolicy::new()),
}

worth_program! {
    pub struct ChangedText;
    name: "slate.core",
    entities: [Slot, Badge],
    indexes: [Spans, ReversedTexts],
    actions: [EditSlate],
    authorization: BranchAuthorization::all_from(RebacPolicy::new()),
}

fn check_projection_sources(checkpoint: bool) {
    let disk = RamDisk::new();
    let (home, session) = slate_on(&disk, "before");
    let row = insert(&session, slot(10, 20, "alpha", "beta"));
    let reader = session.principal();
    if checkpoint {
        home.checkpoint().unwrap();
        edit(&session, |w| w.set(row, Slot::END, 30)).unwrap();
    }
    drop(session);
    drop(home);
    disk.crash();

    let config = || HomeConfig::new(HOME, clock(), CursorKey::new([7; 32]));
    for refusal in [
        Home::<ChangedSpan>::open(RamMedia::new(&disk), config()).err(),
        Home::<ChangedText>::open(RamMedia::new(&disk), config()).err(),
    ] {
        assert!(
            matches!(&refusal, Some(Error::Relational(inner))
            if matches!(&**inner, worth_relational::Error::Schema("incompatible index or derived declarations"))),
            "expected changed projection refusal, got {refusal:?}"
        );
    }
    let (home, report) = Home::<Slate>::open(RamMedia::new(&disk), config()).unwrap();
    assert_eq!(report.from_checkpoint, checkpoint);
    assert!(report.replayed > 0);
    let session = home.session(reader).unwrap();
    assert_eq!(stabbed(&session, 15), [row.id()]);
    assert_eq!(stabbed(&session, 25).is_empty(), !checkpoint);
    assert_eq!(found(&session, "beta"), [row.id()]);
    edit(&session, |w| w.set(row, Slot::START, 16)).unwrap();
    assert!(stabbed(&session, 15).is_empty());
}

#[test]
fn wal_only_reopen_binds_ordered_projection_sources() {
    check_projection_sources(false);
}

#[test]
fn checkpoint_with_tail_binds_ordered_projection_sources() {
    check_projection_sources(true);
}
