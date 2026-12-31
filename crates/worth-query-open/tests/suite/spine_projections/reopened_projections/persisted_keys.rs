use super::*;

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
    worth_query_ops::OpsHome::new(&home).checkpoint().unwrap();
    home.close().unwrap();
    drop(home);
    let (_home, session) = slate_on(&disk, "after");
    edit(
        &session,
        vec![SlateOp::SetSlotB {
            row,
            value: Some(2),
        }],
    )
    .unwrap();
    let refused = edit(
        &session,
        vec![insert_slot_op(Slot {
            a: Some(1),
            b: Some(2),
            ..slot(2, 3, "twin", "row")
        })],
    )
    .unwrap_err();
    assert!(is_unique_refusal(&refused), "{refused}");
}

#[test]
fn wal_only_reopen_binds_ordered_projection_sources() {
    check_projection_sources(false);
}

#[test]
fn checkpoint_with_tail_binds_ordered_projection_sources() {
    check_projection_sources(true);
}

#[test]
fn wal_only_reopen_binds_spatial_axes() {
    check_spatial_axes(false);
}

#[test]
fn checkpoint_reopen_binds_spatial_axes() {
    check_spatial_axes(true);
}

#[test]
fn wal_binds_program_name_before_epoch_reservation() {
    check_program_name(false, false);
}

#[test]
fn checkpoint_binds_program_name_before_repair() {
    check_program_name(true, false);
}

#[test]
fn checkpoint_with_tail_binds_program_name_before_repair() {
    check_program_name(true, true);
}

#[test]
fn a_fork_keeps_the_program_name_but_allows_a_compatible_program_version() {
    use worth_query_host::HomeId;

    let (home, session) = super::super::slate();
    let row = insert(&session, slot(10, 20, "kept", "data"));
    let disk = RamDisk::new();
    let fork_config = || {
        HomeConfig::new(
            HomeId::from_bytes([43; 16]),
            clock(),
            CursorKey::new([7; 32]),
        )
    };
    let media = || RamMedia::new(&disk);
    drop(
        worth_query_ops::OpsHome::new(&home)
            .environment_fork(media(), fork_config())
            .unwrap(),
    );
    assert_foreign(
        worth_query_open::HomeBuilder::<Foreign>::new(media(), fork_config())
            .open()
            .err()
            .expect("foreign fork"),
    );
    let (upgraded, report) = worth_query_open::HomeBuilder::<Upgrade>::new(media(), fork_config())
        .open()
        .unwrap();
    assert!(report.from_checkpoint);
    worth_query_ops::OpsHome::new(&upgraded)
        .checkpoint()
        .unwrap();
    drop(upgraded);
    let (original, _) = worth_query_open::HomeBuilder::<Slate>::new(media(), fork_config())
        .open()
        .unwrap();
    let reader = original.session(session.principal()).unwrap();
    assert_eq!(stabbed(&reader, 15), [row.id()]);
}

#[test]
fn permuted_declarations_reopen_the_same_directory_and_read_both_indexes() {
    use super::super::super::directory_open::{in_directory, layout_digest};
    use worth_query_open::DirectoryMode::{CreateOnly, ExistingOnly};
    in_directory("permuted-declarations", |path| {
        let created =
            worth_query_open::HomeBuilder::<Calendar>::directory(path, CreateOnly, config());
        let (home, created) = scheduled(created).open().unwrap();
        let (who, row) = seed_calendar(&home);
        worth_query_ops::OpsHome::new(&home).checkpoint().unwrap();
        let original = layout_digest(path, &home, 1);
        drop(home);

        let reordered =
            worth_query_open::HomeBuilder::<Reordered>::directory(path, ExistingOnly, config());
        let (home, report) = scheduled(reordered).open().unwrap();
        assert!(report.from_checkpoint && !report.created);
        assert_eq!(layout_digest(path, &home, 2), original);
        assert_eq!(report.epoch, created.epoch + 1);
        let pin = home.session(who).unwrap().pin().unwrap();
        let spans = pin.probe::<Spans>(15).unwrap();
        let texts = pin.search::<Texts>(&["kept"], 10).unwrap();
        assert_eq!(
            spans.iter().map(|hit| hit.entity()).collect::<Vec<_>>(),
            [row.id()]
        );
        assert_eq!(
            texts
                .iter()
                .map(|hit| hit.row().entity())
                .collect::<Vec<_>>(),
            [row.id()]
        );
    });
}

#[test]
fn reordering_relations_preserves_a_durable_answer_that_reads_them() {
    let disk = RamDisk::new();
    let home = scheduled(worth_query_open::HomeBuilder::<Calendar>::new(
        RamMedia::new(&disk),
        config(),
    ))
    .open()
    .unwrap()
    .0;
    let (who, row) = seed_calendar(&home);
    let pin = home.session(who).unwrap().pin().unwrap();
    assert!(home.save::<Schedule>(&pin, row).unwrap());
    drop((pin, home));
    let home = scheduled(worth_query_open::HomeBuilder::<Reordered>::new(
        RamMedia::new(&disk),
        config(),
    ))
    .open()
    .unwrap()
    .0;
    let pin = home.session(who).unwrap().pin().unwrap();
    let ask = || pin.once::<Schedule>(row).unwrap();
    assert_eq!(runs::<_, Schedule, _>(&home, &pin, ask), (true, 0));
}

#[test]
fn renaming_an_index_in_place_refuses_directory_reopen() {
    use super::super::super::directory_open::{image, in_directory};
    use worth_query_open::DirectoryMode::{CreateOnly, ExistingOnly};

    in_directory("renamed-index", |path| {
        drop(
            worth_query_open::HomeBuilder::<Slate>::directory(path, CreateOnly, config())
                .open()
                .unwrap(),
        );
        let before = image(path);
        assert_incompatible(
            worth_query_open::HomeBuilder::<RenamedSpan>::directory(path, ExistingOnly, config())
                .open()
                .err(),
        );
        assert!(before == image(path));
    });
}

#[test]
fn unchanged_physical_slots_still_bind_key_types_and_shared_index_names() {
    let disk = RamDisk::new();
    let media = || RamMedia::new(&disk);
    drop(
        worth_query_open::HomeBuilder::<Readings>::new(media(), config())
            .open()
            .unwrap(),
    );
    assert_incompatible(
        worth_query_open::HomeBuilder::<NarrowReadings>::new(media(), config())
            .open()
            .err(),
    );
    assert_incompatible(
        worth_query_open::HomeBuilder::<ExtraIndex>::new(media(), config())
            .open()
            .err(),
    );
    drop(
        worth_query_open::HomeBuilder::<Readings>::new(media(), config())
            .open()
            .unwrap(),
    );
}
