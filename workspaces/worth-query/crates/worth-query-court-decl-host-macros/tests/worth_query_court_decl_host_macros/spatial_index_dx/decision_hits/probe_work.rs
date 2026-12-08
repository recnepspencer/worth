//! Read work for a fixed one-row hit after a staged insertion.
use super::super::*;
use super::{arm, hits, survey};
use worth_query_decl::facade::application_program::ApplicationNoOutputGraph;
use worth_query_host::facade::application_entry::WorthQueryEditEnvelopeOutcome;

#[test]
fn a_staged_probe_grows_with_index_depth() {
    let sizes = [50_u64, 500, 5_000];
    let mut reads = Vec::new();
    for size in sizes {
        let studio = Studio3D::new(
            (1..=size)
                .map(|id| {
                    let coordinate = id as f64 * 3.0;
                    (id, [coordinate; 3], [coordinate + 1.0; 3])
                })
                .collect(),
        );
        let session = studio.session();
        let counted = session.with_work_ledger();
        let probe = || super::super::find([0.0; 3], [1.0; 3]);
        assert!(session.query(probe()).unwrap().is_empty());
        arm(probe());
        let (result, work) = counted.record(|session| {
            session
                .batch()
                .ordered()
                .run(1, |draft| {
                    draft.push_stage::<ApplicationNoOutputGraph, _>(super::super::add(
                        size + 1,
                        [0.0; 3],
                        [1.0; 3],
                        None,
                    ));
                    draft.push_stage::<ApplicationNoOutputGraph, _>(survey());
                    Ok::<(), std::convert::Infallible>(())
                })
                .unwrap()
                .unwrap()
        });
        assert!(
            matches!(result, WorthQueryEditEnvelopeOutcome::Committed(_)),
            "{result:?}"
        );
        assert_eq!(hits(), [size + 1]);
        reads.push(work.read_work().total());
    }
    eprintln!("Decision read work at {sizes:?} rows: {reads:?}");
    for (size, units) in sizes.into_iter().zip(&reads) {
        let ceiling = 1.15 * reads[0] as f64 * (size as f64).log2() / (sizes[0] as f64).log2();
        assert!(
            *units > 0 && *units as f64 <= ceiling,
            "read work {reads:?} at {sizes:?}"
        );
    }
}
