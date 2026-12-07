//! Memo reuse and component/derived reads across branch publication.
use super::derived_graph::CountRelated;
use super::program::{local, open_on, open_placed, OWNERS};
use super::readings::{Display, LiveEventTargets, OrbitOrder, Probe, Surroundings};
use super::touch_report::ReportTouches;
use super::{BodyHome, Edit, Verb, WorthQueryAdmissionClock};
use worth_query_host::facade::branches::{BranchName, MergeOutcome, PreviewOutcome};
use worth_query_host::facade::WorthQueryHomeCloseOptions;

#[test]
fn merged_signal_reading_follows_both_parent_edits_and_survives_reopen() {
    use super::{branch_signal_parity::BranchDag, program::BODY_IDS, schema::BodySchema};
    use worth_query_host::facade::{
        branches::{BranchReadingDelivery, BranchSignalRoot},
        primary_graph::ObservationPolicy,
    };

    let directory = crate::test_directory::TestDirectory::new("signal-merge");
    let clock = WorthQueryAdmissionClock::system();
    let root = BranchSignalRoot::<BodySchema, BranchDag>::new(BODY_IDS[0]);
    for path in [None, Some(directory.path())] {
        let home = open_on(path, &clock, &Probe::default(), false).unwrap();
        let session = home.local_session(local(OWNERS[0]), &clock).unwrap();
        let branches = session.branches();
        let main = session.branch();
        let name = BranchName::new("exp").unwrap();
        let at = branches.observe(main).unwrap().revision();
        let draft = branches.create_branch(main, &name, at).unwrap().branch();
        session
            .clone()
            .on_branch(draft)
            .run(Edit {
                body: BODY_IDS[0],
                verb: Verb::Resize(14),
            })
            .unwrap();
        session
            .run(Edit {
                body: BODY_IDS[1],
                verb: Verb::Resize(16),
            })
            .unwrap();
        let graph = branches.live_graph(&main).unwrap();
        let (mut watch, before) = graph
            .observe(ObservationPolicy::meaningful_change())
            .subscribe_reading_with_initial::<BranchDag>(&root)
            .unwrap();
        assert_eq!(*before, 13);
        let PreviewOutcome::Preview(plan) = branches.preview_merge(main, draft).unwrap() else {
            panic!("the two parents have disjoint edits");
        };
        assert!(matches!(
            branches.merge(main, draft, plan.review().unwrap()).unwrap(),
            MergeOutcome::Merged { .. }
        ));
        assert!(matches!(
            watch.next(super::PROMPTLY).unwrap(),
            Some(BranchReadingDelivery::Value(value)) if *value == 15
        ));
        drop((watch, graph, session));
        let home = if path.is_some() {
            home.close_with(WorthQueryHomeCloseOptions::DEFAULT)
                .unwrap();
            open_on(path, &clock, &Probe::default(), false).unwrap()
        } else {
            home
        };
        let session = home.local_session(local(OWNERS[0]), &clock).unwrap();
        assert_eq!(*session.read::<BranchDag>(&root, &()).unwrap(), 15);
    }
}

