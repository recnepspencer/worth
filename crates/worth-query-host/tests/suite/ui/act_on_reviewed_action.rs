mod parts;
use parts::{Apply, Model};
use worth_query_host::{Run, Session};

fn bypass(session: &Session<Model>) {
    let _ = session.act::<Apply, _>(Run::Fresh, session.principal(), None, |_| Ok(()));
}

fn main() {}
