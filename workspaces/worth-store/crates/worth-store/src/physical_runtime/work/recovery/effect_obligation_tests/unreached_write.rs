//! A buffered write no durable root reads (a new artifact's creation or a
//! candidate frame's writeback) journals nothing unless its outcome is
//! retained. The same range written where a root may read journals before
//! its effect (`journaled_effect_writes_its_record_before_and_retires_it_durably`).

use super::{
    digest, identity, inventory, journal_cost, range_family, range_target, with_media, Exposure,
    JournalCost, PhysicalEffectJournal,
};

#[test]
fn an_unreached_buffered_write_journals_nothing_when_it_completes_or_is_refused() {
    let root = tempfile::tempdir().unwrap();
    with_media(root.path(), |media| {
        let journal = PhysicalEffectJournal::new(media);
        let before = media.counters();
        for operation in 1..=8 {
            let completed = unreached(media, &journal, operation);
            journal.finish(media, completed).unwrap();
        }
        let refused = unreached(media, &journal, 9);
        journal.abandon(media, refused).unwrap();
        assert_eq!(
            journal_cost(before, media.counters()),
            JournalCost::default(),
            "eight completed writes and a refused one cost no record"
        );
        assert!(inventory(media).obligations().is_empty());
    });
}

#[test]
fn a_retained_unreached_write_leaves_a_record_that_requires_inspection() {
    let root = tempfile::tempdir().unwrap();
    with_media(root.path(), |media| {
        let journal = PhysicalEffectJournal::new(media);
        let prepared = unreached(media, &journal, 1);
        assert!(
            inventory(media).obligations().is_empty(),
            "nothing is journaled before the effect"
        );
        journal.retain(media, prepared).unwrap();
        let inventory = inventory(media);
        assert_eq!(inventory.obligations().len(), 1);
        assert_eq!(inventory.obligations()[0].target(), range_target());
        assert_eq!(inventory.obligations()[0].payload_digest(), digest());
        assert!(inventory.requires_inspection());
    });
}

fn unreached<'journal>(
    media: &worth_store_physical_backend::QualifiedFilesystemMedia,
    journal: &'journal PhysicalEffectJournal,
    operation: u64,
) -> super::super::PreparedPhysicalEffect<'journal> {
    journal
        .prepare(
            media,
            identity(media, operation),
            range_family(),
            range_target(),
            digest(),
            Exposure::UnreachedBufferedWrite,
        )
        .unwrap()
}
