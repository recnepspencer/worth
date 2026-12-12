use worth_query_decl::WorthProgram;
use worth_query_host::{BackupReceipt, HomeBuilder, IsolatedHome, PrincipalId, RangeReceipt};

fn raw<P: WorthProgram>(one: HomeBuilder<P>, two: HomeBuilder<P>, base: BackupReceipt, range: RangeReceipt) {
    let _ = one.restore_isolated(base);
    let _ = two.restore_through(range);
}
fn writes<P: WorthProgram>(child: IsolatedHome<P>, who: PrincipalId) {
    child.effects();
    child.tick_schedules(worth_query_host::MAIN);
    child.session(who);
    child.governance();
    child.inspect(who).unwrap().secrets();
}
fn main() {}
