use worth_query_decl::{WorthProgram, EntityId};
use worth_query_open::{HomeBuilder, IsolatedHome};
use worth_query_ops::{BackupReceipt, RangeReceipt};

fn raw<P: WorthProgram>(one: HomeBuilder<P>, two: HomeBuilder<P>, base: BackupReceipt, range: RangeReceipt) {
    let _ = one.restore_isolated(base);
    let _ = two.restore_through(range);
}
fn writes<P: WorthProgram>(child: IsolatedHome<P>, who: EntityId) {
    child.due_effects(1);
    child.tick_schedules(worth_query_host::MAIN);
    child.session(who);
    child.governance();
    child.inspect(who).unwrap().reveal();
}
fn main() {}
