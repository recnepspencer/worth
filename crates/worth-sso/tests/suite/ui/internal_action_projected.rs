//! An application names no action or record of the identity home by taking
//! the program's list of declarations apart.

use worth_query_decl::{__macro::Listing, lowering::ProgramScope};
use worth_query_host::{Error, Run, Session};
use worth_sso::Identity;

trait First { type Is; }
trait Second { type Is; }
trait Ninth { type Is; }

impl<A, B, C, D, E, F, G, H, I, J, K, L, M, N, O, P> First
    for (A, B, C, D, E, F, G, H, I, J, K, L, M, N, O, P) { type Is = A; }
impl<A, B, C, D, E, F, G, H, I, J, K, L, M, N, O, P> Second
    for (A, B, C, D, E, F, G, H, I, J, K, L, M, N, O, P) { type Is = B; }
impl<A, B, C, D, E, F, G, H, I, J, K, L, M, N, O, P> Ninth
    for (A, B, C, D, E, F, G, H, I, J, K, L, M, N, O, P) { type Is = I; }

trait Declaration { type Is; }
impl<K, D> Declaration for Listing<K, D> { type Is = D; }

/// The declaration after the watermark and the 23 records.
type Internal =
    <<<<<Identity as ProgramScope>::Declared as First>::Is as Second>::Is as Ninth>::Is as Declaration>::Is;

fn write(session: &Session<Identity>, input: Internal) -> Result<(), Error> {
    session.try_act::<_, (), Error>(Run::fresh(session.principal(), input), |_, _| Ok(()))?;
    Ok(())
}

fn main() {
    let _ = write;
}
