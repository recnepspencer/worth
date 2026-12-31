//! A ref publication rests on the records its publisher checked: it lands
//! whole while their stamps stand on the target, and once one moved, went
//! or appeared it publishes nothing, whichever door it takes.

use std::thread;
use worth_query_ops::OpsSessionBranchesExt;

use worth_query_decl::lowering::RefOrigin;
use worth_query_decl::{Ability, BranchProtection, EntityRef, ScopeKey};
use worth_query_host::{
    Acted, BranchId, Error, GrantTarget, Home, Receipt, RefTransaction, Run, Session, SnapshotRead,
    Stamp, MAIN,
};
use worth_query_open::{RamDisk, RamMedia};
use RefOrigin::{BranchHead, LandedCommit};

use super::fixture::{
    config, grant, open_on, principal, text, Cad, CadOp, CadOps, CadResult, EditCad, Part, TextKey,
    OWNER, SCOPE,
};

const HIDDEN: ScopeKey = ScopeKey::__from_raw_storage(1);
const PIN: &str = "snapshot/r1";
const SLOT: u32 = 7;

/// Every way a transaction publishes its edits.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Door {
    Publish,
    FastForward,
    MergeCommit,
    UpToDate,
}

const DOORS: [Door; 4] = [
    Door::Publish,
    Door::FastForward,
    Door::MergeCommit,
    Door::UpToDate,
];

fn publisher(home: &Home<Cad>) -> Session<Cad> {
    let who = principal(home, "publisher", OWNER);
    let protect = [Ability::Protect];
    grant(home, ("protect", who), &protect, GrantTarget::Branch(MAIN));
    home.session(who).unwrap()
}

fn edit(session: &Session<Cad>, ops: Vec<CadOp>) -> CadResult {
    session
        .act(Run::fresh(EditCad {
            batch: CadOps { ops },
        }))
        .and_then(Acted::executed)
        .unwrap()
        .0
}

fn insert_zero(session: &Session<Cad>, name: &str) -> EntityRef<Part> {
    edit(
        session,
        vec![CadOp::InsertPart {
            scope: None,
            name: text(name),
            x: 0,
            y: 0,
            cost: None,
            notes: None,
        }],
    )
    .parts[0]
}

fn insert_pair(session: &Session<Cad>) -> [EntityRef<Part>; 2] {
    let res = edit(
        session,
        vec![
            CadOp::InsertPart {
                scope: None,
                name: text("work"),
                x: 0,
                y: 0,
                cost: None,
                notes: None,
            },
            CadOp::InsertPart {
                scope: None,
                name: text("waiver"),
                x: 0,
                y: 0,
                cost: None,
                notes: None,
            },
        ],
    );
    [res.parts[0], res.parts[1]]
}

fn stamp(session: &Session<Cad>, row: EntityRef<Part>) -> Option<Stamp> {
    session.pin().unwrap().stamp(row).unwrap()
}

/// A branch of main as it stands that `door` lands, beside main's own
/// later commit when it lands by a merge commit.
fn source(session: &Session<Cad>, work: EntityRef<Part>, door: Door) -> BranchId {
    let branches = session.branches();
    let source = branches.create("stage").unwrap();
    if matches!(door, Door::FastForward | Door::MergeCommit) {
        branches.switch(source).unwrap();
        edit(session, vec![CadOp::SetPartY { part: work, y: 1 }]);
        branches.switch(MAIN).unwrap();
    }
    if door == Door::MergeCommit {
        edit(session, vec![CadOp::SetPartX { part: work, x: 7 }]);
    }
    source
}

/// Pins, tags and freezes through `door`, resting on `row` at `stamp`.
fn land(
    session: &Session<Cad>,
    (source, door): (BranchId, Door),
    row: EntityRef<Part>,
    stamp: Option<Stamp>,
) -> Result<Receipt, Error> {
    let origin = match door {
        Door::Publish => BranchHead,
        Door::FastForward | Door::MergeCommit | Door::UpToDate => LandedCommit,
    };
    let refs = session
        .branches()
        .ref_transaction()?
        .pin(PIN, origin)
        .tag(SLOT, None, origin)
        .protect(source, frozen())
        .expect_stamp(row, stamp);
    match door {
        Door::Publish => refs.publish(None),
        Door::FastForward | Door::MergeCommit | Door::UpToDate => refs.merge(source, None, None),
    }
}

fn frozen() -> BranchProtection {
    BranchProtection::open().forbid_direct_writes()
}

