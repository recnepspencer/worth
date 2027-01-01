mod parts;
use parts::{Edit, Model};
use worth_query_host::{IdempotencyKey, Session, Shown};

fn wrong_basis(session: &Session<Model>, shown: &Shown<Model>, key: IdempotencyKey) {
    let _ = session.execute(&session.plan_reviewed(shown.head(), key, Edit {}).unwrap(),None);
}

fn main() {}
