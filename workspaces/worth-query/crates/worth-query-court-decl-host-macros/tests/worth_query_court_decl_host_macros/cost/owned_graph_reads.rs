//! Read work across unrelated owned graphs, measured through an owned session.
use crate::fresh_relation_dx::{
    actions::EditAndDerive,
    close,
    producer::{Initial, Ordinary},
    program::{self, Home, NodeGraph},
    readings::{GraphPopulation, NodeScore},
    schema::{ReadGraph, EDIT_OUTPUT_NOTE},
    settle,
};
use worth_query_host::facade::{
    admission::authenticated_principal::WorthQueryAdmissionClock,
    application_entry::WorthQueryEditEnvelopeOutcome, ReadWork,
};

#[test]
fn unrelated_owned_graphs_keep_keyed_commit_and_pinned_reads_bounded_in_memory() {
    assert_read_work(None);
}

#[test]
fn unrelated_owned_graphs_keep_keyed_commit_and_pinned_reads_bounded_on_directory() {
    let directory = crate::test_directory::TestDirectory::new("owned-graph-read-work");
    assert_read_work(Some(directory.path()));
}

fn assert_read_work(path: Option<&std::path::Path>) {
    const SIZES: [u64; 3] = [2, 20, 200];
    let counts = SIZES.map(|size| {
        let config_dir = path.map(|path| path.join(size.to_string()));
        let work = measure(size, config_dir.as_deref());
        eprintln!("{size} graphs: {work:#?}");
        work
    });

    let baseline = &counts[0];
    for current in &counts {
        for (first, observed) in [
            (baseline.commit, current.commit),
            (baseline.keyed_read, current.keyed_read),
            (baseline.keyed_query, current.keyed_query),
        ] {
            assert!(first.total() > 0 && observed.total() > 0);
            assert!(
                observed.total() * 10 <= first.total() * 11,
                "{observed:?} vs {first:?}"
            );
        }
    }
    let [small, medium, large] = counts.map(|work| work.scan);
    for (small, medium, large) in [
        (small.total(), medium.total(), large.total()),
        (
            small.index_entries,
            medium.index_entries,
            large.index_entries,
        ),
    ] {
        // The read has fixed admission work. The second interval adds ten
        // times as many graphs as the first, so compare the increments.
        assert!(
            small < medium && medium < large,
            "scan visits {small}, {medium}, {large}"
        );
        assert!((8 * (medium - small)..=12 * (medium - small)).contains(&(large - medium)));
    }
}

#[derive(Debug)]
struct Work {
    commit: ReadWork,
    keyed_read: ReadWork,
    keyed_query: ReadWork,
    scan: ReadWork,
}

fn measure(size: u64, directory: Option<&std::path::Path>) -> Work {
    let clock = WorthQueryAdmissionClock::system();
    let config = program::config_with_graphs(&clock, size);
    let home = match directory {
        Some(path) => Home::open_directory(path, config),
        None => Home::open_memory(config),
    }
    .unwrap();
    let session = home.local_session(program::local_owner(), &clock).unwrap();
    settle(&home, &session);
    let owned = session.into_owned();
    let work = owned
        .with_session(|session| {
            let counted = session.with_work_ledger();
            let (outcome, commit) = counted.record(|session| {
                session
                    .batch()
                    .ordered()
                    .run(53_u64, |draft| {
                        draft.push_stage::<NodeGraph, _>(EditAndDerive {
                            graph: 1,
                            left: true,
                            value: EDIT_OUTPUT_NOTE,
                        });
                        Ok::<(), std::convert::Infallible>(())
                    })
                    .unwrap()
                    .unwrap()
            });
            assert!(matches!(
                outcome,
                WorthQueryEditEnvelopeOutcome::Committed(_)
            ));
            assert_eq!(commit.producer_evals::<Ordinary>(), 1);
            assert_eq!(commit.producer_evals::<Initial>(), 0);

            let (score, keyed_read) = counted.record(|session| {
                session
                    .snapshot(|pin| pin.read::<NodeScore>(&1, &()).unwrap())
                    .unwrap()
            });
            assert_eq!(*score, 10);
            assert_eq!(keyed_read.reading_computes::<NodeScore>(), 1);
            assert!(keyed_read.read_work().record_probes > 0);
            assert!(keyed_read.read_work().index_entries > 0);

            let (rows, keyed_query) = counted.record(|session| {
                session
                    .snapshot(|pin| pin.query(ReadGraph { graph: 1 }).unwrap())
                    .unwrap()
            });
            assert_eq!(rows.len(), 1);
            assert_eq!(rows[0].left, EDIT_OUTPUT_NOTE);

            let (population, scan) = counted.record(|session| {
                session
                    .snapshot(|pin| pin.read::<GraphPopulation>(&1, &()).unwrap())
                    .unwrap()
            });
            assert_eq!(*population, (size as usize, EDIT_OUTPUT_NOTE));
            assert_eq!(scan.reading_computes::<GraphPopulation>(), 1);
            Work {
                commit: commit.read_work(),
                keyed_read: keyed_read.read_work(),
                keyed_query: keyed_query.read_work(),
                scan: scan.read_work(),
            }
        })
        .unwrap();
    drop(owned);
    close(home);
    work
}
