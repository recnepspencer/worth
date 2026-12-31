use super::*;

#[test]
fn cancelled_gesture_can_drain_after_close_seals_the_home() {
    in_directory("sealed-gesture", |path| {
        let mut archive = BackupArchive::create(path).unwrap();
        let source = super::super::program::home();
        let teller = member(&source, "teller", TELLER);
        let storage = &source;
        let base = storage.start_archive(&mut archive, plan()).unwrap();
        let initial = storage.activate_archive(&base).unwrap();
        let before = source.media_counters();
        teller.begin_gesture().unwrap().cancel().unwrap();
        drop(teller);
        assert_eq!(source.media_counters().since(&before).full_syncs, 0);
        assert!(matches!(
            source.close(),
            Err(Error::Store(e)) if matches!(&*e, worth_query_host::StoreError::ArchiveBehind)
        ));
        assert_eq!(source.media_counters().since(&before).full_syncs, 2);
        assert_eq!(
            storage.archive_status().unwrap().unwrap().acknowledged,
            initial.acknowledged
        );
        let ack = storage
            .archive_step(&mut archive, 4)
            .unwrap()
            .acknowledged
            .unwrap();
        assert_eq!(ack.through(), base.cut.through + 2);
        assert_eq!(source.media_counters().since(&before).full_syncs, 2);
        source.close().unwrap();
    });
}
