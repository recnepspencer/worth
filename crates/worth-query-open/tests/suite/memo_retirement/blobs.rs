//! A retired output's blob is garbage like any other; a kept one's is not.

use worth_query_ops::ReclaimLimits;
use worth_store::{FaultEffect, FaultPlan, MediaOp};

use super::*;

pub(super) const BYTES: usize = 20 << 10;

/// The rendered sheet of a plate, distinct for each size.
pub(super) fn sheet(size: i64) -> Result<Sheet, Error> {
    sheet_of(size, BYTES)
}

pub(super) fn sheet_of(size: i64, bytes: usize) -> Result<Sheet, Error> {
    let bytes: Vec<u8> = size.to_le_bytes().into_iter().cycle().take(bytes).collect();
    Ok(RawBytes::try_new(bytes)?)
}

pub(super) fn reclaim<P: worth_query_decl::WorthProgram>(home: &Home<P>) -> u64 {
    let limits = ReclaimLimits::UNBOUNDED;
    let report = worth_query_ops::OpsHome::new(home)
        .reclaim_within_budget(limits)
        .unwrap();
    report.objects_removed
}

/// Persists the sheet of each plate of `pin`; whether each is right.
pub(super) fn render<P: worth_query_decl::lowering::ProgramScope + Declares<Producer, Render>>(
    home: &Home<P>,
    pin: &PinnedSnapshot<P>,
    plates: &[(Id, i64)],
) -> Result<(), Error> {
    for (plate, size) in plates {
        let rendered = home.save::<Render>(pin, Rendering::Of(*plate))?;
        assert_eq!(rendered, sheet(*size)?);
    }
    Ok(())
}

pub(super) fn sized(ids: &[Id]) -> Vec<(Id, i64)> {
    ids.iter().copied().zip(0..).collect()
}

#[test]
fn only_retired_outputs_release_their_blobs_to_reclamation() {
    let disk = RamDisk::new();
    let ran = Ran::default();
    let budget = MemoBudget::default().durable_rows(2);
    let home: Home<Press> = ran.open(&disk, config().memo_budget(budget));
    let presser = session(&home);
    let ids = sized(&plates(&presser, 5));
    render(&home, &presser.pin().unwrap(), &ids).unwrap();
    assert_eq!(reclaim(&home), 0, "every durable output is held");
    assert_eq!(retire(&home, WHOLE), step(5, 3));
    assert_eq!(reclaim(&home), 3);
    drop(presser);

    let home: Home<Press> = ran.cold(&disk, home);
    let presser = session(&home);
    ran.take();
    render(&home, &presser.pin().unwrap(), &ids).unwrap();
    assert_eq!(ran.take(), [0, 1, 2], "the kept outputs are still stored");
}

#[test]
fn a_crash_anywhere_in_retirement_or_reclamation_loses_no_row_and_no_answer() {
    let ran = Ran::default();
    let keeping_one = || config().memo_budget(MemoBudget::default().durable_rows(1));
    let build = || {
        let disk = RamDisk::new();
        let home: Home<Press> = ran.open(&disk, config());
        let presser = session(&home);
        let ids = sized(&plates(&presser, 4));
        render(&home, &presser.pin().unwrap(), &ids).unwrap();
        (disk, presser.pin().unwrap().commit(), ids)
    };
    let maintain = |home: &Home<Press>| {
        let storage = &home;
        worth_query_ops::OpsHome::new(storage).retire_memos_within_budget(WHOLE)?;
        worth_query_ops::OpsHome::new(storage).reclaim_within_budget(ReclaimLimits::UNBOUNDED)
    };
    let (twin, ..) = build();
    let home: Home<Press> = ran.open(&twin, keeping_one());
    let opening = worth_query_ops::OpsHome::new(&home).media_counters();
    assert_eq!(maintain(&home).unwrap().objects_removed, 3);
    let spent = worth_query_ops::OpsHome::new(&home)
        .media_counters()
        .since(&opening);
    assert!(spent.file_syncs() > 0 && spent.atomic_replaces > 0);
    let points = (1..=spent.file_syncs())
        .map(|n| (MediaOp::Sync, opening.file_syncs() + n))
        .chain(
            (1..=spent.atomic_replaces)
                .map(|n| (MediaOp::AtomicReplace, opening.atomic_replaces + n)),
        );
    for (op, at) in points {
        for effect in [FaultEffect::CrashBefore, FaultEffect::CrashAfter] {
            let (disk, head, ids) = build();
            let plan = FaultPlan::crash_at(op, at, effect);
            let media = RamMedia::with_faults(&disk, plan);
            let bounded = keeping_one().storage(worth_query_open::StoragePolicy {
                max_commit_bytes: 64 << 20,
                ..Default::default()
            });
            let home: Home<Press> = ran.open_on(media, bounded);
            drop(maintain(&home));
            drop(home);
            assert_eq!(disk.crashes(), 1, "{op:?} {at} {effect:?}");
            let home: Home<Press> = ran.open(&disk, config());
            let presser = session(&home);
            let pin = presser.pin().unwrap();
            assert_eq!(pin.commit(), head);
            render(&home, &pin, &ids).unwrap();
            let plates: Vec<_> = ids.iter().map(|(id, _)| *id).collect();
            assert_eq!(sizes(&presser, &plates), [0, 1, 2, 3]);
        }
    }
}