#[test]
fn merged_graph_reads_equal_a_fresh_graph_and_keep_unaffected_answers() {
    let path = std::path::PathBuf::from(env!("CARGO_TARGET_TMPDIR"))
        .join(format!("component-merge-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&path);
    for (directory, workers) in [(None, 1), (None, 4), (Some(path.as_path()), 1)] {
        let clock = WorthQueryAdmissionClock::system();
        let probe = Probe::default();
        let home = open_placed(directory, &clock, &probe, false, parallel(workers)).unwrap();
        {
            let session = home.local_session(local(OWNERS[0]), &clock).unwrap();
            let branches = session.branches();
            let main = session.branch();
            let cut = |name| {
                let at = branches.observe(main).unwrap().revision();
                branches
                    .create_branch(main, &BranchName::new(name).unwrap(), at)
                    .unwrap()
                    .branch()
            };
            session
                .run(Edit {
                    body: 3,
                    verb: Verb::Touch(4),
                })
                .unwrap();
            let side = cut("connect");
            session
                .run(Edit {
                    body: 1,
                    verb: Verb::Touch(2),
                })
                .unwrap();
            let incoming = session.clone().on_branch(side);
            assert_eq!(session.read::<OrbitOrder>(&1, &()).unwrap().len(), 2);
            assert_eq!(session.read::<OrbitOrder>(&3, &()).unwrap().len(), 2);
            session
                .run(Edit {
                    body: 1,
                    verb: Verb::SplitOrbit(2),
                })
                .unwrap();
            incoming
                .run(Edit {
                    body: 3,
                    verb: Verb::SplitOrbit(4),
                })
                .unwrap();
            incoming
                .run(Edit {
                    body: 2,
                    verb: Verb::Touch(3),
                })
                .unwrap();
            incoming
                .run(Edit {
                    body: 2,
                    verb: Verb::Touch(1),
                })
                .unwrap();
            incoming
                .run(Edit {
                    body: 1,
                    verb: Verb::RetireTouch(2),
                })
                .unwrap();
            incoming
                .run(Edit {
                    body: 3,
                    verb: Verb::StopTouching(4),
                })
                .unwrap();

            let kept = session.read::<Display>(&4, &0).unwrap();
            assert_eq!(*session.read::<Surroundings>(&1, &()).unwrap(), (1, 2));
            assert_eq!(
                session
                    .read::<LiveEventTargets>(&1, &())
                    .unwrap()
                    .as_slice(),
                [2]
            );
            let PreviewOutcome::Preview(plan) = branches.preview_merge(main, side).unwrap() else {
                panic!("divergent edits must produce a merge preview");
            };
            assert!(matches!(
                branches.merge(main, side, plan.review().unwrap()).unwrap(),
                MergeOutcome::Merged { .. }
            ));
            assert!(std::sync::Arc::ptr_eq(
                &kept,
                &session.read::<Display>(&4, &0).unwrap()
            ));
            assert_eq!(*session.read::<Surroundings>(&1, &()).unwrap(), (1, 3));
            assert_eq!(*session.read::<Surroundings>(&4, &()).unwrap(), (0, 1));
            assert_eq!(
                session
                    .read::<LiveEventTargets>(&1, &())
                    .unwrap()
                    .as_slice(),
                [1, 3]
            );

            assert_eq!(*session.run(CountRelated { body: 1 }).unwrap().result(), 2);

            let candidate = cut("forward");
            session
                .clone()
                .on_branch(candidate)
                .run(Edit {
                    body: 1,
                    verb: Verb::Resize(44),
                })
                .unwrap();
            assert_eq!(*session.read::<Display>(&1, &0).unwrap(), 20);
            let at = branches.observe(candidate).unwrap().revision();
            assert_eq!(branches.fast_forward(candidate, at).unwrap(), main);
            let serving = home.local_session(local(OWNERS[0]), &clock).unwrap();
            assert_eq!(*serving.read::<Display>(&1, &0).unwrap(), 54);
            assert_eq!(
                *serving.read::<Surroundings>(&1, &()).unwrap(),
                (1, 3),
                "serving component before close on {directory:?}"
            );
            assert_eq!(
                serving
                    .read::<LiveEventTargets>(&1, &())
                    .unwrap()
                    .as_slice(),
                [1, 3],
                "serving event projection before close on {directory:?}"
            );
            assert_eq!(*session.read::<Display>(&1, &0).unwrap(), 20);
        }
        let home = match directory {
            Some(path) => {
                home.close_with(WorthQueryHomeCloseOptions::DEFAULT)
                    .expect("close directory home after the fast-forward");
                open_placed(Some(path), &clock, &Probe::default(), false, parallel(2)).unwrap()
            }
            None => home,
        };
        let session = home.local_session(local(OWNERS[0]), &clock).unwrap();
        assert_eq!(*session.read::<Display>(&1, &0).unwrap(), 54);
        let fresh = open_on(None, &clock, &Probe::default(), false).unwrap();
        let reference = fresh.local_session(local(OWNERS[0]), &clock).unwrap();
        for (body, verb) in [
            (1, Verb::Touch(2)),
            (2, Verb::Touch(3)),
            (2, Verb::Touch(1)),
            (1, Verb::RetireTouch(2)),
            (1, Verb::Resize(44)),
            (1, Verb::SplitOrbit(2)),
            (3, Verb::SplitOrbit(4)),
        ] {
            reference.run(Edit { body, verb }).unwrap();
        }
        for body in [1, 4] {
            assert_eq!(
                session.read::<Surroundings>(&body, &()).unwrap(),
                reference.read::<Surroundings>(&body, &()).unwrap(),
                "component for {body} on {directory:?}"
            );
        }
        assert_eq!(
            session.read::<LiveEventTargets>(&1, &()).unwrap(),
            reference.read::<LiveEventTargets>(&1, &()).unwrap(),
            "event projection on {directory:?}"
        );
        for body in 1..=4 {
            let expected = reference.read::<OrbitOrder>(&body, &()).unwrap();
            assert_eq!(expected.as_slice(), [body]);
            assert_eq!(session.read::<OrbitOrder>(&body, &()).unwrap(), expected);
        }
        let count = *session.run(CountRelated { body: 1 }).unwrap().result();
        let expected = *reference.run(CountRelated { body: 1 }).unwrap().result();
        assert_eq!(expected, 2);
        assert_eq!(count.to_le_bytes(), expected.to_le_bytes());

        let report = |home: &BodyHome| {
            let session = home.local_session(local(OWNERS[0]), &clock).unwrap();
            let run = session.run(ReportTouches { body: 1 }).unwrap();
            run.result().clone()
        };
        let expected = report(&fresh);
        let mut parts: Vec<_> = expected.split_terminator(';').collect();
        parts.sort_unstable();
        assert_eq!(parts, ["1:44[2]", "2:10[1, 3]", "3:10[]"]);
        assert_eq!(report(&home), expected, "{workers} workers");
        drop(session);

        if let Some(path) = directory {
            home.close_with(WorthQueryHomeCloseOptions::DEFAULT)
                .expect("close reopened directory home");
            for workers in [1, 4] {
                let home = open_placed(
                    Some(path),
                    &clock,
                    &Probe::default(),
                    false,
                    parallel(workers),
                )
                .unwrap();
                assert_eq!(report(&home), expected, "{workers} reopened workers");
                home.close_with(WorthQueryHomeCloseOptions::DEFAULT)
                    .expect("close directory home after its report");
            }
        }
        fresh
            .close_with(WorthQueryHomeCloseOptions::DEFAULT)
            .unwrap();
    }
}

fn parallel(workers: usize) -> worth_execution::workers::ExecutionPlacement {
    worth_execution::workers::ExecutionPlacement::Parallel {
        max_workers: std::num::NonZeroUsize::new(workers).unwrap(),
    }
}
