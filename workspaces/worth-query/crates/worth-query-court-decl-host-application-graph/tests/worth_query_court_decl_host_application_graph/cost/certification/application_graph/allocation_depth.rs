//! One ordinary publication with a fixed edit and an increasing retained history.
use super::cell_history::peak;
use super::history_retirement::{commit, read_at_commit, read_retention, retained_history};
use worth_query_testkit_document_retention::facade::document_retention_model::host::publish_on_first_program_for_workflow_scale;

fn at_depth(depth: u64) -> peak::RequestedObjects {
    let host = publish_on_first_program_for_workflow_scale();
    let runtime = host.runtime();
    let branch = host.current_world();
    let retained: Vec<_> = (1..=depth)
        .map(|step| commit(&host, branch, 4 + step % 2, 0x9183_0000 + step))
        .collect();
    assert!(retained_history(runtime, branch).0 >= retained.len());
    let (_, allocation) = peak::measure(|| commit(&host, branch, 6, 0x9183_1000));
    assert_eq!(read_retention(runtime, branch), 6);
    assert_eq!(read_at_commit(runtime, branch, &retained[0]), 5);
    allocation
}

#[test]
fn recording_allocates_flat_in_history_depth() {
    at_depth(2);
    let [shallow, small, large] = [2, 20, 200].map(at_depth);
    for (depth, sample) in [2, 20, 200].into_iter().zip([shallow, small, large]) {
        println!(
            "depth={depth}: {} allocations / {} bytes",
            sample.allocations, sample.allocated_bytes
        );
    }
    let extra_allocations = large.allocations.saturating_sub(small.allocations);
    let extra_bytes = large.allocated_bytes.saturating_sub(small.allocated_bytes);
    println!(
        "growth per added step: {:.3} allocations / {:.3} bytes",
        extra_allocations as f64 / 180.0,
        extra_bytes as f64 / 180.0
    );
    assert!(
        extra_allocations * 10 <= 180 * 23 && extra_bytes <= 180 * 600,
        "record allocation growth exceeded 2.3 allocations or 600 bytes per added step"
    );
}
