use worth_query_host::{CommitId, Session};

fn rewind<P: worth_query_decl::WorthProgram>(session: &Session<P>, commit: CommitId) {
    let _ = session.history().undo(&commit);
}

fn main() {}
