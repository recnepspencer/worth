//! Consumer journeys through the installed declarations, commit graph and memo writer.
use crate::suite::fixture::{budget, clock, config, grant, principal, HOME, OWNER, VIEWER};
use std::sync::{
    atomic::{AtomicUsize, Ordering},
    Arc,
};
use worth_query_decl::{
    worth_program, BranchAuthorization, EntityRef, FoldLaw, RebacPolicy, Reduced, ScopeKey,
    WorthAction, WorthBinaryValue, WorthFold, WorthSchema, WorthSummary,
};
use worth_query_host::{
    Acted, BackupArchive, BackupRequest, CancellationSource, ConflictKind, CursorKey,
    DirectoryMode, Draft, Error, Frame, GrantTarget, Home, HomeBuilder, HomeConfig, HomeId,
    PinnedSnapshot, RamDisk, RamMedia, RecoveryLimits, Run, Session, Work, MAIN,
};
use worth_value::GraphBreach;

#[derive(WorthSchema)]
#[worth(entity = "kits.item")]
pub struct Item {
    pub tare: u64,
    pub note: u64,
    #[worth(sensitive)]
    pub tags: u32,
}

#[derive(WorthSchema)]
#[worth(relation="kits.line",from=Item,to=Item,acyclic,identifiable,cross_context)]
pub struct Line {
    pub quantity: u64,
}

#[derive(WorthAction)]
#[worth(action = "kits.edit", writes(Item, Line))]
pub struct Edit {}

#[derive(Clone, Copy, Debug, Eq, PartialEq, WorthBinaryValue)]
#[worth(namespace = "kits.grams")]
pub struct Grams(pub(super) u64);
impl WorthSummary for Grams {
    const MAX_WIRE_BYTES: usize = 8;
    fn empty() -> Self {
        Self(0)
    }
    fn combine(&self, r: &Self) -> Self {
        Self(self.0.saturating_add(r.0))
    }
    fn samples() -> Vec<Self> {
        vec![Self(0), Self(1), Self(u64::MAX)]
    }
}

#[derive(WorthFold)]
#[worth(fold="kits.mass",along=Line,node(Item::TARE),edge(Line::QUANTITY),summary=Grams)]
pub struct Mass;
impl FoldLaw for Mass {
    fn node(n: MassNode) -> Grams {
        Grams(n.tare)
    }
    fn edge(line: MassEdge, c: &Grams) -> Grams {
        Grams(line.quantity.saturating_mul(c.0))
    }
}
#[derive(WorthFold)]
#[worth(fold="kits.shipping",along=Line,node(Item::TARE),edge(Line::QUANTITY),summary=Grams,withheld_targets="incomplete weights cannot be booked")]
pub struct Shipping;
impl FoldLaw for Shipping {
    fn node(n: ShippingNode) -> Grams {
        Grams(n.tare)
    }
    fn edge(line: ShippingEdge, c: &Grams) -> Grams {
        Grams(line.quantity.saturating_mul(c.0))
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, WorthBinaryValue)]
#[worth(namespace = "kits.word")]
pub struct Word {
    own: u32,
    inherited: u32,
}
impl WorthSummary for Word {
    const MAX_WIRE_BYTES: usize = 8;
    fn empty() -> Self {
        Self {
            own: 0,
            inherited: 0,
        }
    }
    fn combine(&self, r: &Self) -> Self {
        Self {
            own: self.own | r.own,
            inherited: self.inherited | r.inherited,
        }
    }
    fn samples() -> Vec<Self> {
        vec![
            Self::empty(),
            Self {
                own: 1,
                inherited: 2,
            },
            Self {
                own: u32::MAX,
                inherited: 0,
            },
        ]
    }
}

#[derive(WorthFold)]
#[worth(fold="kits.policy",along=Line,node(Item::TAGS),summary=Word,releases="carriers need the hazard flags of sealed components")]
pub struct Policy;
impl FoldLaw for Policy {
    fn node(n: PolicyNode) -> Word {
        Word {
            own: n.tags,
            inherited: 0,
        }
    }
    fn edge(_: PolicyEdge, c: &Word) -> Word {
        Word {
            own: 0,
            inherited: c.own | c.inherited,
        }
    }
}

