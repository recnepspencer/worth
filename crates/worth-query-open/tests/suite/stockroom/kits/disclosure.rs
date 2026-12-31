use super::*;
use worth_query_ops::{OpsSessionExt, PinnedSnapshotOpsExt};

#[test]
fn backup_inspection_and_isolated_restore_preserve_129_released_tags() {
    crate::suite::directory_open::in_directory("kits", |path| {
        let limits = RecoveryLimits::default();
        let request = BackupRequest {
            attempt: [3; 32],
            deployment: [1; 32],
            limits,
        };
        let mut archive = BackupArchive::create(path).unwrap();
        let source = builder(&RamDisk::new());
        let release = source.installed_release(request.deployment).unwrap();
        let home = source.open().unwrap().0;
        let owner = principal(&home, "planner", OWNER);
        let session = home.session(owner).unwrap();
        let roots = edit(&session, [KitOp::InsertFiveTaggedPairs]).items;
        let pin = session.pin().unwrap();
        for &root in &roots {
            assert_eq!(
                run(&pin, |w| worth_query_ops::OpsHome::new(&home)
                    .memo_writer()
                    .persist_fold::<Mass>(w, root)),
                Reduced::Complete(Grams(7))
            );
        }
        let receipt = worth_query_ops::OpsHome::new(&home)
            .backup(&mut archive, request)
            .unwrap();
        let verified = archive.verify(receipt.id, limits).unwrap();
        assert_eq!(verified.inspect(&release, limits).unwrap().cut, receipt.cut);
        let later = clock();
        later.advance(std::time::Duration::from_secs(30)).unwrap();
        let config = HomeConfig::new(HomeId::from_bytes([5; 16]), later, CursorKey::new([9; 32]));
        let (child, report) = worth_query_open::HomeBuilder::<Kits>::directory(
            path.with_extension("child"),
            DirectoryMode::CreateOnly,
            config,
        )
        .bind_released_fold::<Policy>()
        .recovery_source(worth_query_open::RecoveryOptions::new(
            HOME,
            request.deployment,
        ))
        .restore_isolated(verified)
        .unwrap();
        let restored = child.inspect(owner).unwrap();
        assert_eq!(restored.commit(), report.prefix.main_head);
        let mut tags = 0;
        for root in roots {
            let word = restored.released_fold::<Policy>(root).unwrap().unwrap();
            assert_eq!(
                worth_query_decl::lowering::encode_column(&word)
                    .unwrap()
                    .as_bytes()
                    .len()
                    - 8,
                8
            );
            tags += word.inherited.count_ones();
            assert_eq!(
                run(&restored, |w| w.fold::<Mass>(root)),
                Reduced::Complete(Grams(7))
            );
        }
        assert_eq!(tags, 129);
    });
}

#[test]
fn hidden_parts_and_lines_leave_the_reader_and_its_work_ledger_alone() {
    let mut worlds = Vec::new();
    let private = ScopeKey::named("private");
    let public = ScopeKey::DEFAULT;
    for (count, part, line) in [
        (0, public, public),
        (1, private, public),
        (3, private, public),
        (1, private, private),
        (3, private, private),
        (1, public, private),
        (3, public, private),
    ] {
        let home = builder(&RamDisk::new()).open().unwrap().0;
        let editor = home.session(principal(&home, "editor", OWNER)).unwrap();
        let reader = home.session(principal(&home, "customer", VIEWER)).unwrap();
        grant(
            &home,
            ("supplier", editor.principal()),
            OWNER,
            GrantTarget::Scope(private),
        );
        let root = edit(
            &editor,
            [
                KitOp::InsertItem { tare: 7, tags: 0 },
                KitOp::InsertItem { tare: 2, tags: 0 },
                KitOp::RelateByIdx {
                    from_idx: 0,
                    to_idx: 1,
                    quantity: 3,
                },
            ],
        )
        .items[0];
        let mut shipping = reader.live_fold::<Shipping>(root).unwrap();
        let before = reader.pin().unwrap();
        assert_eq!(
            run(&before, |w| shipping.poll(w.work())),
            Frame::Reset(Reduced::Complete(Grams(13)))
        );
        edit(
            &editor,
            [KitOp::InsertScopedChildren {
                root,
                count: count as u32,
                part_scope: part,
                line_scope: line,
                tare: 91,
                tags: 0,
            }],
        );
        let pin = reader.pin().unwrap();
        let stop = CancellationSource::new();
        let job = pin
            .compute_job(budget(100000, 10000000), stop.token())
            .unwrap();
        let (answer, ledger) = job.run(|j| j.fold::<Mass>(root)).unwrap();
        assert_eq!(answer, Reduced::Complete(Grams(13)));
        // Two nodes, one line and two evaluations, whatever is hidden.
        assert_eq!(ledger.work_units(), 5);
        let (withheld, spent) = job.run(|j| j.fold::<Shipping>(root)).unwrap();
        let hidden = count > 0;
        assert_eq!(
            withheld,
            if hidden {
                Reduced::Undisclosed
            } else {
                Reduced::Complete(Grams(13))
            }
        );
        assert_eq!(
            run(&pin, |w| shipping.poll(w.work())),
            if hidden {
                Frame::Delta(Reduced::Undisclosed)
            } else {
                Frame::Quiet
            }
        );
        // The editor sees every part, so omits none.
        let full = Reduced::Complete(Grams(13 + 91 * count));
        assert_eq!(mass(&editor, root), full);
        worlds.push((ledger, spent));
    }
    assert!(
        worlds.windows(2).all(|pair| pair[0] == pair[1]),
        "{worlds:?}"
    );
}

