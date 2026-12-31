//! Compare every prefix with a two-field history. The final write is also
//! interrupted at the WAL append and the receipt's durability barrier.
use super::super::directory_open::in_directory;
use super::super::fixture::grant;
use super::*;
use worth_query_host::{ConflictReview, Home};
use worth_query_ops::OpsReadExt;
use worth_query_ops::OpsSessionExt;
use worth_store::{FaultEffect, FaultPlan, FsMedia, Media, MediaOp};

fn stage(s: &Session<Cad>, selected: CommitId, row: EntityRef<Part>) -> ConflictReview<Cad> {
    let mut r = s
        .branches()
        .review(worth_query_host::ReviewTarget::Revert(selected))
        .unwrap();
    let field = r
        .conflicts()
        .iter()
        .find(|c| matches!(c, worth_query_host::Conflict::Field { .. }))
        .unwrap()
        .clone();
    r.resolve(&field, RestoreBefore).unwrap();
    let x = r.with_candidate(|v| Ok(v.view(row)?.x)).unwrap();
    assert_eq!(x, 2);
    r
}

fn run(open: impl Fn() -> Home<Cad>) {
    let home = open();
    let who = principal(&home, "maker", OWNER);
    let second = principal(&home, "writer", OWNER);
    let s = home.session(who).unwrap();
    let other = home.session(second).unwrap();
    let row = s
        .act(Run::fresh(crate::suite::fixture::InsertPart {
            scope: None,
            name: crate::suite::fixture::text("plate"),
            x: 2,
            y: 0,
        }))
        .and_then(Acted::executed)
        .unwrap()
        .0;
    let b = s.branches();
    let mut seed = 909_u64;
    let mut prefix = vec![];
    let mut next = || {
        seed = seed.wrapping_mul(6364136223846793005).wrapping_add(1);
        ((seed >> 32) % 100) as i64 + 10
    };
    let mut current = s.pin().unwrap().commit();
    let mut expected = (2, 0);
    let mut work = None;
    macro_rules! check {
        ($op:expr) => {{
            prefix.push($op);
            let pin = other.pin().unwrap();
            let actual = pin.view(row).unwrap();
            assert_eq!(
                (pin.commit(), actual.x, actual.y),
                (current, expected.0, expected.1),
                "seed 909 {prefix:?}"
            );
            assert_eq!(
                other.commit_log(None, 1).unwrap().records()[0].commit(),
                current,
                "seed 909 {prefix:?}"
            );
            assert_eq!(b.lookup("other").ok(), work, "seed 909 {prefix:?}");
        }};
    }
    check!("insert");
    let selected = write(&s, row, Some(3), None);
    current = selected;
    expected.0 = 3;
    check!("select");
    work = Some(b.create("other").unwrap());
    check!("fork");
    current = write(&other, row, Some(4), None);
    expected.0 = 4;
    check!("concurrent edit");
    drop(stage(&s, selected, row));
    check!("discard");
    for _ in 0..8 {
        match next() % 3 {
            0 => {
                drop(stage(&s, selected, row));
                check!("resolve and cancel");
            }
            1 => {
                let mut r = b
                    .review(worth_query_host::ReviewTarget::Revert(selected))
                    .unwrap();
                let field = r
                    .conflicts()
                    .iter()
                    .find(|c| matches!(c, worth_query_host::Conflict::Field { .. }))
                    .unwrap()
                    .clone();
                r.resolve(&field, KeepCurrent).unwrap();
                let x = r.with_candidate(|v| Ok(v.view(row)?.x)).unwrap();
                assert_eq!(x, expected.0, "seed 909 {prefix:?}");
                let worth_query_host::LandingOutcome::Landed { receipt } =
                    r.commit(None, None).unwrap()
                else {
                    panic!("expected revert to land");
                };
                assert!(!receipt.changed(), "seed 909 {prefix:?}");
                check!("keep");
            }
            _ => {
                expected.1 += next();
                current = write(&other, row, None, Some(expected.1));
                check!("competing edit");
            }
        }
    }
    let old = stage(&s, selected, row);
    check!("inspect again");
    expected.1 = next();
    current = write(&other, row, None, Some(expected.1));
    check!("sibling edit");
    assert!(old.commit(None, None).is_err());
    check!("stale");
    let shown = stage(&s, selected, row);
    let scope = GrantTarget::Scope(SCOPE);
    home.govern(|tx| tx.revoke(scope, worth_query_host::grant_named(b"maker")))
        .unwrap();
    assert!(shown.commit(None, None).is_err());
    check!("revoked");
    grant(&home, ("restored", who), OWNER, scope);
    let shown = stage(&s, selected, row);
    check!("restored");
    let parent = current;
    let worth_query_host::LandingOutcome::Landed { receipt } = shown.commit(None, None).unwrap()
    else {
        panic!("landed")
    };
    current = receipt.commit().unwrap();
    expected.0 = 2;
    check!("land");
    drop((s, other, home));
    let home = open();
    let cold = home.session(who).unwrap();
    let pin = cold.pin().unwrap();
    let p = pin.view(row).unwrap();
    let meta = cold.commit_info(current).unwrap().unwrap();
    assert_eq!(
        (pin.commit(), p.x, p.y),
        (current, expected.0, expected.1),
        "seed 909 {prefix:?} restart"
    );
    assert_eq!(meta.parents(), [parent]);
    assert_eq!(meta.replayed_from(), Some(selected));
    assert_eq!(cold.branches().lookup("other").ok(), work);
}

