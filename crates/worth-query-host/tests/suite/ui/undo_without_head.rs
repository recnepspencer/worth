use worth_query_host::Session;

fn rewind<P>(session: &Session<P>) {
    let _ = session.history().undo();
}

fn main() {}