#[test]
fn withheld_field_absorbs_upward_and_the_owner_still_sees_it() {
    let home = builder(&RamDisk::new()).open().unwrap().0;
    let editor = home.session(principal(&home, "editor", OWNER)).unwrap();
    let reader = home.session(principal(&home, "customer", VIEWER)).unwrap();
    let root = edit(
        &editor,
        [
            KitOp::InsertItem { tare: 1, tags: 1 },
            KitOp::InsertItem { tare: 1, tags: 2 },
            KitOp::RelateByIdx {
                from_idx: 0,
                to_idx: 1,
                quantity: 1,
            },
        ],
    )
    .items[0];
    let seen = |s: &Session<Kits>| {
        let pin = s.pin().unwrap();
        run(&pin, |w| w.fold::<Flags>(root))
    };
    assert_eq!(
        seen(&editor),
        Reduced::Complete(Word {
            own: 3,
            inherited: 0
        })
    );
    assert_eq!(seen(&reader), Reduced::Undisclosed);
}

#[test]
fn equal_child_answer_stops_the_wave_and_rewired_line_wakes_its_reader() {
    let home = builder(&RamDisk::new()).open().unwrap().0;
    let session = home.session(principal(&home, "builder", OWNER)).unwrap();
    let seeded = edit(
        &session,
        [
            KitOp::InsertItem { tare: 0, tags: 0 },
            KitOp::InsertItem { tare: 0, tags: 0 },
            KitOp::InsertItem { tare: 1, tags: 0 },
            KitOp::InsertItem { tare: 1, tags: 0 },
            KitOp::InsertItem { tare: 10, tags: 0 },
            KitOp::RelateByIdx {
                from_idx: 0,
                to_idx: 1,
                quantity: 1,
            },
            KitOp::RelateByIdx {
                from_idx: 1,
                to_idx: 2,
                quantity: 2,
            },
            KitOp::RelateByIdx {
                from_idx: 1,
                to_idx: 3,
                quantity: 3,
            },
        ],
    );
    let (root, mid, spare) = (seeded.items[0], seeded.items[1], seeded.items[4]);
    let (left, right) = (seeded.lines[1].id(), seeded.lines[2].id());
    let mut watch = session.live_fold::<Mass>(root).unwrap();
    let mut poll = || {
        let pin = session.pin().unwrap();
        run(&pin, |w| watch.poll(w.work()))
    };
    assert_eq!(poll(), Frame::Reset(Reduced::Complete(Grams(5))));
    let before = worth_query_ops::OpsHome::new(&home)
        .memo_stats()
        .unwrap()
        .misses;
    edit(
        &session,
        [
            KitOp::SetLineQuantity {
                id: left,
                quantity: 3,
            },
            KitOp::SetLineQuantity {
                id: right,
                quantity: 2,
            },
        ],
    );
    assert_eq!(poll(), Frame::Quiet);
    assert_eq!(
        worth_query_ops::OpsHome::new(&home)
            .memo_stats()
            .unwrap()
            .misses
            - before,
        1
    );
    edit(
        &session,
        [KitOp::RewireLine {
            id: left,
            from: mid,
            to: spare,
        }],
    );
    assert_eq!(poll(), Frame::Delta(Reduced::Complete(Grams(32))));
    // A stop is no answer, so the movement stays owed.
    edit(
        &session,
        [KitOp::SetItemTare {
            item: spare,
            tare: 20,
        }],
    );
    let pin = session.pin().unwrap();
    let stop = CancellationSource::new();
    let job = pin.compute_job(budget(3, 10000000), stop.token()).unwrap();
    let error = job.run(|j| watch.poll(j.work())).unwrap_err();
    assert_eq!(
        error.interruption(),
        Some(worth_query_host::Interruption::BudgetExceeded)
    );
    assert_eq!(
        run(&pin, |w| watch.poll(w.work())),
        Frame::Delta(Reduced::Complete(Grams(62)))
    );
}

