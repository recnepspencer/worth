use worth_query_host::{BranchId, Session};

fn resume<P: worth_query_decl::WorthProgram>(session: &Session<P>, line: BranchId) {
    let _ = session.history().redo_to(line);
}

fn main() {}
