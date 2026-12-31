use worth_query_host::{ExecutionBudget, PinnedSnapshot};
use worth_query_ops::PinnedSnapshotOpsExt;

fn launch<P>(pin: &PinnedSnapshot<P>, budget: ExecutionBudget) {
    let _ = pin.compute_job(budget);
}
fn main() {}
