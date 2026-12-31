mod parts;
use parts::{Apply, Model};
use worth_query_host::{Run, Session};

fn bypass(session: &Session<Model>) {
    let _ = session.act(Run::fresh(session.principal(), Apply {}), |_, _| Ok(()));
}

fn main() {}
