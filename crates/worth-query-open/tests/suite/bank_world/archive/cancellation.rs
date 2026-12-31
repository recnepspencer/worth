use super::*;

#[test]
fn cancelled_gesture_can_drain_after_close_seals_the_home() {
    in_directory("sealed-gesture", |path| {
        let mut archive = BackupArchive::create(path).unwrap();
        let source = super::super::program::home();
        let teller = member(&source, "teller", TELLER);
        let storage = &source;
        let base = worth_query_ops::OpsHome::new(storage)
            .start_archive(&mut archive, plan())
            .unwrap();
        let initial = worth_query_ops::OpsHome::new(storage)
            .activate_archive(&base)
            .unwrap();
        let before = worth_query_ops::OpsHome::new(&source).media_counters();
        teller.begin_gesture().unwrap().cancel().unwrap();
        drop(teller);
        assert_eq!(
            worth_query_ops::OpsHome::new(&source)
                .media_counters()
                .since(&before)
                .full_syncs,
            0
        );
        assert!(matches!(
            source.close(),
            Err(ref __e) if __e.code() == "STORE_ARCHIVE_BEHIND"));
        assert_eq!(
            worth_query_ops::OpsHome::new(&source)
                .media_counters()
                .since(&before)
                .full_syncs,
            2
        );
        assert_eq!(
            worth_query_ops::OpsHome::new(storage)
                .archive_status()
                .unwrap()
                .unwrap()
                .acknowledged,
            initial.acknowledged
        );
        let ack = worth_query_ops::OpsHome::new(storage)
            .archive_step(&mut archive, 4)
            .unwrap()
            .acknowledged
            .unwrap();
        assert_eq!(ack.through(), base.cut.through + 2);
        assert_eq!(
            worth_query_ops::OpsHome::new(&source)
                .media_counters()
                .since(&before)
                .full_syncs,
            2
        );
        source.close().unwrap();
    });
}