/// Reads a sensitive field on the reader's own rights.
#[derive(WorthFold)]
#[worth(fold="kits.flags",along=Line,node(Item::TAGS),summary=Word)]
pub struct Flags;
impl FoldLaw for Flags {
    fn node(n: FlagsNode) -> Word {
        Word {
            own: n.tags,
            inherited: 0,
        }
    }
}

worth_program! {
    pub struct Kits;
    name:"kits.world",entities:[Item],relations:[Line],actions:[Edit],folds:[Mass,Shipping,Flags,Policy],
    authorization:BranchAuthorization::all_from(RebacPolicy::new()),
}
fn item(tare: u64, tags: u32) -> Item {
    Item {
        tare,
        note: 0,
        tags,
    }
}
fn builder(disk: &RamDisk) -> HomeBuilder<Kits> {
    Home::<Kits>::builder(RamMedia::new(disk), config()).fold::<Policy>()
}
fn edit<T>(s: &Session<Kits>, f: impl FnMut(&mut Draft<'_, Kits, Edit>) -> Result<T, Error>) -> T {
    s.act::<Edit, _>(Run::Fresh, s.principal(), None, f)
        .and_then(Acted::executed)
        .unwrap()
        .0
}
fn mass(s: &Session<Kits>, root: EntityRef<Item>) -> Reduced<Grams> {
    let pin = s.pin().unwrap();
    run(&pin, |w| pin.folded::<Mass>(w, root))
}
fn run<T>(pin: &PinnedSnapshot<Kits>, read: impl FnOnce(&Work) -> Result<T, Error>) -> T {
    pin.compute_job(budget(100000, 10000000), CancellationSource::new().token())
        .unwrap()
        .run(|job| read(job.work()))
        .unwrap()
        .0
}

#[test]
fn deep_diamond_defers_publication_until_all_work_succeeds_and_reuses_cold_answers() {
    let disk = RamDisk::new();
    let (who, root, leaf) = {
        let home = builder(&disk).open().unwrap().0;
        let who = principal(&home, "builder", OWNER);
        let session = home.session(who).unwrap();
        let (root, leaf) = edit(&session, |d| {
            let root = d.insert(item(0, 0))?;
            let mut head = root;
            for _ in 0..60 {
                let child = d.insert(item(0, 0))?;
                d.relate_identified(head, child, Line { quantity: 1 })?;
                head = child;
            }
            let left = d.insert(item(0, 0))?;
            let right = d.insert(item(0, 0))?;
            let leaf = d.insert(item(1, 4))?;
            for (a, b, quantity) in [
                (head, left, 2),
                (head, right, 3),
                (left, leaf, 5),
                (right, leaf, 7),
            ] {
                d.relate_identified(a, b, Line { quantity })?;
            }
            Ok((root, leaf))
        });
        let pin = session.pin().unwrap();
        let writer = home.memo_writer();
        let stop = CancellationSource::new();
        let job = pin
            .compute_job(budget(191, 10000000), stop.token())
            .unwrap();
        let error = job
            .run(|j| writer.fold_persisted::<Mass>(&pin, j.work(), root))
            .unwrap_err();
        assert_eq!(
            error.interruption(),
            Some(worth_query_host::Stop::Execution(
                worth_query_host::ExecutionStop::BudgetExceeded
            ))
        );
        assert_eq!(home.memo_stats().unwrap().resident, 0);
        stop.cancel();
        assert_eq!(
            job.run(|j| writer.fold_persisted::<Mass>(&pin, j.work(), root))
                .unwrap_err()
                .interruption(),
            Some(worth_query_host::Stop::Execution(
                worth_query_host::ExecutionStop::Cancelled
            ))
        );
        assert_eq!(home.memo_stats().unwrap().resident, 0);
        let before = home.memo_stats().unwrap();
        assert_eq!(
            run(&pin, |w| writer.fold_persisted::<Mass>(&pin, w, root)),
            Reduced::Complete(Grams(31))
        );
        assert_eq!(home.memo_stats().unwrap().misses - before.misses, 64);
        assert_eq!(
            pin.released::<Policy>(root).unwrap(),
            Some(Word {
                own: 0,
                inherited: 4
            })
        );
        drop((job, pin, session));
        // Saves reach the disk by the close. A crash before it only recomputes.
        home.close().unwrap();
        (who, root, leaf)
    };
    disk.crash();
    let home = builder(&disk).open().unwrap().0;
    let session = home.session(who).unwrap();
    let pin = session.pin().unwrap();
    let mut answers = vec![31];
    let mut refold = || {
        let Reduced::Complete(Grams(total)) = mass(&session, root) else {
            panic!()
        };
        answers.push(total);
    };
    refold();
    assert_eq!(home.memo_stats().unwrap().misses, 0);
    assert_eq!(home.memo_stats().unwrap().hits, 64);
    assert_eq!(pin.released::<Policy>(root).unwrap().unwrap().inherited, 4);
    edit(&session, |d| d.set(leaf, Item::NOTE, 9));
    let next = session.pin().unwrap();
    assert_eq!(
        run(&next, |w| next.folded::<Mass>(w, root)),
        Reduced::Complete(Grams(31))
    );
    assert_eq!(home.memo_stats().unwrap().misses, 0);
    edit(&session, |d| d.set(leaf, Item::TARE, 2));
    refold();
    assert_eq!(home.memo_stats().unwrap().misses, 64);
    edit(&session, |d| d.set(leaf, Item::TARE, 0));
    refold();
    let model = include_str!("../../../../../proofs/lean/relational/RelationFold.lean");
    assert!(
        model.contains(&format!("def fold_vector : List Nat := {answers:?}")),
        "{answers:?}"
    );
}

#[test]
fn hidden_targets_only_change_declared_answers_and_public_wakes() {
    let home = builder(&RamDisk::new()).open().unwrap().0;
    let editor = home.session(principal(&home, "editor", OWNER)).unwrap();
    let reader = home.session(principal(&home, "customer", VIEWER)).unwrap();
    let private = ScopeKey::named("private");
    grant(
        &home,
        ("supplier", editor.principal()),
        OWNER,
        GrantTarget::Scope(private),
    );
    let root = edit(&editor, |d| d.insert(item(7, 0)));
    let mut watch = reader.live_released::<Policy>(root).unwrap();
    let wakes = Arc::new(AtomicUsize::new(0));
    let counter = wakes.clone();
    watch
        .notifications()
        .on_dirty(move || {
            counter.fetch_add(1, Ordering::Relaxed);
        })
        .unwrap();
    let mut shipping = reader.live_fold::<Shipping>(root).unwrap();
    let p = reader.pin().unwrap();
    assert_eq!(
        run(&p, |w| watch.poll(w)),
        Frame::Reset(Some(Word::empty()))
    );
    assert_eq!(
        run(&p, |w| shipping.poll(w)),
        Frame::Reset(Reduced::Complete(Grams(7)))
    );
    for count in [1, 2] {
        let hidden = edit(&editor, |d| {
            let mut last = root;
            for _ in 0..count {
                last = d.in_scope(private).insert(item(91, 8))?;
                d.in_scope(ScopeKey::DEFAULT).relate_identified(
                    root,
                    last,
                    Line { quantity: 1 },
                )?;
            }
            Ok(last)
        });
        let pin = reader.pin().unwrap();
        assert_eq!(pin.released::<Policy>(hidden).unwrap(), None);
        assert_eq!(
            run(&pin, |w| pin.folded::<Mass>(w, root)),
            Reduced::Complete(Grams(7))
        );
        assert_eq!(
            run(&pin, |w| pin.folded::<Shipping>(w, root)),
            Reduced::Undisclosed
        );
        let expected = Word {
            own: 0,
            inherited: 8,
        };
        assert_eq!(pin.released::<Policy>(root).unwrap(), Some(expected));
        assert_eq!(
            run(&pin, |w| watch.poll(w)),
            if count == 1 {
                Frame::Delta(Some(expected))
            } else {
                Frame::Quiet
            }
        );
        assert_eq!(
            run(&pin, |w| shipping.poll(w)),
            if count == 1 {
                Frame::Delta(Reduced::Undisclosed)
            } else {
                Frame::Quiet
            }
        );
        assert_eq!(wakes.load(Ordering::Relaxed), 1);
    }
}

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
        let roots = edit(&session, |d| {
            let mut roots = Vec::new();
            for bits in [u32::MAX, u32::MAX, u32::MAX, u32::MAX, 1] {
                let root = d.insert(item(1, 0))?;
                let child = d.insert(item(2, bits))?;
                d.relate_identified(root, child, Line { quantity: 3 })?;
                roots.push(root);
            }
            Ok(roots)
        });
        let pin = session.pin().unwrap();
        for &root in &roots {
            assert_eq!(
                run(&pin, |w| home
                    .memo_writer()
                    .fold_persisted::<Mass>(&pin, w, root)),
                Reduced::Complete(Grams(7))
            );
        }
        let receipt = home.storage().backup(&mut archive, request).unwrap();
        let verified = archive.verify(receipt.id, limits).unwrap();
        assert_eq!(verified.inspect(&release, limits).unwrap().cut, receipt.cut);
        let later = clock();
        later.advance(std::time::Duration::from_secs(30)).unwrap();
        let config = HomeConfig::new(HomeId::from_bytes([5; 16]), later, CursorKey::new([9; 32]));
        let (child, report) = Home::<Kits>::directory(
            path.with_extension("child"),
            DirectoryMode::CreateOnly,
            config,
        )
        .fold::<Policy>()
        .recovery_source(HOME, request.deployment)
        .restore_isolated(verified)
        .unwrap();
        let restored = child.inspect(owner).unwrap();
        assert_eq!(restored.commit(), report.prefix.main_head);
        let mut tags = 0;
        for root in roots {
            let word = restored.released::<Policy>(root).unwrap().unwrap();
            assert_eq!(
                worth_query_decl::encode_column(&word)
                    .unwrap()
                    .as_bytes()
                    .len()
                    - 8,
                8
            );
            tags += word.inherited.count_ones();
            assert_eq!(
                run(&restored, |w| restored.folded::<Mass>(w, root)),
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
        let root = edit(&editor, |d| {
            let root = d.insert(item(7, 0))?;
            let part = d.insert(item(2, 0))?;
            d.relate_identified(root, part, Line { quantity: 3 })?;
            Ok(root)
        });
        let mut shipping = reader.live_fold::<Shipping>(root).unwrap();
        let before = reader.pin().unwrap();
        assert_eq!(
            run(&before, |w| shipping.poll(w)),
            Frame::Reset(Reduced::Complete(Grams(13)))
        );
        edit(&editor, |d| {
            for _ in 0..count {
                // Untagged, so the released policy announces nothing either.
                let part = d.in_scope(part).insert(item(91, 0))?;
                d.in_scope(line)
                    .relate_identified(root, part, Line { quantity: 1 })?;
            }
            Ok(())
        });
        let pin = reader.pin().unwrap();
        let stop = CancellationSource::new();
        let job = pin
            .compute_job(budget(100000, 10000000), stop.token())
            .unwrap();
        let (answer, ledger) = job.run(|j| pin.folded::<Mass>(j.work(), root)).unwrap();
        assert_eq!(answer, Reduced::Complete(Grams(13)));
        // Two nodes, one line and two evaluations, whatever is hidden.
        assert_eq!(ledger.work_units(), 5);
        let (withheld, spent) = job.run(|j| pin.folded::<Shipping>(j.work(), root)).unwrap();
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
            run(&pin, |w| shipping.poll(w)),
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
    let root = edit(&editor, |d| {
        let root = d.insert(item(1, 1))?;
        let part = d.insert(item(1, 2))?;
        d.relate_identified(root, part, Line { quantity: 1 })?;
        Ok(root)
    });
    let seen = |s: &Session<Kits>| {
        let pin = s.pin().unwrap();
        run(&pin, |w| pin.folded::<Flags>(w, root))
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
    let (root, mid, left, right, spare) = edit(&session, |d| {
        let root = d.insert(item(0, 0))?;
        let mid = d.insert(item(0, 0))?;
        let bolt = d.insert(item(1, 0))?;
        let nut = d.insert(item(1, 0))?;
        let spare = d.insert(item(10, 0))?;
        d.relate_identified(root, mid, Line { quantity: 1 })?;
        let left = d.relate_identified(mid, bolt, Line { quantity: 2 })?;
        let right = d.relate_identified(mid, nut, Line { quantity: 3 })?;
        Ok((root, mid, left, right, spare))
    });
    let mut watch = session.live_fold::<Mass>(root).unwrap();
    let mut poll = || {
        let pin = session.pin().unwrap();
        run(&pin, |w| watch.poll(w))
    };
    assert_eq!(poll(), Frame::Reset(Reduced::Complete(Grams(5))));
    let before = home.memo_stats().unwrap().misses;
    edit(&session, |d| {
        d.set_payload(left, Line::QUANTITY, 3)?;
        d.set_payload(right, Line::QUANTITY, 2)
    });
    assert_eq!(poll(), Frame::Quiet);
    assert_eq!(home.memo_stats().unwrap().misses - before, 1);
    edit(&session, |d| d.rewire(left, mid, spare));
    assert_eq!(poll(), Frame::Delta(Reduced::Complete(Grams(32))));
    // A stop is no answer, so the movement stays owed.
    edit(&session, |d| d.set(spare, Item::TARE, 20));
    let pin = session.pin().unwrap();
    let stop = CancellationSource::new();
    let job = pin.compute_job(budget(3, 10000000), stop.token()).unwrap();
    let error = job.run(|j| watch.poll(j.work())).unwrap_err();
    assert_eq!(
        error.interruption(),
        Some(worth_query_host::Stop::Execution(
            worth_query_host::ExecutionStop::BudgetExceeded
        ))
    );
    assert_eq!(
        run(&pin, |w| watch.poll(w)),
        Frame::Delta(Reduced::Complete(Grams(62)))
    );
}

#[test]
fn merged_branches_refold_to_the_cold_answer_and_refuse_a_joint_cycle() {
    let home = builder(&RamDisk::new()).open().unwrap().0;
    let session = home.session(principal(&home, "builder", OWNER)).unwrap();
    let (root, part, line, spare) = edit(&session, |d| {
        let root = d.insert(item(0, 0))?;
        let part = d.insert(item(5, 1))?;
        let spare = d.insert(item(1, 4))?;
        let line = d.relate_identified(root, part, Line { quantity: 2 })?;
        Ok((root, part, line, spare))
    });
    let side = session.branches().create("side").unwrap();
    session.branches().switch(side).unwrap();
    edit(&session, |d| {
        d.set_payload(line, Line::QUANTITY, 3)?;
        d.relate_identified(part, spare, Line { quantity: 1 })
    });
    session.branches().switch(MAIN).unwrap();
    edit(&session, |d| d.set(part, Item::TARE, 7));
    assert_eq!(mass(&session, root), Reduced::Complete(Grams(14)));
    let review = session.branches().review(side).unwrap();
    assert!(review.conflicts().is_empty(), "{review:?}");
    session
        .branches()
        .merge_branch(side, Some(review.digest()), None)
        .unwrap();
    assert_eq!(mass(&session, root), Reduced::Complete(Grams(24)));
    assert_eq!(
        session.pin().unwrap().released::<Policy>(root).unwrap(),
        Some(Word {
            own: 0,
            inherited: 5
        })
    );

    let other = session.branches().create("other").unwrap();
    session.branches().switch(other).unwrap();
    let extra = edit(&session, |d| {
        let extra = d.insert(item(1, 0))?;
        d.relate_identified(extra, root, Line { quantity: 1 })?;
        Ok(extra)
    });
    session.branches().switch(MAIN).unwrap();
    let head = session.pin().unwrap().commit();
    let cycle = session
        .act::<Edit, _>(Run::Fresh, session.principal(), None, |d| {
            d.relate_identified(spare, root, Line { quantity: 1 })
        })
        .and_then(Acted::executed);
    let Err(Error::Relational(refused)) = cycle else {
        panic!("{:?}", cycle.err())
    };
    // The law refuses the new line before any released fold settles.
    assert_eq!(
        *refused,
        worth_relational::Error::Law {
            law: GraphBreach::Acyclicity,
            entity: spare.id()
        }
    );
    assert_eq!(session.pin().unwrap().commit(), head);
    assert_eq!(
        session.pin().unwrap().released::<Policy>(extra).unwrap(),
        None
    );

    // Each branch adds a lawful line. Only their union closes the cycle.
    let (a, b) = edit(&session, |d| {
        Ok((d.insert(item(1, 0))?, d.insert(item(1, 0))?))
    });
    let joint = session.branches().create("joint").unwrap();
    session.branches().switch(joint).unwrap();
    edit(&session, |d| {
        d.relate_identified(a, b, Line { quantity: 1 })
    });
    session.branches().switch(MAIN).unwrap();
    edit(&session, |d| {
        d.relate_identified(b, a, Line { quantity: 1 })
    });
    let review = session.branches().review(joint).unwrap();
    let kinds: Vec<_> = review.conflicts().iter().map(|c| c.kind()).collect();
    assert_eq!(kinds, [ConflictKind::Law]);
    assert!(session.branches().merge_branch(joint, None, None).is_err());
    assert_eq!(mass(&session, b), Reduced::Complete(Grams(2)));
}