/// Whether the pin, the tag and the freeze all stand, or none does.
fn published(session: &Session<Cad>, source: BranchId) -> bool {
    let branches = session.branches();
    let pinned = branches.lookup(PIN).is_ok();
    assert_eq!(branches.tag(MAIN, SLOT).unwrap().is_some(), pinned);
    assert_eq!(branches.protection(source).unwrap() == frozen(), pinned);
    pinned
}

fn refused_over(outcome: Result<Receipt, Error>, row: EntityRef<Part>) {
    let refused = outcome.unwrap_err();
    assert!(
        matches!(worth_query_runtime::error_inner(&refused), worth_query_runtime::ErrorInner::Relational(e)
            if **e == worth_relational::Error::ExpectationFailed { entity: row.id() }),
        "{refused:?}"
    );
}

#[test]
fn a_record_that_moved_refuses_every_ref_until_it_is_read_again() {
    for door in DOORS {
        let disk = RamDisk::new();
        let home = open_on(RamMedia::new(&disk), config());
        let s = publisher(&home);
        let who = s.principal();
        let [work, waiver] = insert_pair(&s);
        let checked = stamp(&s, waiver);
        edit(&s, vec![CadOp::SetPartX { part: waiver, x: 1 }]);
        let from = source(&s, work, door);
        let head = s.pin().unwrap().commit();
        refused_over(land(&s, (from, door), waiver, checked), waiver);
        assert!(!published(&s, from), "{door:?}");
        assert_eq!(s.pin().unwrap().commit(), head, "{door:?}");
        drop((s, home));
        // The refusal left nothing to recover, and the stamp read again
        // from the recovered home is the one the fence compares.
        let home = open_on(RamMedia::new(&disk), config());
        let s = home.session(who).unwrap();
        assert!(!published(&s, from), "{door:?}");
        assert_eq!(s.pin().unwrap().commit(), head, "{door:?}");
        land(&s, (from, door), waiver, stamp(&s, waiver)).unwrap();
        let landed = s.pin().unwrap().commit();
        drop((s, home));
        for checkpoint in [false, true] {
            let home = open_on(RamMedia::new(&disk), config());
            let s = home.session(who).unwrap();
            assert!(published(&s, from), "{door:?}");
            assert_eq!(s.pin().unwrap().commit(), landed, "{door:?}");
            if !checkpoint {
                worth_query_ops::OpsHome::new(&home).checkpoint().unwrap();
            }
        }
    }
}

#[test]
fn a_record_deleted_or_created_meanwhile_refuses_every_ref() {
    for door in DOORS {
        let home = open_on(RamMedia::new(&RamDisk::new()), config());
        let s = publisher(&home);
        let [work, waiver] = insert_pair(&s);
        let checked = stamp(&s, waiver);
        edit(&s, vec![CadOp::DeletePart { part: waiver }]);
        let hold = EntityRef::<Part>::keyed(SCOPE, &TextKey(text("hold"))).unwrap();
        assert_eq!(stamp(&s, hold), None);
        edit(
            &s,
            vec![CadOp::InsertPartKeyed {
                scope: None,
                key: text("hold"),
                name: text("hold"),
                x: 0,
                y: 0,
                cost: None,
            }],
        );
        let from = source(&s, work, door);
        refused_over(land(&s, (from, door), waiver, checked), waiver);
        refused_over(land(&s, (from, door), hold, None), hold);
        assert!(!published(&s, from), "{door:?}");
        land(&s, (from, door), waiver, None).unwrap();
        assert!(published(&s, from), "{door:?}");
    }
}

#[test]
fn a_merge_with_nothing_else_to_publish_still_rests_on_its_record() {
    for door in [Door::FastForward, Door::MergeCommit, Door::UpToDate] {
        let home = open_on(RamMedia::new(&RamDisk::new()), config());
        let s = publisher(&home);
        let [work, waiver] = insert_pair(&s);
        let checked = stamp(&s, waiver);
        edit(&s, vec![CadOp::SetPartX { part: waiver, x: 1 }]);
        let from = source(&s, work, door);
        let head = s.pin().unwrap().commit();
        let bare = |expected| -> RefTransaction<'_, Cad> {
            let refs = s.branches().ref_transaction().unwrap();
            refs.expect_stamp(waiver, expected)
        };
        refused_over(bare(checked).merge(from, None, None), waiver);
        assert_eq!(s.pin().unwrap().commit(), head, "{door:?}");
        let current = stamp(&s, waiver);
        bare(current).merge(from, None, None).unwrap();
        let moved = s.pin().unwrap().commit() != head;
        assert_eq!(moved, door != Door::UpToDate);
    }
}

