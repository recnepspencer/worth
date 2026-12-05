use crate::spatial_index_dx::indexed_scope::unchanged_neighbor_work;

#[test]
fn indexed_neighbors_are_admitted_without_scanning_nonmatching_rows() {
    let sizes = [10, 50, 500];
    // Both commits stamp the model. Only one queries the unchanged Source.
    let baseline = sizes.map(|size| unchanged_neighbor_work(size, false));
    let with_query = sizes.map(|size| unchanged_neighbor_work(size, true));
    let query_work =
        std::array::from_fn::<_, 3, _>(|i| with_query[i].checked_sub(baseline[i]).unwrap());
    eprintln!("Invariant work at {sizes:?} nonmatching rows: baseline {baseline:?}, with query {with_query:?}, query work {query_work:?}");
    assert!(query_work[0] > 0);
    // The query pays for the provider's tree depth and coverage checks. A
    // fiftyfold increase in nonmatches must stay far below linear growth.
    assert!(query_work[1] < 5 * query_work[0] && query_work[2] < 5 * query_work[0]);
}
