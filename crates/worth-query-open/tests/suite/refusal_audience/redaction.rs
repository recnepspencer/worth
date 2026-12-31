use super::*;

/// Two walls fail one beam, and the hidden one may settle first or last.
#[test]
fn a_hidden_pair_never_answers_for_the_one_its_reader_sees() {
    for hidden_first in [true, false] {
        let mut walls = [(Standing::hidden(), 5000), (Standing::sound(), 6000)];
        if !hidden_first {
            walls.reverse();
        }
        let [first, second] = walls.map(|(standing, cracks)| Standing { cracks, ..standing });
        let site = site(&RamDisk::new(), first);
        let another = act(
            &site.foreman,
            InsertWall {
                scope: second.scope,
                bay: 2,
                cracks: second.cracks,
                report: note(0),
                quote: 7,
            },
        );
        assert_ne!(another.unwrap(), site.wall);
        let told = site.bear(&site.session("clerk", CLERK)).unwrap_err();
        assert!(
            matches!(
                worth_query_runtime::error_inner(&told),
                worth_query_runtime::ErrorInner::ProducerDefect {
                    defect: ProducerDefect::RefusalTooLarge { bytes: 6000.. },
                    ..
                }
            ),
            "{told:?}"
        );
    }
}

/// Neither branch holds the pair that landing one on the other makes.
#[test]
fn a_merge_preview_is_told_nothing_of_a_pair_with_a_hidden_end() {
    let reviewed = [0, 5000].map(|cracks| {
        let standing = Standing {
            cracks,
            ..Standing::hidden()
        };
        let site = site(&RamDisk::new(), standing);
        let clerk = site.session("clerk", &[CLERK, &[Ability::Merge]].concat());
        let branches = site.foreman.branches();
        let source = branches.create("moved").unwrap();
        branches.switch(source).unwrap();
        act(
            &site.foreman,
            SetBeamBay {
                beam: site.beam,
                bay: 3,
            },
        )
        .unwrap();
        branches.switch(worth_query_host::MAIN).unwrap();
        act(
            &site.foreman,
            SetWallBay {
                wall: site.wall,
                bay: 3,
            },
        )
        .unwrap();
        let seen = branches
            .review(worth_query_host::ReviewTarget::Merge(source))
            .map(|review| review.conflicts().len());
        match cracks {
            0 => assert_eq!(seen.unwrap(), 0),
            _ => assert!(
                matches!(seen, Err(ref e) if e.code() == "HOST_PRODUCER_DEFECT"),
                "{seen:?}"
            ),
        }
        let review = clerk
            .branches()
            .review(worth_query_host::ReviewTarget::Merge(source))
            .unwrap();
        format!("{:?}", review.conflicts())
    });
    assert_eq!(reviewed[0], reviewed[1]);
}

/// The price fails after the pair is decided. Its reader must see both ends
/// and the price.
#[test]
fn a_failed_price_is_told_only_to_a_reader_of_both_ends_and_the_price() {
    let failed = |standing: Standing| Standing {
        quote: UNQUOTABLE,
        ..standing
    };
    let hidden = site(&RamDisk::new(), failed(Standing::hidden()));
    let open = site(&RamDisk::new(), failed(Standing::sound()));
    let cracked = Standing {
        cracks: 5000,
        ..Standing::hidden()
    };
    let cracked = site(&RamDisk::new(), cracked);
    // Neither end's reader can tell which stage of a hidden pair failed.
    let of_beam = hidden.told(&hidden.session("buyer", BUYER));
    assert_eq!(of_beam, cracked.told(&cracked.session("buyer", BUYER)));
    open.told(&open.session("clerk", CLERK));
    for site in [&hidden, &open] {
        assert_eq!(site.defect(), ProducerDefect::LocalStopEscaped);
    }
    let told = open.bear(&open.session("buyer", BUYER)).unwrap_err();
    assert!(
        matches!(
            worth_query_runtime::error_inner(&told),
            worth_query_runtime::ErrorInner::ProducerDefect {
                defect: ProducerDefect::LocalStopEscaped,
                ..
            }
        ),
        "{told:?}"
    );
}

/// The wall's report is kept outside its row and rots there.
#[test]
fn a_pair_with_a_hidden_end_never_says_that_storage_failed() {
    let report = "seen only by those who see the wall ".repeat(1000);
    let refused = [Standing::hidden(), Standing::sound()].map(|standing| {
        let disk = RamDisk::new();
        let standing = Standing {
            report: report.clone(),
            ..standing
        };
        let site = site(&disk, standing);
        let clerk = site.session("clerk", CLERK).principal();
        let (beam, foreman) = (site.beam, site.foreman.principal());
        worth_query_ops::OpsHome::new(&site.home)
            .checkpoint()
            .unwrap();
        drop(site);
        rot(&disk, report.as_bytes());
        let home = open(&disk);
        [clerk, foreman].map(|who| {
            let session = home.session(who).unwrap();
            act(&session, SetBeamBay { beam, bay: 2 }).unwrap_err()
        })
    });
    let [[hidden, foreman], [shown, _]] = refused;
    assert!(
        matches!(hidden, ref e if e.code() == "HOST_RELEASE_UNAVAILABLE"),
        "{hidden:?}"
    );
    // A reader of both ends is told which chunk is damaged.
    for told in [foreman, shown] {
        assert!(format!("{told:?}").contains("CorruptBlob"), "{told:?}");
    }
}

#[test]
fn an_oversized_refusal_is_a_defect_of_the_output_its_reader_sees() {
    let site = site(&RamDisk::new(), Standing::sound());
    let clerk = site.session("clerk", CLERK);
    let knot = |knots| {
        act(
            &clerk,
            SetBeamKnots {
                beam: site.beam,
                knots,
            },
        )
        .unwrap_err()
    };
    let refused = knot(4000);
    let evidence = Unsurveyed::Knotted { note: note(4000) };
    assert_eq!(
        refused
            .producer_refusal_checked::<Survey>()
            .expect("producer refused")
            .unwrap(),
        evidence
    );
    let framed = |length| {
        let refused = knot(length);
        let worth_query_runtime::ErrorInner::ProducerDefect {
            producer: "quarry.survey",
            subject,
            defect: ProducerDefect::RefusalTooLarge { bytes },
        } = worth_query_runtime::error_into_inner(refused.clone())
        else {
            panic!("{refused:?}")
        };
        assert_eq!(subject, site.beam.id());
        bytes
    };
    let bytes = framed(5000);
    assert!(bytes > 5000);
    assert_eq!(framed(5001), bytes + 1);
}