#[test]
fn merged_branches_refold_to_the_cold_answer_and_refuse_a_joint_cycle() {
    let home = builder(&RamDisk::new()).open().unwrap().0;
    let session = home.session(principal(&home, "builder", OWNER)).unwrap();
    let seeded = edit(
        &session,
        [
            KitOp::InsertItem { tare: 0, tags: 0 },
            KitOp::InsertItem { tare: 5, tags: 1 },
            KitOp::InsertItem { tare: 1, tags: 4 },
            KitOp::RelateByIdx {
                from_idx: 0,
                to_idx: 1,
                quantity: 2,
            },
        ],
    );
    let (root, part, spare) = (seeded.items[0], seeded.items[1], seeded.items[2]);
    let line = seeded.lines[0].id();
    let side = session.branches().create("side").unwrap();
    session.branches().switch(side).unwrap();
    edit(
        &session,
        [
            KitOp::SetLineQuantity {
                id: line,
                quantity: 3,
            },
            KitOp::RelateLine {
                from: part,
                to: spare,
                quantity: 1,
            },
        ],
    );
    session.branches().switch(MAIN).unwrap();
    edit(
        &session,
        [KitOp::SetItemTare {
            item: part,
            tare: 7,
        }],
    );
    assert_eq!(mass(&session, root), Reduced::Complete(Grams(14)));
    let review = session
        .branches()
        .review(worth_query_host::ReviewTarget::Merge(side))
        .unwrap();
    assert!(review.conflicts().is_empty(), "{review:?}");
    session
        .branches()
        .merge_branch(side, Some(review.digest().unwrap()), None)
        .unwrap();
    assert_eq!(mass(&session, root), Reduced::Complete(Grams(24)));
    assert_eq!(
        session
            .pin()
            .unwrap()
            .released_fold::<Policy>(root)
            .unwrap(),
        Some(Word {
            own: 0,
            inherited: 5
        })
    );

    let other = session.branches().create("other").unwrap();
    session.branches().switch(other).unwrap();
    let extra = edit(
        &session,
        [
            KitOp::InsertItem { tare: 1, tags: 0 },
            KitOp::RelateLastToItem {
                to: root,
                quantity: 1,
            },
        ],
    )
    .items[0];
    session.branches().switch(MAIN).unwrap();
    let head = session.pin().unwrap().commit();
    let cycle = session
        .act(Run::fresh(Edit::ops([KitOp::RelateLine {
            from: spare,
            to: root,
            quantity: 1,
        }])))
        .and_then(Acted::executed);
    let Err(worth_query_runtime::ErrorInner::Relational(refused)) =
        cycle.as_ref().map_err(worth_query_runtime::error_inner)
    else {
        panic!("{:?}", cycle.err())
    };
    // The law refuses the new line before any released fold settles.
    assert_eq!(
        **refused,
        worth_relational::Error::Law {
            law: GraphBreach::Acyclicity,
            entity: spare.id()
        }
    );
    assert_eq!(session.pin().unwrap().commit(), head);
    assert_eq!(
        session
            .pin()
            .unwrap()
            .released_fold::<Policy>(extra)
            .unwrap(),
        None
    );

    // Each branch adds a lawful line. Only their union closes the cycle.
    let ab = edit(
        &session,
        [
            KitOp::InsertItem { tare: 1, tags: 0 },
            KitOp::InsertItem { tare: 1, tags: 0 },
        ],
    )
    .items;
    let (a, b) = (ab[0], ab[1]);
    let joint = session.branches().create("joint").unwrap();
    session.branches().switch(joint).unwrap();
    edit(
        &session,
        [KitOp::RelateLine {
            from: a,
            to: b,
            quantity: 1,
        }],
    );
    session.branches().switch(MAIN).unwrap();
    edit(
        &session,
        [KitOp::RelateLine {
            from: b,
            to: a,
            quantity: 1,
        }],
    );
    let review = session
        .branches()
        .review(worth_query_host::ReviewTarget::Merge(joint))
        .unwrap();
    assert!(
        matches!(
            review.conflicts(),
            [worth_query_host::Conflict::Policy { .. }]
        ),
        "{:?}",
        review.conflicts()
    );
    assert!(session.branches().merge_branch(joint, None, None).is_err());
    assert_eq!(mass(&session, b), Reduced::Complete(Grams(2)));
}
