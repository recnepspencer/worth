use super::atomic_merge_court::{assert_target, diverged, merge, reopen};
use super::*;
use worth_query_host::facade::branches::MergeOutcome;

#[test]
fn subscribers_deliver_the_authored_and_derived_change_at_one_position() {
    for directory in [None, Some(temp_home("merge-live-visibility"))] {
        let workshop = Workshop::open(directory.as_deref());
        let session = workshop.session();
        let side = diverged(&workshop, &session);
        let mut authored = session.subscribe(ReadPart { part: 2 }).unwrap();
        let mut derived = session.subscribe(ReadFootprint { part: 2 }).unwrap();
        assert_eq!(authored.current().unwrap()[0].depth, program::DEPTH);
        assert_eq!(derived.current().unwrap()[0].area, 4 * program::DEPTH);

        assert!(matches!(merge(&session, side), MergeOutcome::Merged { .. }));
        assert_eq!(authored.refresh(&session).unwrap().unwrap()[0].depth, 7);
        assert_eq!(derived.refresh(&session).unwrap().unwrap()[0].area, 28);
        assert_eq!(
            authored.acknowledged_resume_basis().unwrap().position,
            derived.acknowledged_resume_basis().unwrap().position,
        );
        assert!(authored.refresh(&session).unwrap().is_none());
        assert!(derived.refresh(&session).unwrap().is_none());
        authored.close().unwrap();
        derived.close().unwrap();
        drop(session);

        let workshop = reopen(workshop, directory.as_deref());
        assert_target(&workshop.session(), 7);
        workshop.close();
        if let Some(path) = directory {
            std::fs::remove_dir_all(path).unwrap();
        }
    }
}
