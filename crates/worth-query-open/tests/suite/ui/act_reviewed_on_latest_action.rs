mod parts;
use parts::{Edit, Model};
use worth_query_host::{Run, RunKey, Session, Shown};

fn wrong_basis(session: &Session<Model>, shown: &Shown<Model>, key: RunKey) {
    let _ = session.act(Run::reviewed(shown.head(), key, session.principal(), Edit {}), |_, _| Ok(()));
}

fn main() {}
