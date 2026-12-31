use worth_query_host::Session;

fn rewind<P: worth_query_decl::WorthProgram>(session: &Session<P>) {
    let _ = session.history().undo();
}

fn main() {}
