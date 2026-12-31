use worth_query_open::{VerifiedBase, VerifiedPrefix};
fn forge(base: VerifiedBase<'_>, prefix: VerifiedPrefix<'_>) {
    let _ = VerifiedBase { ..base };
    let _ = VerifiedPrefix { ..prefix };
}
fn main() {}
