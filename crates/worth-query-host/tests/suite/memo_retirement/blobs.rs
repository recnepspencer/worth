//! A retired output's blob is garbage like any other; a kept one's is not.

use crate::suite::one_job::PersistOnce;
use worth_query_host::ReclaimLimits;
use worth_store::{FaultEffect, FaultPlan, MediaOp};

use super::*;

const BYTES: usize = 20 << 10;

/// The rendered sheet of a plate, distinct for each size.
pub(super) fn sheet(size: i64) -> Result<Sheet, Error> {
    let bytes: Vec<u8> = size.to_le_bytes().into_iter().cycle().take(BYTES).collect();
    Ok(InlineBytes::try_new(bytes)?)
}

pub(super) fn reclaim<P: worth_query_decl::WorthProgram>(home: &Home<P>) -> u64 {
    let limits = ReclaimLimits::UNBOUNDED;
    let report = home.storage().reclaim_within_budget(limits).unwrap();
    report.objects_removed
}

impl Ran {
    /// Persists the sheet of each plate of `pin`; whether each is right.
    pub(super) fn render<P>(
        &self,
        home: &Home<P>,
        pin: &PinnedSnapshot<P>,
        plates: &[(Id, i64)],
    ) -> Result<(), Error>
    where
        P: Declares<Entity, Plate> + Declares<Producer, Render>,
    {
        for (plate, size) in plates {
            let rows = [plate.id()];
            let reading = Reading::for_rows(b"sheet", &rows);
            let rendered = home.save::<Render>(pin, reading, |reads, _| {
                Ok(sheet(self.size(reads, *plate)?)?)
            })?;
            assert_eq!(rendered, sheet(*size)?);
        }
        Ok(())
    }
}

pub(super) fn sized(ids: &[Id]) -> Vec<(Id, i64)> {
    ids.iter().copied().zip(0..).collect()
}

#[test]
fn only_retired_outputs_release_their_blobs_to_reclamation() {
    let disk = RamDisk::new();
    let ran = Ran::default();
    let budget = MemoBudget::default().durable_rows(2);
    let home: Home<Press> = open(&disk, config().memo_budget(budget));
    let presser = session(&home);
    let ids = sized(&plates(&presser, 5));
    ran.render(&home, &presser.pin().unwrap(), &ids).unwrap();
    assert_eq!(reclaim(&home), 0, "every durable output is held");
    assert_eq!(retire(&home, WHOLE), step(5, 3));
    assert_eq!(reclaim(&home), 3);
    drop(presser);

    let home: Home<Press> = cold(&disk, home);
    let presser = session(&home);
    ran.take();
    ran.render(&home, &presser.pin().unwrap(), &ids).unwrap();
    assert_eq!(ran.take(), [0, 1, 2], "the kept outputs are still stored");
}

#[test]
fn a_crash_anywhere_in_retirement_or_reclamation_loses_no_row_and_no_answer() {
    let ran = Ran::default();
    let keeping_one = || config().memo_budget(MemoBudget::default().durable_rows(1));
    let build = || {
        let disk = RamDisk::new();
        let home: Home<Press> = open(&disk, config());
        let presser = session(&home);
        let ids = sized(&plates(&presser, 4));
        ran.render(&home, &presser.pin().unwrap(), &ids).unwrap();
        (disk, presser.pin().unwrap().commit(), ids)
    };
    let maintain = |home: &Home<Press>| {
        let storage = home.storage();
        storage.retire_memos_within_budget(WHOLE)?;
        storage.reclaim_within_budget(ReclaimLimits::UNBOUNDED)
    };
    let (twin, ..) = build();
    let home: Home<Press> = open(&twin, keeping_one());
    let opening = home.media_counters();
    assert_eq!(maintain(&home).unwrap().objects_removed, 3);
    let spent = home.media_counters().since(&opening);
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
            let bounded = keeping_one().with_max_commit_bytes(64 << 20);
            drop(maintain(&Home::<Press>::open(media, bounded).unwrap().0));
            assert_eq!(disk.crashes(), 1, "{op:?} {at} {effect:?}");
            let home: Home<Press> = open(&disk, config());
            let presser = session(&home);
            let pin = presser.pin().unwrap();
            assert_eq!(pin.commit(), head);
            ran.render(&home, &pin, &ids).unwrap();
            let plates: Vec<_> = ids.iter().map(|(id, _)| *id).collect();
            assert_eq!(sizes(&presser, &plates), [0, 1, 2, 3]);
        }
    }
}
