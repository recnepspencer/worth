use worth_query_host::Session;

fn backup<P>(session: &Session<P>) {
    session.storage();
}

fn main() {}
