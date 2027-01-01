mod parts;
use parts::{Apply, Model};
use worth_query_host::Session;

fn bypass(session: &Session<Model>) {
    let _ = session.act(Apply {});
}

fn main() {}
