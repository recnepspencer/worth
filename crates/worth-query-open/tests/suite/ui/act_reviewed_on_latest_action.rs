mod parts;
use parts::{Edit, Model};
use worth_query_host::{RunKey, Session, Shown};

fn wrong_basis(session: &Session<Model>, shown: &Shown<Model>, key: RunKey) {
    let _ = session.act_reviewed::<Edit, _>(shown.head(), key, session.principal(), None, |_| Ok(()));
}

fn main() {}
