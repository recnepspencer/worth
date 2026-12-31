use worth_query_host::Session;

fn backup<P>(session: &Session<P>) {
    session.reclaim_pages();
}

fn main() {}
