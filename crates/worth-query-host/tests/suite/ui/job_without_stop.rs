use worth_query_host::{ExecutionBudget, Session};

fn launch<P>(session: &Session<P>, budget: ExecutionBudget) {
    let _ = session.compute_job(budget);
}
fn main() {}
