//! Pinned-snapshot managed-index queries and summary folds (`Issue #610`).
//!
//! Verifies that `session.pin_snapshot()` serves both managed-index queries and
//! `snapshot.index::<I>().root_summary(..)` / `range_summary(..)` from the
//! snapshot's immutable committed basis after later commits advance branch head.
use super::fold_court::{expected, row};
use super::*;
use worth_query_host::facade::{
    application_entry::WorthQueryApplicationRequestQueryDenial,
    primary_graph::{WorthQueryManagedIndex, WorthQueryManagedIndexLifecycle},
    WorthQuerySessionReadBasis,
};

#[test]
fn typed_readiness_before_pinning_keeps_indexed_and_plain_reads_on_their_basis() {
    fn read_edges(basis: &impl WorthQuerySessionReadBasis<SpatialSchema>) -> (Vec<u64>, Vec<u64>) {
        let indexed = basis.query_indexed(find([0.0; 3], [1.0; 3])).unwrap();
        let plain = basis
            .query(ReadEdges {
                model: MODEL.into(),
            })
            .unwrap();
        (ids(&indexed), ids(&plain))
    }

    let clock = WorthQueryAdmissionClock::system();
    let home = open(
        vec![(1, [0.0; 3], [1.0; 3])],
        &Arc::new(ProviderState::default()),
        &clock,
    );
    let session = home.local_session(local_owner(), &clock).unwrap();
    let index: WorthQueryManagedIndex<SpatialSchema, EdgeBoxes> = session
        .ensure_managed_index_ready::<FindEdges>(MODEL.to_owned())
        .unwrap();
    assert_eq!(format!("{index:?}"), "WorthQueryManagedIndex { .. }");
    assert_eq!(index.lifecycle(), WorthQueryManagedIndexLifecycle::Ready);
    assert!(matches!(
        session.ensure_managed_index_ready::<FindEdges>("missing-model".to_owned()),
        Err(WorthQueryApplicationRequestQueryDenial::ScopeResolution(_)),
    ));

    let snapshot = session.pin_snapshot().unwrap();
    session.run(add(2, [0.0; 3], [1.0; 3], None)).unwrap();
    assert_eq!(read_edges(&session), (vec![1, 2], vec![1, 2]));
    assert_eq!(read_edges(&snapshot), (vec![1], vec![1]));
    assert_eq!(
        ids(&snapshot.query_indexed(find([0.0; 3], [1.0; 3])).unwrap()),
        [1]
    );
}

#[test]
fn pinned_snapshot_reads_historical_managed_index_and_summary_folds() {
    let studio = Studio3D::new((1..=12).map(row).collect());
    let session = studio.session();

    let expected_pinned_root = expected((1..=12).map(row), &[]);
    let expected_pinned_range = expected((3..=7).map(row), &[]);

    // Pin commit N before mutating edge 5 into a curved edge (universal box).
    let pinned = session.pin_snapshot().expect("pin committed snapshot");

    // Advance branch head to commit N+1 with a curved edge AND a new edge 99
    // inside [0, 1]^3 so both summary folds and spatial queries diverge from commit N.
    session
        .run(CurveEdge {
            id: 5,
            radius: Some(CanonicalF64::from_f64(3.0)),
        })
        .expect("curve edge 5 at head");
    session
        .run(add(99, [0.1, 0.1, 0.1], [0.9, 0.9, 0.9], None))
        .expect("add edge 99 at head");

    // Live head session sees the new universal summary and edge 99.
    let head_root = session
        .index::<EdgeBoxes>()
        .root_summary(survey::everywhere())
        .expect("head root summary")
        .into_summary();
    assert_ne!(head_root, expected_pinned_root);

    // Pinned snapshot still sees commit N for root_summary, range_summary, AND managed-index queries!
    let pinned_index = pinned.index::<EdgeBoxes>();
    let pinned_root = pinned_index
        .root_summary(survey::everywhere())
        .expect("pinned root summary")
        .into_summary();
    let pinned_range = pinned_index
        .range_summary(survey::everywhere(), 3..=7)
        .expect("pinned range summary")
        .into_summary();
    assert_eq!(pinned_root, expected_pinned_root);
    assert_eq!(pinned_range, expected_pinned_range);

    // Pinned managed-index spatial query over [0, 1]^3 must NOT see edge 99
    // added at head, whereas live head session.query sees edge 99.
    let probe = find([0.0, 0.0, 0.0], [1.0, 1.0, 1.0]);
    let pinned_hits: Vec<u64> = pinned
        .query(probe.clone())
        .expect("pinned managed-index query")
        .into_iter()
        .map(|edge| edge.id)
        .collect();
    let head_hits: Vec<u64> = session
        .query(probe)
        .expect("head managed-index query")
        .into_iter()
        .map(|edge| edge.id)
        .collect();
    assert!(
        !pinned_hits.contains(&99),
        "pinned basis leaked head edit: {pinned_hits:?}"
    );
    assert!(
        head_hits.contains(&99),
        "head basis should include new edge 99: {head_hits:?}"
    );
}
