use worth_query_decl::WorthProgram;
use worth_query_host::{Error, HomeBuilder, PrincipalId, VerifiedBase, VerifiedPrefix};

fn read<P: WorthProgram>(one: HomeBuilder<P>, two: HomeBuilder<P>, base: VerifiedBase<'_>, prefix: VerifiedPrefix<'_>, who: PrincipalId) -> Result<(), Error> {
    let (a, _) = one.restore_isolated(base)?;
    let (b, report) = two.restore_through(prefix)?;
    let _ = report.point();
    let _ = a.inspect(who)?.commit();
    let _ = b.inspect(who)?.commit();
    a.close()?;
    b.close()
}
fn main() {}
