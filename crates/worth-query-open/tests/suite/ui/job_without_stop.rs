use worth_query_host::{ExecutionBudget, ReadHead};
use worth_query_ops::ReadHeadOpsExt;

fn launch<P>(pin: &ReadHead<P>, budget: ExecutionBudget) {
    let _ = pin.compute_job(budget);
}
fn main() {}