#[test]
fn a_record_hidden_from_the_publisher_answers_as_an_absent_one() {
    let home = open_on(RamMedia::new(&RamDisk::new()), config());
    let s = publisher(&home);
    let keeper = principal(&home, "keeper", OWNER);
    grant(&home, ("hidden", keeper), OWNER, GrantTarget::Scope(HIDDEN));
    let keeper = home.session(keeper).unwrap();
    let hidden = edit(
        &keeper,
        vec![CadOp::InsertPart {
            scope: Some(HIDDEN.get()),
            name: text("hidden"),
            x: 0,
            y: 0,
            cost: None,
            notes: None,
        }],
    )
    .parts[0];
    let absent = edit(
        &keeper,
        vec![CadOp::InsertPart {
            scope: Some(HIDDEN.get()),
            name: text("absent"),
            x: 0,
            y: 0,
            cost: None,
            notes: None,
        }],
    )
    .parts[0];
    let guesses = [stamp(&keeper, hidden), stamp(&keeper, absent)];
    assert!(guesses.iter().all(Option::is_some));
    edit(&keeper, vec![CadOp::DeletePart { part: absent }]);
    let publish = |name: &str, row: EntityRef<Part>, expected| {
        let refs = s.branches().ref_transaction().unwrap();
        refs.pin(name, BranchHead)
            .expect_stamp(row, expected)
            .publish(None)
    };
    for (row, guess) in [hidden, absent].into_iter().zip(guesses) {
        refused_over(publish("probe", row, guess), row);
    }
    publish("snapshot/hidden", hidden, None).unwrap();
    publish("snapshot/absent", absent, None).unwrap();
}

#[test]
fn an_approved_digest_binds_the_records_the_landing_rests_on() {
    let home = open_on(RamMedia::new(&RamDisk::new()), config());
    let s = publisher(&home);
    let [work, waiver] = insert_pair(&s);
    let from = source(&s, work, Door::MergeCommit);
    let checked = stamp(&s, waiver);
    let refs = || {
        let refs = s.branches().ref_transaction().unwrap();
        refs.pin(PIN, LandedCommit)
    };
    let resting = || refs().expect_stamp(waiver, checked);
    let digest = resting().review(from).unwrap().digest().unwrap();
    for changed in [refs(), refs().expect_stamp(waiver, None)] {
        let refused = changed.merge(from, Some(digest), None).unwrap_err();
        assert!(
            matches!(&refused, __e if __e.code() == "REL_MERGE_PLAN_CHANGED"),
            "{refused:?}"
        );
        assert!(s.branches().lookup(PIN).is_err());
    }
    resting().merge(from, Some(digest), None).unwrap();
}

#[test]
fn a_racing_write_never_lands_between_the_check_and_the_pin() {
    let home = open_on(RamMedia::new(&RamDisk::new()), config());
    let s = publisher(&home);
    let writer = home.session(principal(&home, "writer", OWNER)).unwrap();
    let waiver = insert_zero(&s, "waiver");
    thread::scope(|scope| {
        let racing = scope.spawn(|| {
            for x in 1..=200 {
                edit(&writer, vec![CadOp::SetPartX { part: waiver, x }]);
            }
        });
        for round in 0.. {
            if racing.is_finished() {
                break;
            }
            let name = format!("snapshot/{round}");
            let pin = s.pin().unwrap();
            let (seen, checked) = (pin.view(waiver).unwrap().x, pin.stamp(waiver).unwrap());
            drop(pin);
            let refs = s.branches().ref_transaction().unwrap();
            let outcome = refs
                .pin(&name, BranchHead)
                .expect_stamp(waiver, checked)
                .publish(None);
            // The pinned head holds the record exactly as it was checked.
            match (outcome, s.branches().lookup(&name)) {
                (Ok(_), Ok(pinned)) => {
                    s.branches().switch(pinned).unwrap();
                    assert_eq!(s.pin().unwrap().view(waiver).unwrap().x, seen);
                    s.branches().switch(MAIN).unwrap();
                }
                (outcome, Err(_)) => refused_over(outcome, waiver),
                (Err(refused), Ok(_)) => panic!("a refused pin opened: {refused:?}"),
            }
        }
    });
}