#[test]
fn seed_909_checks_each_prefix_across_restart() {
    let disk = RamDisk::new();
    run(|| open_on(RamMedia::new(&disk), config()));
    in_directory("reviewed-revert", |root| {
        run(|| open_on(FsMedia::open(root).unwrap(), config()))
    });
}

fn image() -> (
    RamDisk,
    worth_query_decl::EntityId,
    EntityRef<Part>,
    CommitId,
    CommitId,
) {
    let disk = RamDisk::new();
    let (home, s, row) = start(&disk);
    let selected = write(&s, row, Some(3), None);
    let current = write(&s, row, Some(4), Some(9));
    let who = s.principal();
    drop(s);
    home.close().unwrap();
    drop(home);
    disk.crash();
    (disk, who, row, selected, current)
}

#[test]
fn torn_frame_and_lost_reply_recover_only_matching_prefixes() {
    let (disk, who, row, id, _) = image();
    let tip = || {
        let files = RamMedia::new(&disk).list("wal").unwrap();
        disk.contents(&format!("wal/{}", files.last().unwrap()))
            .unwrap()
    };
    let before = tip().len();
    let home = open_on(RamMedia::new(&disk), config());
    let s = home.session(who).unwrap();
    stage(&s, id, row).commit(None, None).unwrap();
    let sync = worth_query_ops::OpsHome::new(&home)
        .media_counters()
        .file_syncs()
        - 1;
    let bytes = tip().split_off(before);
    let first = 24 + u32::from_le_bytes(bytes[..4].try_into().unwrap()) as usize;
    let keep = first + (bytes.len() - first) / 2;
    for (operation, nth, effect, landed) in [
        (MediaOp::Append, 1, FaultEffect::TornWrite { keep }, false),
        (MediaOp::Sync, sync, FaultEffect::CrashAfter, true),
    ] {
        let (disk, who, row, id, current) = image();
        let plan = FaultPlan::crash_at(operation, nth, effect);
        let home = open_on(RamMedia::with_faults(&disk, plan), config());
        let s = home.session(who).unwrap();
        let shown = stage(&s, id, row);
        assert_eq!(
            worth_query_ops::OpsHome::new(&home).media_counters().writes,
            0
        );
        let error = shown.commit(None, None).unwrap_err();
        if landed {
            assert!(
                matches!(&error, __e if __e.code() == "REL_OUTCOME_UNKNOWN"),
                "{error:?}"
            );
        }
        drop((s, home));
        let home = open_on(RamMedia::new(&disk), config());
        let cold = home.session(who).unwrap();
        let pin = cold.pin().unwrap();
        let p = pin.view(row).unwrap();
        assert_eq!((p.x, p.y), (if landed { 2 } else { 4 }, 9));
        if landed {
            let record = cold.commit_info(pin.commit()).unwrap().unwrap();
            assert_eq!(record.parents(), [current]);
            assert_eq!(record.replayed_from(), Some(id));
            assert_eq!(record.kind(), TransactionKind::Revert);
        } else {
            assert_eq!(pin.commit(), current);
        }
    }
}

#[test]
fn reverting_a_field_edit_after_a_move_restores_the_whole_part_to_its_original_scope() {
    use super::super::fixture::{text, EDITED_ELSEWHERE};
    let (home, s, row) = start(&RamDisk::new());
    let [other, _] = EDITED_ELSEWHERE;
    grant(
        &home,
        ("other", s.principal()),
        OWNER,
        GrantTarget::Scope(other),
    );
    let selected = write(&s, row, Some(3), None);
    s.act(Run::fresh(EditCad {
        batch: super::super::fixture::CadOps {
            ops: vec![CadOp::MovePartScope {
                part: row,
                scope: other.get(),
            }],
        },
    }))
    .and_then(Acted::executed)
    .unwrap();
    let moved = s.pin().unwrap();
    assert!(moved.partition::<Part>(SCOPE).unwrap().is_empty());
    assert_eq!(moved.partition::<Part>(other).unwrap().len(), 1);
    let branches = s.branches();
    let mut review = branches
        .review(worth_query_host::ReviewTarget::Revert(selected))
        .unwrap();
    let placement = review
        .conflicts()
        .iter()
        .find(|c| matches!(c, worth_query_host::Conflict::Relation { .. }))
        .unwrap()
        .clone();
    review.resolve(&placement, RestoreBefore).unwrap();
    let part = review.with_candidate(|v| v.view(row)).unwrap();
    assert_eq!((part.x, part.name), (2, text::<64>("plate")));
    assert!(matches!(
        review.commit(None, None).unwrap(),
        worth_query_host::LandingOutcome::Landed { .. }
    ));
    let restored = s.pin().unwrap();
    assert_eq!(restored.partition::<Part>(SCOPE).unwrap().len(), 1);
    assert!(restored.partition::<Part>(other).unwrap().is_empty());
    let part = restored.view(row).unwrap();
    assert_eq!((part.x, part.y, part.name), (2, 0, text::<64>("plate")));
}
