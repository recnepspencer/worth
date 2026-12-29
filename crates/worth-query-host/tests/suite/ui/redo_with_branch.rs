use worth_query_host::{BranchId, Session};

fn resume<P>(session: &Session<P>, line: BranchId) {
    let _ = session.history().redo_to(line);
}

fn main() {}
